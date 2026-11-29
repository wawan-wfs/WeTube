//! Offline, explicitly selected public-link collections. Never opens a URL or
//! reads credentials. Validate all input before modifying the database.
use crate::api::types::VideoItem;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, params};
use std::{collections::HashSet, io::Read, path::Path};
const MAX_BYTES: usize = 1024 * 1024;
const MAX_IDS: usize = 5000;
const MAX_LINES: usize = 10000;

#[derive(Debug)]
pub struct LinkBatch {
    ids: Vec<String>,
    pub duplicates: usize,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Added {
    pub playlist: i64,
    pub added: usize,
    pub duplicates: usize,
}
fn video_id(input: &str) -> Option<&str> {
    if crate::wetube_session::valid_id(input) {
        return Some(input);
    }
    let (host, path, q) = crate::wetube_links::split(input)?;
    let id = if host.eq_ignore_ascii_case("youtu.be") {
        path.strip_prefix('/')?
    } else if path == "/watch" {
        crate::wetube_links::param(q, "v")?
    } else if let Some(id) = path.strip_prefix("/shorts/") {
        id
    } else if let Some(id) = path.strip_prefix("/live/") {
        id
    } else {
        return None;
    };
    crate::wetube_session::valid_id(id).then_some(id)
}
pub fn parse(raw: &str) -> Result<LinkBatch> {
    ensure!(raw.len() <= MAX_BYTES, "Link list exceeds 1 MiB");
    let mut seen = HashSet::new();
    let mut ids = Vec::new();
    let mut duplicates = 0;
    for (i, line) in raw.trim_start_matches('\u{feff}').lines().enumerate() {
        ensure!(i < MAX_LINES, "Link list exceeds 10,000 lines");
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        let id = video_id(s)
            .with_context(|| format!("Invalid YouTube video link or ID at line {}", i + 1))?;
        if seen.insert(id) {
            ensure!(
                ids.len() < MAX_IDS,
                "At most 5,000 distinct videos per import"
            );
            ids.push(id.to_owned());
        } else {
            duplicates += 1;
        }
    }
    ensure!(!ids.is_empty(), "No video links in file");
    Ok(LinkBatch { ids, duplicates })
}
pub fn read_file(path: &Path) -> Result<LinkBatch> {
    ensure!(
        std::fs::metadata(path)?.is_file(),
        "Select a regular text file"
    );
    let f = std::fs::File::open(path)?;
    ensure!(f.metadata()?.is_file(), "Select a regular text file");
    let mut bytes = Vec::new();
    f.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_BYTES, "Link list exceeds 1 MiB");
    parse(std::str::from_utf8(&bytes).context("Link list must be UTF-8")?)
}
pub fn file_title(path: &Path) -> String {
    let name: String = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Imported links")
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect();
    if name.trim().is_empty() {
        "Imported links".into()
    } else {
        name.trim().into()
    }
}
/// New collection and its entries commit together; no partial playlist even
/// if a trigger or disk error aborts a later insert. Existing data untouched.
pub fn create(c: &mut Connection, name: &str, batch: &LinkBatch, now: i64) -> Result<Added> {
    ensure!(
        !name.trim().is_empty()
            && name.chars().count() <= 120
            && !name.chars().any(char::is_control),
        "Invalid playlist name"
    );
    let tx = c.transaction()?;
    tx.execute(
        "INSERT INTO playlists(name,created_at) VALUES (?1,?2)",
        params![name, now],
    )?;
    let id = tx.last_insert_rowid();
    let added = append_in(&tx, id, batch, now)?;
    tx.commit()?;
    Ok(added)
}
pub fn append(c: &mut Connection, id: i64, batch: &LinkBatch, now: i64) -> Result<Added> {
    let tx = c.transaction()?;
    let added = append_in(&tx, id, batch, now)?;
    tx.commit()?;
    Ok(added)
}
fn append_in(c: &Connection, id: i64, batch: &LinkBatch, now: i64) -> Result<Added> {
    ensure!(
        c.query_row(
            "SELECT EXISTS(SELECT 1 FROM playlists WHERE id=?1)",
            [id],
            |r| r.get::<_, bool>(0)
        )?,
        "Playlist no longer exists"
    );
    let mut pos: i64 = c.query_row(
        "SELECT COALESCE(MAX(position),-1) FROM playlist_items WHERE playlist_id=?1",
        [id],
        |r| r.get(0),
    )?;
    let mut added = 0;
    let mut duplicates = batch.duplicates;
    let mut exists = c.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM playlist_items WHERE playlist_id=?1 AND video_id=?2)",
    )?;
    let mut insert=c.prepare_cached("INSERT INTO playlist_items(playlist_id,video_id,json,added_at,position) VALUES (?1,?2,?3,?4,?5)")?;
    for video in &batch.ids {
        if exists.query_row(params![id, video], |r| r.get::<_, bool>(0))? {
            duplicates += 1;
            continue;
        }
        pos = pos.checked_add(1).context("Playlist position overflow")?;
        let v = VideoItem {
            id: video.clone(),
            title: format!("Video {video}"),
            thumbnail: crate::api::innertube::default_thumb(video),
            ..Default::default()
        };
        insert.execute(params![id, video, serde_json::to_string(&v)?, now, pos])?;
        added += 1;
    }
    Ok(Added {
        playlist: id,
        added,
        duplicates,
    })
}
/// Duplicate local metadata and display order without changing the source or
/// transferring its protected/account-linked status. Bound total copied JSON.
pub fn duplicate(c: &mut Connection, id: i64, now: i64) -> Result<Added> {
    let tx = c.transaction()?;
    let old: String = tx
        .query_row("SELECT name FROM playlists WHERE id=?1", [id], |r| r.get(0))
        .context("Playlist no longer exists")?;
    let base: String = old.chars().filter(|c| !c.is_control()).take(112).collect();
    let name = format!(
        "{} (copy)",
        if base.trim().is_empty() {
            "Playlist"
        } else {
            base.trim()
        }
    );
    let (count,bytes,max):(i64,i64,i64)=tx.query_row("SELECT COUNT(*),COALESCE(SUM(length(CAST(json AS BLOB))),0),COALESCE(MAX(length(CAST(json AS BLOB))),0) FROM playlist_items WHERE playlist_id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    ensure!(
        count <= MAX_IDS as i64 && bytes <= 16 * 1024 * 1024 && max <= 1024 * 1024,
        "Playlist exceeds duplication limit; export a full backup instead"
    );
    tx.execute(
        "INSERT INTO playlists(name,created_at) VALUES (?1,?2)",
        params![name, now],
    )?;
    let target = tx.last_insert_rowid();
    let mut added = 0;
    {
        let mut st=tx.prepare_cached("SELECT video_id,json FROM playlist_items WHERE playlist_id=?1 ORDER BY position,video_id")?;
        let mut rows = st.query([id])?;
        let mut ins=tx.prepare_cached("INSERT INTO playlist_items(playlist_id,video_id,json,added_at,position) VALUES(?1,?2,?3,?4,?5)")?;
        while let Some(row) = rows.next()? {
            let video: String = row.get(0)?;
            let raw: String = row.get(1)?;
            let v: VideoItem = serde_json::from_str(&raw).context("Invalid playlist metadata")?;
            ensure!(
                crate::wetube_session::valid_id(&video) && v.id == video,
                "Invalid playlist entry identity"
            );
            ins.execute(params![target, video, raw, now, added as i64])?;
            added += 1;
        }
    }
    tx.commit()?;
    Ok(Added {
        playlist: target,
        added,
        duplicates: 0,
    })
}
/// Copy an entire local collection, not only visible/filtered cards. Invalid
/// legacy rows or oversized collections fail explicitly, never truncate.
pub fn links(c: &Connection, id: i64) -> Result<String> {
    let tx = c.unchecked_transaction()?;
    ensure!(
        tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM playlists WHERE id=?1)",
            [id],
            |r| r.get::<_, bool>(0)
        )?,
        "Playlist no longer exists"
    );
    let mut out = String::new();
    let mut n = 0;
    {
        let mut st=tx.prepare_cached("SELECT video_id FROM playlist_items WHERE playlist_id=?1 ORDER BY position,video_id LIMIT 5001")?;
        let mut rows = st.query([id])?;
        while let Some(row) = rows.next()? {
            let v: String = row.get(0)?;
            ensure!(
                crate::wetube_session::valid_id(&v),
                "Playlist contains invalid legacy video IDs"
            );
            n += 1;
            ensure!(
                n <= MAX_IDS,
                "Playlist exceeds 5,000 links; export a full backup instead"
            );
            out.push_str("https://www.youtube.com/watch?v=");
            out.push_str(&v);
            out.push('\n');
        }
    }
    ensure!(n > 0, "Playlist is empty");
    tx.commit()?;
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE playlists(id INTEGER PRIMARY KEY,name TEXT NOT NULL,created_at INTEGER NOT NULL);CREATE TABLE playlist_items(playlist_id INTEGER NOT NULL,video_id TEXT NOT NULL,json TEXT NOT NULL,added_at INTEGER NOT NULL,position INTEGER NOT NULL,PRIMARY KEY(playlist_id,video_id));").unwrap();
        c
    }
    #[test]
    fn strict_parse_and_order() {
        let b=parse("\u{feff}# collection\r\nhttps://youtu.be/abcdefghijk?t=2\r\nhttps://www.youtube.com/shorts/12345678901\nabcdefghijk\nhttps://youtube.com/live/12345678902\n").unwrap();
        assert_eq!(b.ids, ["abcdefghijk", "12345678901", "12345678902"]);
        assert_eq!(b.duplicates, 1);
    }
    #[test]
    fn rejects_unsafe_or_ambiguous_input() {
        for bad in [
            "https://youtube.com.evil.test/watch?v=abcdefghijk",
            "https://www.youtube.com/watch?v=abcdefghijk&v=12345678901",
            "https://youtu.be/abcdefghijk/other",
            "https://youtube.com/playlist?list=PLabcd",
            "file:///tmp/test",
            "abcdefghij!",
            "# no videos",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert!(parse(&" ".repeat(MAX_BYTES + 1)).is_err());
    }
    #[test]
    fn create_append_roundtrip() {
        let mut c = db();
        let b = parse("abcdefghijk\n12345678901\nabcdefghijk").unwrap();
        let r = create(&mut c, "Test", &b, 1).unwrap();
        assert_eq!((r.added, r.duplicates), (2, 1));
        let r2 = append(
            &mut c,
            r.playlist,
            &parse("12345678901\n12345678902").unwrap(),
            2,
        )
        .unwrap();
        assert_eq!((r2.added, r2.duplicates), (1, 1));
        assert_eq!(
            parse(&links(&c, r.playlist).unwrap()).unwrap().ids,
            ["abcdefghijk", "12345678901", "12345678902"]
        );
        assert!(append(&mut c, 999, &b, 1).is_err());
    }
    #[test]
    fn rollback_on_later_failure() {
        let mut c = db();
        c.execute_batch("CREATE TRIGGER reject_video BEFORE INSERT ON playlist_items WHEN NEW.video_id='12345678901' BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
        let b = parse("abcdefghijk\n12345678901").unwrap();
        assert!(create(&mut c, "Test", &b, 1).is_err());
        assert_eq!(
            c.query_row("SELECT COUNT(*) FROM playlists", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            c.query_row("SELECT COUNT(*) FROM playlist_items", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
    #[test]
    fn duplicate_retains_metadata_order_and_rolls_back_invalid_source() {
        let mut c = db();
        let a = create(
            &mut c,
            "Original",
            &parse("abcdefghijk\n12345678901").unwrap(),
            1,
        )
        .unwrap();
        let b = duplicate(&mut c, a.playlist, 2).unwrap();
        assert_ne!(a.playlist, b.playlist);
        assert_eq!(b.added, 2);
        assert_eq!(
            links(&c, a.playlist).unwrap(),
            links(&c, b.playlist).unwrap()
        );
        assert_eq!(
            c.query_row(
                "SELECT name FROM playlists WHERE id=?1",
                [b.playlist],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            "Original (copy)"
        );
        c.execute(
            "UPDATE playlist_items SET json='{}' WHERE playlist_id=?1",
            [a.playlist],
        )
        .unwrap();
        assert!(duplicate(&mut c, a.playlist, 3).is_err());
        assert_eq!(
            c.query_row("SELECT COUNT(*) FROM playlists", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            2
        );
    }
    #[test]
    fn append_failure_keeps_existing_collection() {
        let mut c = db();
        let a = create(&mut c, "Original", &parse("abcdefghijk").unwrap(), 1).unwrap();
        c.execute_batch("CREATE TRIGGER reject_video BEFORE INSERT ON playlist_items WHEN NEW.video_id='12345678902' BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
        assert!(
            append(
                &mut c,
                a.playlist,
                &parse("12345678901\n12345678902").unwrap(),
                2
            )
            .is_err()
        );
        assert_eq!(
            parse(&links(&c, a.playlist).unwrap()).unwrap().ids,
            ["abcdefghijk"]
        );
    }
    #[test]
    fn large_batch_and_limit() {
        let raw = (0..MAX_IDS)
            .map(|i| format!("{i:011}\n"))
            .collect::<String>();
        let mut c = db();
        let b = parse(&raw).unwrap();
        let r = create(&mut c, "Large", &b, 1).unwrap();
        assert_eq!(r.added, MAX_IDS);
        assert_eq!(parse(&links(&c, r.playlist).unwrap()).unwrap().ids, b.ids);
        assert!(parse(&(raw + "abcdefghijk\n")).is_err());
    }
    #[test]
    fn title_and_corrupt_export() {
        let mut c = db();
        let r = create(&mut c, "Test", &parse("abcdefghijk").unwrap(), 1).unwrap();
        c.execute(
            "UPDATE playlist_items SET video_id='bad' WHERE playlist_id=?1",
            [r.playlist],
        )
        .unwrap();
        assert!(links(&c, r.playlist).is_err());
        assert_eq!(file_title(Path::new("/tmp/ My list.txt")), "My list");
    }
}
