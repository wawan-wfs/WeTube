//! Fail-closed local media path resolution. Legacy lookup never guesses
//! between several files and never follows a reparse point or symlink.
use anyhow::{Result,ensure};
use std::{fs,path::{Path,PathBuf}};

pub fn redirected(m:&fs::Metadata)->bool{
    if m.file_type().is_symlink(){return true;}
    #[cfg(windows)] {use std::os::windows::fs::MetadataExt; if m.file_attributes()&0x400!=0{return true;}}
    false
}
fn ordinary_file(p:&Path)->Result<fs::Metadata>{
    let m=fs::symlink_metadata(p)?;
    ensure!(!redirected(&m)&&m.is_file()&&m.len()>0,"Not an ordinary nonempty file");Ok(m)
}
/// Completed publications are direct children of the pinned directory.
/// This does not prove content ownership if an ordinary file was replaced.
pub fn direct_file(root:&Path,p:&Path)->Result<PathBuf>{
    let root=fs::canonicalize(root)?;
    ordinary_file(p)?;
    let full=fs::canonicalize(p)?;
    ensure!(full.parent()==Some(root.as_path()),"File outside the original download directory");
    Ok(full)
}
fn media_extension(p:&Path)->bool{
    p.extension().and_then(|s|s.to_str()).is_some_and(|s|matches!(s.to_ascii_lowercase().as_str(),"mp4"|"m4v"|"webm"|"mkv"|"mov"|"avi"|"ts"|"mp3"|"m4a"|"aac"|"opus"|"ogg"|"wav"|"flac"|"3gp"))
}
/// An exact path wins only when it is a regular file. A missing legacy path
/// may match exactly one direct ordinary media file with the requested tag.
/// Bound the directory scan and fail closed on ambiguity or I/O error.
pub fn resolve_legacy(path:&Path,video_id:&str)->Result<PathBuf>{
    ensure!(crate::wetube_session::valid_id(video_id),"Invalid video ID");
    let dir=match fs::symlink_metadata(path){
        Ok(m)=>{ensure!(!redirected(&m),"Redirected download path");if m.is_file(){ordinary_file(path)?;return Ok(fs::canonicalize(path)?);}ensure!(m.is_dir(),"Invalid download path");path},
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>path.parent().ok_or_else(||anyhow::anyhow!("Missing parent directory"))?,
        Err(e)=>return Err(e.into()),
    };
    ensure!(!redirected(&fs::symlink_metadata(dir)?),"Redirected download directory");
    let root=fs::canonicalize(dir)?;let tag=format!("[{video_id}]");let mut found=None;
    for (i,e) in fs::read_dir(&root)?.enumerate(){
        ensure!(i<20_000,"Directory scan exceeds budget; select the exact file");
        let e=e?;let p=e.path();let n=e.file_name();
        if !n.to_string_lossy().contains(&tag)||!media_extension(&p){continue;}
        let m=fs::symlink_metadata(&p)?;
        if redirected(&m)||!m.is_file()||m.len()==0{continue;}
        let p=direct_file(&root,&p)?;
        ensure!(found.is_none(),"Multiple matching media files; open the original folder and select one");
        found=Some(p);
    }
    found.ok_or_else(||anyhow::anyhow!("No matching completed media file"))
}
#[cfg(test)]
mod tests{
    use super::*;
    fn temp()->PathBuf{let p=std::env::temp_dir().join(format!("wetube-output-{:032x}",rand::random::<u128>()));fs::create_dir(&p).unwrap();p}
    #[test]fn unambiguous_legacy_media_only(){
        let d=temp();let old=d.join("old [abcdefghijk].mp4");let actual=d.join("real [abcdefghijk].webm");
        fs::write(&actual,b"video").unwrap();fs::write(d.join("other [abcdefghijk].txt"),b"not media").unwrap();fs::create_dir(d.join("folder [abcdefghijk].mp4")).unwrap();fs::write(d.join("empty [abcdefghijk].mkv"),b"").unwrap();
        assert_eq!(resolve_legacy(&old,"abcdefghijk").unwrap(),fs::canonicalize(&actual).unwrap());
        fs::write(d.join("another [abcdefghijk].mp4"),b"video").unwrap();assert!(resolve_legacy(&old,"abcdefghijk").is_err());
        assert_eq!(resolve_legacy(&actual,"abcdefghijk").unwrap(),fs::canonicalize(&actual).unwrap());fs::remove_dir_all(d).unwrap();
    }
    #[test]fn deletion_scope_is_direct_child(){let d=temp();let sub=d.join("sub");fs::create_dir(&sub).unwrap();let child=sub.join("v.mp4");fs::write(&child,b"v").unwrap();assert!(direct_file(&d,&child).is_err());assert!(direct_file(&sub,&child).is_ok());assert!(resolve_legacy(&child,"bad").is_err());fs::remove_dir_all(d).unwrap();}
    #[cfg(unix)]#[test]fn rejects_symlink_and_dangling_link(){use std::os::unix::fs::symlink;let d=temp();let file=d.join("actual.mp4");fs::write(&file,b"v").unwrap();let link=d.join("link [abcdefghijk].mp4");symlink(&file,&link).unwrap();assert!(direct_file(&d,&link).is_err());assert!(resolve_legacy(&link,"abcdefghijk").is_err());fs::remove_file(&file).unwrap();assert!(resolve_legacy(&link,"abcdefghijk").is_err());fs::remove_dir_all(d).unwrap();}
}
