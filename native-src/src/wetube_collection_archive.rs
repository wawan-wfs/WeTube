//! Offline playlist-only archives: no settings, credential or remote linkage fields.
use crate::api::types::VideoItem;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::Path,
};
const FORMAT: &str = "wetube-local-playlists";
const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_COLLECTIONS: usize = 2000;
const MAX_ENTRIES: usize = 50_000;
const MAX_ROW: i64 = 64 * 1024;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    title: String,
    channel: String,
    duration: Option<u64>,
    live: bool,
    short: bool,
    upcoming: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Collection {
    name: String,
    entries: Vec<Entry>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Archive {
    format: String,
    version: u8,
    collections: Vec<Collection>,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    pub playlists: usize,
    pub videos: usize,
}
fn clean(s: &str, max: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_owned()
}
impl Entry {
    fn from_video(v: VideoItem) -> Result<Self> {
        ensure!(
            crate::wetube_session::valid_id(&v.id),
            "Invalid video identity"
        );
        let title = clean(&v.title, 512);
        let title = if title.is_empty() {
            format!("Video {}", v.id)
        } else {
            title
        };
        Ok(Self {
            id: v.id,
            title,
            channel: clean(&v.channel_name, 160),
            duration: v.duration_secs.filter(|d| *d <= 31_536_000),
            live: v.is_live,
            short: v.is_short,
            upcoming: v.is_upcoming,
        })
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            crate::wetube_session::valid_id(&self.id)
                && !self.title.is_empty()
                && self.title == clean(&self.title, 512)
                && self.channel == clean(&self.channel, 160)
                && self.duration.is_none_or(|d| d <= 31_536_000),
            "Invalid archived video metadata"
        );
        Ok(())
    }
    fn video(&self) -> VideoItem {
        VideoItem {
            id: self.id.clone(),
            title: self.title.clone(),
            channel_name: self.channel.clone(),
            duration_secs: self.duration,
            duration_text: self.duration.map(|d| {
                if d >= 3600 {
                    format!("{}:{:02}:{:02}", d / 3600, d / 60 % 60, d % 60)
                } else {
                    format!("{}:{:02}", d / 60, d % 60)
                }
            }),
            thumbnail: crate::api::innertube::default_thumb(&self.id),
            is_live: self.live,
            is_short: self.short,
            is_upcoming: self.upcoming,
            ..Default::default()
        }
    }
}
fn validate(a: &Archive) -> Result<Report> {
    ensure!(
        a.format == FORMAT && a.version == 1,
        "Unsupported archive version"
    );
    ensure!(
        !a.collections.is_empty() && a.collections.len() <= MAX_COLLECTIONS,
        "Archive must contain 1–2,000 playlists"
    );
    let mut total = 0usize;
    for p in &a.collections {
        ensure!(
            !p.name.is_empty() && p.name == clean(&p.name, 120),
            "Invalid playlist name"
        );
        total = total
            .checked_add(p.entries.len())
            .context("Entry count overflow")?;
        ensure!(total <= MAX_ENTRIES, "Archive exceeds 50,000 entries");
        let mut seen = HashSet::new();
        for e in &p.entries {
            e.validate()?;
            ensure!(seen.insert(&e.id), "Duplicate video identity");
        }
    }
    Ok(Report {
        playlists: a.collections.len(),
        videos: total,
    })
}
struct Bounded(Vec<u8>);
impl Write for Bounded {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if b.len() > MAX_BYTES.saturating_sub(self.0.len()) {
            return Err(std::io::Error::other("Archive exceeds 16 MiB"));
        }
        self.0.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
/// Consistent read transaction; reject invalid metadata and oversized rows.
pub fn snapshot(c: &Connection, only: Option<i64>) -> Result<(Vec<u8>, Report)> {
    let tx = c.unchecked_transaction()?;
    let mut collections = Vec::new();
    let mut total = 0usize;
    let mut bytes = 0usize;
    {
        let mut st=tx.prepare_cached("SELECT id,name FROM playlists WHERE (?1 IS NULL OR id=?1) ORDER BY created_at,id LIMIT 2001")?;
        let mut rows = st.query([only])?;
        let mut items=tx.prepare_cached("SELECT video_id,CASE WHEN length(CAST(json AS BLOB))<=?2 THEN json ELSE NULL END FROM playlist_items WHERE playlist_id=?1 ORDER BY position,video_id")?;
        while let Some(row) = rows.next()? {
            ensure!(collections.len() < MAX_COLLECTIONS, "Too many playlists");
            let id: i64 = row.get(0)?;
            let name: String = row.get(1)?;
            let name = clean(&name, 120);
            let mut entries = Vec::new();
            let mut videos = items.query(params![id, MAX_ROW])?;
            while let Some(v) = videos.next()? {
                ensure!(total < MAX_ENTRIES, "Too many videos");
                let vid: String = v.get(0)?;
                let raw: Option<String> = v.get(1)?;
                let parsed: VideoItem = serde_json::from_str(&raw.context("Oversized metadata")?)?;
                ensure!(parsed.id == vid, "Mismatched video identity");
                let e = Entry::from_video(parsed)?;
                bytes = bytes
                    .checked_add(serde_json::to_vec(&e)?.len() + 1)
                    .context("Size overflow")?;
                ensure!(bytes <= MAX_BYTES, "Archive exceeds 16 MiB");
                entries.push(e);
                total += 1;
            }
            collections.push(Collection { name, entries });
        }
    }
    let a = Archive {
        format: FORMAT.into(),
        version: 1,
        collections,
    };
    let r = validate(&a)?;
    let mut out = Bounded(Vec::new());
    serde_json::to_writer(&mut out, &a)?;
    tx.commit()?;
    Ok((out.0, r))
}
fn decode(raw: &[u8]) -> Result<Archive> {
    ensure!(raw.len() <= MAX_BYTES, "Archive exceeds 16 MiB");
    let a: Archive = serde_json::from_slice(raw).context("Invalid playlist archive")?;
    validate(&a)?;
    Ok(a)
}
pub fn inspect(raw: &[u8]) -> Result<Report> {
    validate(&decode(raw)?)
}
pub fn read(path: &Path) -> Result<Vec<u8>> {
    ensure!(
        fs::metadata(path)?.is_file(),
        "Select a regular archive file"
    );
    let f = fs::File::open(path)?;
    ensure!(f.metadata()?.is_file(), "Select a regular archive file");
    let mut bytes = Vec::new();
    f.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_BYTES, "Archive exceeds 16 MiB");
    Ok(bytes)
}
/// Restore creates new local collections, preserving order. All-or-nothing.
pub fn restore(c: &mut Connection, raw: &[u8], now: i64) -> Result<Report> {
    let a = decode(raw)?;
    let report = validate(&a)?;
    let tx = c.transaction()?;
    {
        let mut add = tx.prepare_cached("INSERT INTO playlists(name,created_at) VALUES(?1,?2)")?;
        let mut item=tx.prepare_cached("INSERT INTO playlist_items(playlist_id,video_id,json,added_at,position) VALUES(?1,?2,?3,?4,?5)")?;
        for p in &a.collections {
            add.execute(params![p.name, now])?;
            let id = tx.last_insert_rowid();
            for (i, e) in p.entries.iter().enumerate() {
                item.execute(params![
                    id,
                    e.id,
                    serde_json::to_string(&e.video())?,
                    now,
                    i as i64
                ])?;
            }
        }
    }
    tx.commit()?;
    Ok(report)
}
/// Same-directory temporary file, sync, no-replace publication. Filesystems
/// lacking hard-link support fail explicitly, rather than overwrite an archive.
pub fn publish(path: &Path, bytes: &[u8]) -> Result<()> {
    ensure!(
        bytes.len() <= MAX_BYTES && path.is_absolute() && path.file_name().is_some(),
        "Invalid archive destination"
    );
    let parent = path.parent().context("Invalid destination")?;
    let tmp = parent.join(format!(
        ".wetube-archive-{:032x}.tmp",
        rand::random::<u128>()
    ));
    let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    let result = (|| -> Result<()> {
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::hard_link(&tmp, path).context("Cannot publish without overwriting an existing file")?;
        Ok(())
    })();
    let _ = fs::remove_file(tmp);
    result
}
/// Reuse existing local watch metadata only for exact imported placeholders.
pub fn hydrate(c: &mut Connection, playlist: i64) -> Result<usize> {
    let tx = c.transaction()?;
    ensure!(
        tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM playlists WHERE id=?1)",
            [playlist],
            |r| r.get::<_, bool>(0)
        )?,
        "Playlist no longer exists"
    );
    let mut count = 0;
    {
        let mut st=tx.prepare_cached("SELECT i.video_id,i.json,h.json FROM playlist_items i JOIN history h ON h.video_id=i.video_id WHERE i.playlist_id=?1 AND length(CAST(i.json AS BLOB))<=?2 AND length(CAST(h.json AS BLOB))<=?2 ORDER BY i.position,i.video_id")?;
        let mut update = tx.prepare_cached(
            "UPDATE playlist_items SET json=?3 WHERE playlist_id=?1 AND video_id=?2",
        )?;
        let mut rows = st.query(params![playlist, MAX_ROW])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let old: String = row.get(1)?;
            let known: String = row.get(2)?;
            let (Ok(old), Ok(known)) = (
                serde_json::from_str::<VideoItem>(&old),
                serde_json::from_str::<VideoItem>(&known),
            ) else {
                continue;
            };
            if old.id != id
                || known.id != id
                || !crate::wetube_session::valid_id(&id)
                || old.title != format!("Video {id}")
                || !old.channel_name.is_empty()
                || known.title.trim().is_empty()
                || known.title == old.title
            {
                continue;
            }
            let e = Entry::from_video(known)?;
            if e.title == old.title {
                continue;
            }
            update.execute(params![playlist, id, serde_json::to_string(&e.video())?])?;
            count += 1;
        }
    }
    tx.commit()?;
    Ok(count)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE playlists(id INTEGER PRIMARY KEY,name TEXT NOT NULL,created_at INTEGER NOT NULL,protected INTEGER DEFAULT 0,yt_id TEXT);CREATE TABLE playlist_items(playlist_id INTEGER,video_id TEXT,json TEXT,added_at INTEGER,position INTEGER,PRIMARY KEY(playlist_id,video_id));CREATE TABLE history(video_id TEXT PRIMARY KEY,json TEXT NOT NULL);").unwrap();
        c
    }
    fn v(id: &str, title: &str) -> VideoItem {
        VideoItem {
            id: id.into(),
            title: title.into(),
            channel_name: "Channel".into(),
            thumbnail: "file:///private/key".into(),
            channel_avatar: Some("https://private.invalid/token".into()),
            duration_secs: Some(42),
            ..Default::default()
        }
    }
    fn put(c: &Connection, id: i64, v: &VideoItem, pos: i64) {
        c.execute(
            "INSERT INTO playlist_items VALUES(?1,?2,?3,1,?4)",
            params![id, v.id, serde_json::to_string(v).unwrap(), pos],
        )
        .unwrap();
    }
    #[test]
    fn inspect_archive_is_read_only_and_checks_exact_payload() {
        let c=fixture();
        let (raw,expected)=snapshot(&c,None).unwrap();
        let before: i64=c.query_row("SELECT COUNT(*) FROM playlists",[],|r|r.get(0)).unwrap();
        assert_eq!(inspect(&raw).unwrap(),expected);
        let mut corrupted=raw.clone();corrupted.push(b'x');
        assert!(inspect(&corrupted).is_err());
        let after:i64=c.query_row("SELECT COUNT(*) FROM playlists",[],|r|r.get(0)).unwrap();
        assert_eq!(before,after);
    }
    fn fixture() -> Connection {
        let c = db();
        c.execute_batch("INSERT INTO playlists VALUES(1,'Local',1,1,'private-account');INSERT INTO playlists VALUES(2,'Empty',2,0,NULL);").unwrap();
        put(&c, 1, &v("abcdefghijk", "First"), 7);
        put(&c, 1, &v("12345678901", "Second"), 3);
        c
    }
    #[test]
    fn archive_roundtrip_preserves_order_and_empty() {
        let c = fixture();
        let (raw, r) = snapshot(&c, None).unwrap();
        assert_eq!(
            r,
            Report {
                playlists: 2,
                videos: 2
            }
        );
        let s = String::from_utf8_lossy(&raw);
        assert!(!s.contains("private") && !s.contains("file:"));
        let mut dest = db();
        assert_eq!(restore(&mut dest, &raw, 4).unwrap(), r);
        assert_eq!(snapshot(&dest, None).unwrap().0, raw);
        assert_eq!(
            dest.query_row("SELECT SUM(protected) FROM playlists", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(snapshot(&dest, Some(2)).unwrap().1.videos, 0);
    }
    #[test]
    fn restore_rollback_and_existing_data() {
        let mut c = db();
        c.execute("INSERT INTO playlists VALUES(1,'Existing',1,0,NULL)", [])
            .unwrap();
        let (raw, _) = snapshot(&fixture(), None).unwrap();
        c.execute_batch("CREATE TRIGGER reject BEFORE INSERT ON playlist_items WHEN NEW.video_id='abcdefghijk' BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
        assert!(restore(&mut c, &raw, 2).is_err());
        assert_eq!(
            c.query_row("SELECT COUNT(*) FROM playlists", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert_eq!(
            c.query_row("SELECT COUNT(*) FROM playlist_items", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
    #[test]
    fn archive_rejects_unknown_duplicate_oversize() {
        let c = fixture();
        let (raw, _) = snapshot(&c, None).unwrap();
        let mut val: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        let entry = val["collections"][0]["entries"][0].clone();
        val["collections"][0]["entries"]
            .as_array_mut()
            .unwrap()
            .push(entry);
        assert!(inspect(&serde_json::to_vec(&val).unwrap()).is_err());
        val["collections"][0]["entries"]
            .as_array_mut()
            .unwrap()
            .pop();
        val["password"] = serde_json::json!("secret");
        assert!(inspect(&serde_json::to_vec(&val).unwrap()).is_err());
        assert!(inspect(&vec![b' '; MAX_BYTES + 1]).is_err());
        assert!(snapshot(&c, Some(99)).is_err());
        c.execute("UPDATE playlist_items SET json='{}'", [])
            .unwrap();
        assert!(snapshot(&c, None).is_err());
    }
    #[test]
    fn no_replace_publication() {
        let root = std::env::temp_dir().join(format!(
            "wetube-archive-test-{:032x}",
            rand::random::<u128>()
        ));
        fs::create_dir(&root).unwrap();
        let path = root.join("backup.json");
        publish(&path, b"first").unwrap();
        assert!(publish(&path, b"second").is_err());
        assert_eq!(read(&path).unwrap(), b"first");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn hydrate_only_exact_placeholders() {
        let mut c = db();
        c.execute("INSERT INTO playlists VALUES(1,'A',1,0,NULL)", [])
            .unwrap();
        let id = "abcdefghijk";
        put(
            &c,
            1,
            &VideoItem {
                id: id.into(),
                title: format!("Video {id}"),
                ..Default::default()
            },
            42,
        );
        put(&c, 1, &v("12345678901", "User title"), 0);
        for v in [v(id, "Known"), v("12345678901", "Other")] {
            c.execute(
                "INSERT INTO history VALUES(?1,?2)",
                params![v.id, serde_json::to_string(&v).unwrap()],
            )
            .unwrap();
        }
        assert_eq!(hydrate(&mut c, 1).unwrap(), 1);
        assert_eq!(hydrate(&mut c, 1).unwrap(), 0);
        let (raw, pos): (String, i64) = c
            .query_row(
                "SELECT json,position FROM playlist_items WHERE video_id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        let v: VideoItem = serde_json::from_str(&raw).unwrap();
        assert_eq!(v.title, "Known");
        assert_eq!(pos, 42);
        assert!(v.channel_avatar.is_none());
    }
    #[test]
    fn archive_10000_entries() {
        let mut c = db();
        c.execute("INSERT INTO playlists VALUES(1,'Bulk',1,0,NULL)", [])
            .unwrap();
        {
            let tx = c.transaction().unwrap();
            for i in 0..10000 {
                put(&tx, 1, &v(&format!("{i:011}"), "Video"), i);
            }
            tx.commit().unwrap();
        }
        let (raw, r) = snapshot(&c, None).unwrap();
        assert_eq!(r.videos, 10000);
        let mut dest = db();
        assert_eq!(restore(&mut dest, &raw, 1).unwrap(), r);
        assert_eq!(snapshot(&dest, None).unwrap().0, raw);
    }
}
