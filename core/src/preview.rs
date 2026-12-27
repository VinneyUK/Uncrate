//! What Quick Look shows for a file: something to play, a picture, or a list.

use crate::{extension, extensions, run::run};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Most to send in one go. The player asks for the next part when it needs it.
const PART: u64 = 1 << 20;

/// Where a preview's bytes come from.
#[derive(Clone, Debug)]
pub enum Source {
    File(PathBuf),
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug)]
pub struct Shown {
    pub source: Source,
    pub mime: &'static str,
}

/// Files the window can show as they are: (audio, video or image, MIME type).
pub fn direct(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match extension(name).as_str() {
        "mp3" => ("audio", "audio/mpeg"),
        "flac" => ("audio", "audio/flac"),
        "wav" => ("audio", "audio/wav"),
        "aif" | "aiff" => ("audio", "audio/aiff"),
        "m4a" | "alac" => ("audio", "audio/mp4"),
        "aac" => ("audio", "audio/aac"),
        "mp4" | "m4v" => ("video", "video/mp4"),
        "mov" => ("video", "video/quicktime"),
        "jpg" | "jpeg" => ("image", "image/jpeg"),
        "png" => ("image", "image/png"),
        "gif" => ("image", "image/gif"),
        "webp" => ("image", "image/webp"),
        _ => return None,
    })
}

/// Have macOS draw a picture of the file, as Finder does for its icons.
pub fn picture(path: &str) -> Option<Shown> {
    // No use for these, and it can be slow to say so
    let ext = extension(path);
    if extensions("audio").contains(&ext.as_str()) {
        return None;
    }
    let dir = std::env::temp_dir().join(format!("uncrate-{}-{:?}", std::process::id(), std::thread::current().id()));
    std::fs::create_dir_all(&dir).ok()?;
    let _ = run("/usr/bin/qlmanage", &["-t", "-s", "1200", "-o", dir.to_str()?, path], Duration::from_secs(12));
    let made = std::fs::read_dir(&dir).ok().and_then(|mut d| d.next()?.ok()).and_then(|f| std::fs::read(f.path()).ok());
    let _ = std::fs::remove_dir_all(&dir);
    Some(Shown { source: Source::Bytes(made.filter(|b| !b.is_empty())?), mime: "image/png" })
}

/// The first few names in a folder, folders first, and how many there are.
pub fn inside(path: &Path) -> std::io::Result<(Vec<(String, bool)>, usize)> {
    let mut all: Vec<(String, bool)> = std::fs::read_dir(path)?
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.file_type().is_ok_and(|t| t.is_dir())))
        .filter(|(n, _)| !n.starts_with('.'))
        .collect();
    all.sort_by_key(|(n, dir)| (!dir, n.to_lowercase()));
    let count = all.len();
    all.truncate(12);
    Ok((all, count))
}

/// One part of a preview, as an HTTP reply.
#[derive(Debug, PartialEq)]
pub struct Part {
    pub status: u16,
    /// Content-Range, when it isn't the whole thing
    pub range: Option<String>,
    pub body: Vec<u8>,
}

/// "bytes=0-1" or "bytes=500-". Anything else means the whole thing.
fn asked(range: &str) -> Option<(u64, Option<u64>)> {
    let (a, b) = range.trim().strip_prefix("bytes=")?.split_once('-')?;
    Some((a.parse().ok()?, if b.is_empty() { None } else { Some(b.parse().ok()?) }))
}

pub fn part(shown: &Shown, range: Option<&str>) -> std::io::Result<Part> {
    let total = match &shown.source {
        Source::File(p) => std::fs::metadata(p)?.len(),
        Source::Bytes(b) => b.len() as u64,
    };
    let want = range.and_then(asked);
    let (from, to) = match want {
        Some((from, _)) if from >= total => return Ok(Part { status: 416, range: Some(format!("bytes */{total}")), body: vec![] }),
        Some((from, to)) => (from, to.map_or(total, |t| t.saturating_add(1)).min(total).min(from + PART).max(from)),
        // Pictures are read whole. A recording never should be.
        None if shown.mime.starts_with("image/") => (0, total),
        None => (0, total.min(PART)),
    };
    let body = match &shown.source {
        Source::Bytes(b) => b[from as usize..to as usize].to_vec(),
        Source::File(p) => {
            let mut f = std::fs::File::open(p)?;
            f.seek(SeekFrom::Start(from))?;
            let mut b = vec![];
            f.take(to - from).read_to_end(&mut b)?;
            b
        }
    };
    let whole = want.is_none() && to == total;
    let range = (!whole && !body.is_empty()).then(|| format!("bytes {from}-{}/{total}", from + body.len() as u64 - 1));
    Ok(Part { status: if whole { 200 } else { 206 }, range, body })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts() {
        let b: Vec<u8> = (0..3_000_000u32).map(|i| i as u8).collect();
        let track = Shown { source: Source::Bytes(b.clone()), mime: "audio/flac" };
        let get = |r| part(&track, r).unwrap();
        // How a player starts: two bytes to learn the size
        assert_eq!(get(Some("bytes=0-1")), Part { status: 206, range: Some("bytes 0-1/3000000".into()), body: vec![0, 1] });
        assert_eq!(get(Some("bytes=0-2999999")).body.len(), 1 << 20);
        assert_eq!(get(Some("bytes=2999998-")).range.as_deref(), Some("bytes 2999998-2999999/3000000"));
        assert_eq!(get(Some("bytes=3000000-")).status, 416);
        assert_eq!(get(Some("bytes=5-1")).body.len(), 0);
        assert_eq!((get(None).status, get(None).body.len()), (206, 1 << 20));
        assert_eq!(part(&Shown { mime: "image/png", ..track.clone() }, None).unwrap().body.len(), 3_000_000);
        // The same from a file
        let f = std::env::temp_dir().join("uncrate-part-test");
        std::fs::write(&f, &b).unwrap();
        let file = Shown { source: Source::File(f.clone()), mime: "audio/flac" };
        assert_eq!(part(&file, Some("bytes=70000-70009")).unwrap().body, b[70000..70010]);
        std::fs::remove_file(f).unwrap();
    }
}
