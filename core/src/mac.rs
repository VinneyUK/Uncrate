//! Files on this Mac, from Spotlight (`mdfind`).

use crate::find::{now, stale, Query, Words};
use crate::{extensions, ignored, run::tool, Copy, Settings};
use std::cell::Cell;
use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

/// Spotlight gives files in no useful order, so take them all and sort them after.
/// This is only a guard against a search that matches most of the disk.
pub const LIMIT: usize = 200_000;

/// Lower case without accents, for comparing what was typed with a name.
pub fn plain(s: &str) -> String {
    s.nfd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase).collect()
}

/// Does `text` contain `pattern`, where * and ? are wildcards?
pub fn contains(text: &str, pattern: &str) -> bool {
    fn at(t: &[char], p: &[char]) -> bool {
        match p.first() {
            None => true,
            Some('*') => (0..=t.len()).any(|i| at(&t[i..], &p[1..])),
            Some('?') => !t.is_empty() && at(&t[1..], &p[1..]),
            Some(c) => t.first() == Some(c) && at(&t[1..], &p[1..]),
        }
    }
    if !pattern.contains(['*', '?']) {
        return text.contains(pattern);
    }
    let (t, p): (Vec<char>, Vec<char>) = (text.chars().collect(), pattern.chars().collect());
    (0..=t.len()).any(|i| at(&t[i..], &p))
}

fn quote(s: &str) -> String {
    s.nfc().filter(|c| !c.is_control()).collect::<String>().replace('\\', "\\\\").replace('"', "\\\"")
}

fn any_of(tests: impl Iterator<Item = String>) -> String {
    format!("({})", tests.collect::<Vec<_>>().join(" || "))
}

/// Spotlight can't search folder paths, so ask for names with any of the words,
/// then keep those where every word is in the name or the folder.
fn spotlight_query(words: &[String], exts: &[String], q: &Query) -> String {
    let named = |w: &str| format!("kMDItemFSName == \"*{}*\"cd", quote(w).replace('?', "*"));
    let (mut all, mut pool) = (vec![], words.to_vec());
    // The Refine rows narrow what Spotlight hands over. `Rule::fits` then holds each file to the letter.
    for r in q.active() {
        let (how, value) = (r.how.as_str(), r.value.trim());
        let date = |field: &str| match how {
            "before" => format!("{field} < $time.iso({})", crate::nas::iso(r.number())),
            "after" => format!("{field} >= $time.iso({})", crate::nas::iso(r.number())),
            _ => format!("{field} >= $time.now(-{})", r.number().max(0)),
        };
        match r.field.as_str() {
            "name" | "any" if how == "isnt" => {}
            "any" if !matches!(how, "is" | "begins" | "ends") => pool.extend(value.split_whitespace().map(String::from)),
            "name" | "any" => all.extend(value.split_whitespace().map(named)),
            "content" => all.extend(value.split_whitespace().map(|w| format!("kMDItemTextContent == \"{}{}\"cdw", quote(w), if how == "words" { "" } else { "*" }))),
            "ext" if how != "isnt" => all.push(any_of(r.exts().iter().map(|e| format!("kMDItemFSName == \"*.{}\"c", quote(e))))),
            "kind" if how != "isnt" && value == "folder" => all.push("kMDItemContentType == \"public.folder\"".into()),
            "size" => all.push(format!("kMDItemFSSize {} {}", if how == "lt" { "<" } else { ">=" }, r.number())),
            "modified" => all.push(date("kMDItemFSContentChangeDate")),
            "created" => all.push(date("kMDItemFSCreationDate")),
            "opened" => all.push(date("kMDItemLastUsedDate")),
            "tags" => all.push(format!("kMDItemUserTags == \"{}\"cd", if how == "is" { quote(value) } else { format!("*{}*", quote(value)) })),
            _ => {}
        }
    }
    for t in &q.tags {
        // The grey tag is spelt both ways, depending on the Mac's language
        let names: &[&str] = if matches!(t.as_str(), "Grey" | "Gray") { &["Grey", "Gray"] } else { &[t.as_str()] };
        all.push(any_of(names.iter().map(|n| format!("kMDItemUserTags == \"{}\"", quote(n)))));
    }
    if !pool.is_empty() {
        all.insert(0, any_of(pool.iter().map(|w| named(w))));
    }
    if !exts.is_empty() {
        all.push(any_of(exts.iter().map(|e| format!("kMDItemFSName == \"*.{}\"c", quote(e)))));
    }
    if all.is_empty() {
        // Everything in one folder
        return "kMDItemFSName == \"*\"".into();
    }
    all.join(" && ")
}

/// Leave out the system, app innards and the NAS itself.
fn wanted(path: &str, home: &str, mount: &str) -> bool {
    let inside = |p: &str, dir: &str| p.strip_prefix(dir).is_some_and(|r| r.is_empty() || r.starts_with('/'));
    let system = ["/System", "/Library", "/private", "/usr", "/opt", "/bin", "/sbin", "/cores", "/dev"];
    if system.iter().any(|d| inside(path, d)) || (!mount.is_empty() && inside(&path.to_lowercase(), &mount.to_lowercase())) {
        return false;
    }
    if let Some(rest) = path.strip_prefix(home).and_then(|r| r.strip_prefix("/Library/")) {
        // iCloud Drive, Dropbox and the like live in here
        if !rest.starts_with("Mobile Documents/") && !rest.starts_with("CloudStorage/") {
            return false;
        }
    }
    !path.contains(".app/") && !path.contains("/.")
}

fn home() -> String {
    std::env::var("HOME").unwrap_or_default().trim_end_matches('/').to_string()
}

/// A file by its path alone, without asking the disk about it.
fn bare(path: &str, home: &str) -> Option<Copy> {
    let (parent, name) = path.rsplit_once('/')?;
    let folder = match parent.strip_prefix(home) {
        Some("") => "Home".to_string(),
        Some(r) if r.starts_with('/') && !home.is_empty() => r[1..].to_string(),
        _ => parent.trim_start_matches('/').replacen("Volumes/", "", 1),
    };
    Some(Copy { name: name.into(), folder, path: path.into(), ..Default::default() })
}

/// The same with its size, date and whether it's a folder. None if it has gone.
fn copy(path: &str, home: &str) -> Option<Copy> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    Some(Copy {
        size: meta.is_file().then(|| meta.len()),
        modified: meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64),
        created: meta.created().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64),
        is_dir: meta.is_dir(),
        ..bare(path, home)?
    })
}

/// Ask Spotlight, keeping up to `limit` files that pass `keep`.
/// The flag is false if there was more than that, or it ran out of time.
/// `lazy` skips reading each file's size and date. `turn` lets a newer search stop this one.
fn ask(s: &Settings, query: &str, inside: &str, limit: usize, lazy: bool, turn: u64, keep: impl Fn(&Copy) -> bool) -> Result<(Vec<Copy>, bool), String> {
    let mut command = Command::new(tool("/usr/bin/mdfind"));
    command.arg("-0");
    if !inside.is_empty() {
        command.args(["-onlyin", inside]);
    }
    let mut child = command
        .arg(query)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Couldn't ask Spotlight: {e}"))?;
    let lines = BufReader::new(child.stdout.take().expect("piped"));
    let child = Arc::new(std::sync::Mutex::new(child));
    let (done, late) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let watch = (child.clone(), done.clone(), late.clone());
    std::thread::spawn(move || {
        for _ in 0..160 {
            std::thread::sleep(Duration::from_millis(50));
            if watch.1.load(Ordering::SeqCst) {
                return;
            }
            if stale(turn) {
                break;
            }
        }
        watch.2.store(true, Ordering::SeqCst);
        let _ = watch.0.lock().unwrap().kill();
    });
    let (home, mut out, mut complete) = (home(), vec![], true);
    for path in lines.split(0) {
        let Ok(path) = path else { break };
        let Ok(path) = String::from_utf8(path) else { continue };
        if !wanted(&path, &home, &s.mount) {
            continue;
        }
        let found = if lazy { bare(&path, &home) } else { copy(&path, &home) };
        if let Some(c) = found.filter(&keep) {
            if out.len() == limit {
                complete = false;
                break;
            }
            out.push(c);
        }
    }
    done.store(true, Ordering::SeqCst);
    let mut child = child.lock().unwrap();
    let _ = child.kill();
    let _ = child.wait();
    Ok((out, complete && !late.load(Ordering::SeqCst)))
}

/// What was asked for, ready to hold a file against.
struct Test<'a> {
    s: &'a Settings,
    q: &'a Query,
    typed: Vec<String>,
    not: Vec<String>,
    exts: Vec<String>,
    now: i64,
    /// The folders on this Mac to look in. None means all of it.
    scopes: Vec<crate::find::In>,
}

impl<'a> Test<'a> {
    fn new(s: &'a Settings, q: &'a Query) -> (Self, String) {
        let Words { yes, no, exts } = q.words();
        let [typed, not] = [&yes, &no].map(|l| l.iter().map(|w| plain(w)).collect::<Vec<_>>());
        let query = spotlight_query(&yes, &exts, q);
        let scopes = q.scopes().into_iter().filter(|i| !s.on_nas(&i.path)).collect();
        (Test { s, q, typed, not, exts, now: now(), scopes }, query)
    }

    /// Does it match? And if so, is it in a folder to leave out?
    fn fits(&self, c: &Copy) -> (bool, bool) {
        let q = self.q;
        let kind = match q.kind.as_str() {
            "any" | "" => true,
            "folder" => c.is_dir,
            k => !c.is_dir && (extensions(k).is_empty() || extensions(k).contains(&crate::extension(&c.name).as_str())),
        };
        let place = plain(&format!("{}/{}", c.folder, c.name));
        let matches = kind
            && (self.scopes.is_empty() || self.scopes.iter().any(|i| c.path.strip_prefix(i.path.as_str()).is_some_and(|r| r.starts_with('/') && (!i.shallow || !r[1..].contains('/')))))
            && (self.exts.is_empty() || (!c.is_dir && self.exts.contains(&crate::extension(&c.name))))
            && (q.min_size == 0 || c.size.is_some_and(|n| n >= q.min_size))
            && q.active().all(|r| r.fits(c, self.now))
            && self.typed.iter().all(|w| contains(&place, w))
            && !self.not.iter().any(|w| contains(&place, w));
        (matches, matches && ignored(c, &self.s.ignore))
    }
}

/// The files, whether that's all of them, and how many more were in a folder to leave out.
/// For the small menu they come without sizes and dates: see `fill`.
pub fn search(s: &Settings, q: &Query) -> Result<(Vec<Copy>, bool, u64), String> {
    let (test, query) = Test::new(s, q);
    // Reading every file's size and date is the slow part, so it's left until the list has
    // been sorted and cut to what will be shown. Sorting or filtering by them can't wait.
    let lazy = q.min_size == 0
        && q.kind != "folder"
        && q.top == 0
        && !matches!(q.sort.as_str(), "size" | "date" | "created")
        && !q.active().any(|r| matches!(r.field.as_str(), "kind" | "size" | "modified"));
    // Spotlight looks in one folder at a time, so each folder chosen is asked about in turn
    let places: Vec<String> = if test.scopes.is_empty() { vec![String::new()] } else { test.scopes.iter().map(|i| i.path.clone()).collect() };
    let ask_all = |query: &str, lazy: bool, keep: &dyn Fn(&Copy) -> bool| -> Result<(Vec<Copy>, bool), String> {
        let (mut all, mut whole, mut seen) = (vec![], true, HashSet::new());
        for inside in &places {
            let (files, all_of_it) = ask(s, query, inside, LIMIT, lazy, q.turn, keep)?;
            whole &= all_of_it;
            all.extend(files.into_iter().filter(|c| seen.insert(c.path.clone())));
        }
        Ok((all, whole))
    };
    let hidden = Cell::new(0);
    let keep = |c: &Copy| {
        let (matches, out) = test.fits(c);
        if out {
            hidden.set(hidden.get() + 1);
        }
        matches && !out
    };
    if !lazy {
        let (files, whole) = ask_all(&query, false, &keep)?;
        return Ok((files, whole, hidden.get()));
    }
    // Folders are listed first, so ask Spotlight which of the matches are folders
    let only_folders = format!("({query}) && kMDItemContentType == \"public.folder\"");
    let (found, folders) = std::thread::scope(|t| {
        let folders = t.spawn(|| ask_all(&only_folders, true, &|_| true));
        (ask_all(&query, true, &keep), folders.join().expect("no panics"))
    });
    let (mut files, whole) = found?;
    let folders: HashSet<String> = folders.map(|(l, _)| l.into_iter().map(|c| c.path).collect()).unwrap_or_default();
    for c in &mut files {
        c.is_dir = folders.contains(&c.path);
    }
    Ok((files, whole, hidden.get()))
}

/// What's directly inside one folder, read from the disk as it is now. Hidden files are left out.
pub fn list(s: &Settings, q: &Query) -> Result<(Vec<Copy>, bool, u64), String> {
    let (test, home) = (Test::new(s, q).0, home());
    let inside = std::fs::read_dir(&q.within).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => "macOS isn't letting Uncrate open that folder.".to_string(),
        std::io::ErrorKind::NotFound => "That folder isn't there any more.".to_string(),
        _ => format!("Couldn't open that folder: {e}"),
    })?;
    let files = inside
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|e| copy(e.path().to_str()?, &home))
        .filter(|c| test.fits(c).0)
        .collect();
    Ok((files, true, 0))
}

/// Read the size and date of files that came without, dropping any that have gone
/// or turn out not to match (a folder named like a file, say).
pub fn fill(s: &Settings, q: &Query, files: Vec<Copy>) -> Vec<Copy> {
    let (test, home) = (Test::new(s, q).0, home());
    files
        .into_iter()
        .filter_map(|c| if c.modified.is_some() { Some(c) } else { copy(&c.path, &home) })
        .filter(|c| test.fits(c) == (true, false))
        .collect()
}

/// What `mdls` printed for some files: when each was last opened, and its tags.
/// None if it can't be matched up with the files one for one.
fn extras_from(out: &str, files: usize) -> Option<Vec<(Option<i64>, Vec<String>)>> {
    let (mut all, mut one, mut seen, mut listing) = (vec![], (None, vec![]), 0, false);
    for line in out.lines() {
        let text = line.trim();
        if listing {
            if text == ")" {
                listing = false;
            } else {
                one.1.push(text.trim_end_matches(',').trim_matches('"').to_string());
            }
        } else if let Some((key, value)) = text.split_once('=') {
            let value = value.trim();
            match key.trim() {
                "kMDItemLastUsedDate" => one.0 = crate::nas::epoch(value),
                "kMDItemUserTags" => listing = value == "(",
                _ => continue,
            }
            seen += 1;
        }
        if seen == 2 && !listing {
            all.push(std::mem::take(&mut one));
            seen = 0;
        }
    }
    (all.len() == files).then_some(all)
}

/// Fill in when each file was last opened and its tags. Only Spotlight knows, and it has to be asked file by file.
pub fn extras(files: &mut [Copy]) {
    let ask = |part: &[Copy]| {
        let out = Command::new(tool("/usr/bin/mdls"))
            .args(["-name", "kMDItemLastUsedDate", "-name", "kMDItemUserTags"])
            .args(part.iter().map(|c| c.path.as_str()))
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        extras_from(&String::from_utf8_lossy(&out.stdout), part.len())
    };
    let parts: Vec<&mut [Copy]> = files.chunks_mut(100).collect();
    let mut groups: Vec<Vec<&mut [Copy]>> = (0..4).map(|_| vec![]).collect();
    for (i, part) in parts.into_iter().enumerate() {
        groups[i % 4].push(part);
    }
    let ask = &ask;
    std::thread::scope(|t| {
        for group in groups {
            t.spawn(move || {
                for part in group {
                    if let Some(got) = ask(part) {
                        for (c, (opened, tags)) in part.iter_mut().zip(got) {
                            (c.opened, c.tags) = (opened, tags);
                        }
                    }
                }
            });
        }
    });
}

/// Everything on this Mac with one of these names. See `nas::twins`.
pub fn twins(s: &Settings, names: &[String], loose: bool) -> Result<(Vec<Copy>, bool), String> {
    let parts: Vec<&[String]> = names.chunks(40).collect();
    let (mut all, mut complete) = (vec![], true);
    for group in parts.chunks(4) {
        let answers: Vec<_> = std::thread::scope(|t| {
            let jobs: Vec<_> = group
                .iter()
                .map(|part| {
                    t.spawn(move || {
                        let query = any_of(part.iter().flat_map(|n| {
                            let exact = format!("kMDItemFSName == \"{}\"c", quote(n));
                            let other = format!("kMDItemFSName == \"{}.*\"c", quote(n));
                            if loose { vec![exact, other] } else { vec![exact] }
                        }));
                        ask(s, &query, "", LIMIT, false, 0, |_| true)
                    })
                })
                .collect();
            jobs.into_iter().map(|j| j.join().expect("no panics")).collect()
        });
        for a in answers {
            let (copies, whole) = a?;
            all.extend(copies);
            complete &= whole;
        }
    }
    Ok((all, complete))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching() {
        assert!(contains(&plain("Caf\u{e9} del Mar"), &plain("CAFE\u{301}")));
        assert!(contains("night ferry.flac", "n?ght*flac") && !contains("night", "n?t"));
    }

    #[test]
    fn queries_are_quoted() {
        let q = spotlight_query(&["a\"b\\".into(), "c?".into()], &["flac".into()], &Query::default());
        assert_eq!(q, r#"(kMDItemFSName == "*a\"b\\*"cd || kMDItemFSName == "*c**"cd) && (kMDItemFSName == "*.flac"c)"#);
    }

    #[test]
    fn refine_rows_narrow_the_question() {
        let rule = |field: &str, how: &str, value: &str| crate::find::Rule { field: field.into(), how: how.into(), value: value.into() };
        let q = Query { rules: vec![rule("name", "begins", "night bus"), rule("any", "contains", "late"), rule("content", "contains", "invoice"), rule("opened", "within", "3600"), rule("created", "before", "86400"), rule("size", "lt", "500")], tags: vec!["Grey".into()], ..Default::default() };
        assert_eq!(
            spotlight_query(&["mix".into()], &[], &q),
            r#"(kMDItemFSName == "*mix*"cd || kMDItemFSName == "*late*"cd) && kMDItemFSName == "*night*"cd && kMDItemFSName == "*bus*"cd && kMDItemTextContent == "invoice*"cdw && kMDItemLastUsedDate >= $time.now(-3600) && kMDItemFSCreationDate < $time.iso(1970-01-02T00:00:00Z) && kMDItemFSSize < 500 && (kMDItemUserTags == "Grey" || kMDItemUserTags == "Gray")"#
        );
    }

    #[test]
    fn last_opened_and_tags_are_read() {
        let out = "kMDItemLastUsedDate = 2026-12-20 10:11:12 +0000\nkMDItemUserTags     = (\n    Red,\n    \"To do\"\n)\nkMDItemLastUsedDate = (null)\nkMDItemUserTags     = (null)\nkMDItemUserTags     = (\n)\nkMDItemLastUsedDate = 2026-01-01 00:00:00 +0000\n";
        let got = extras_from(out, 3).unwrap();
        assert_eq!(got[0], (crate::nas::epoch("2026-12-20T10:11:12"), vec!["Red".to_string(), "To do".to_string()]));
        assert_eq!(got[1], (None, vec![]));
        assert_eq!(got[2].0, crate::nas::epoch("2026-01-01T00:00:00"));
        assert!(extras_from(out, 4).is_none());
    }

    #[test]
    fn system_files_are_left_out() {
        let ok = |p| wanted(p, "/Users/me", "/Volumes/Media");
        assert!(ok("/Users/me/Music/a.mp3") && ok("/Volumes/USB/a.mp3") && ok("/Users/me/Library/Mobile Documents/x/a.mp3"));
        for p in ["/System/a", "/Users/me/Library/Caches/a", "/Volumes/media/music/a.mp3", "/Applications/X.app/Contents/a", "/Users/me/.Trash/a"] {
            assert!(!ok(p), "{p}");
        }
        assert!(ok("/Volumes/Media2/a") && ok("/Applications/X.app"));
    }
}
