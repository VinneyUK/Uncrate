//! Search both places at once and give one sorted list, with a row for every file.

use crate::{ignored, kind_of, mac, nas, Copy, Settings};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::mpsc;
use std::time::Instant;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Query {
    pub text: String,
    /// both, nas or mac
    pub place: String,
    /// any, folder, audio, video, image, document or archive
    pub kind: String,
    pub min_size: u64,
    /// all, both, differs, nas or mac
    pub show: String,
    /// Match "Track.flac" with "Track.mp3"
    pub loose: bool,
    /// best, name, type, size, date, where or folder
    pub sort: String,
    /// Smallest, oldest or A first
    pub up: bool,
    /// Only this folder, as a full path on this Mac. Blank for everywhere.
    pub within: String,
    /// The small menu shows a handful of rows, so fetch only that many
    pub few: bool,
    /// Which search this is, counting up. See `stale`.
    pub turn: u64,
    /// How many to list from each place. It grows as the list is scrolled, so nothing is cut off.
    pub limit: usize,
    /// The Refine rows of the larger view. Every one has to pass.
    pub rules: Vec<Rule>,
    /// Finder tags a file must have, such as Red
    pub tags: Vec<String>,
    /// Keep only this many, picked by `order`. 0 keeps them all.
    pub top: usize,
    /// modified, created or opened
    pub order: String,
    /// The least recent, in place of the most
    pub least: bool,
    /// Last opened dates and tags are wanted for the list, which takes this Mac longer
    pub extras: bool,
    /// Browsing: list what's directly inside `within`, not everything beneath it
    pub list: bool,
    /// Folders chosen in Refine to search in. None means everywhere.
    pub ins: Vec<In>,
}

/// One folder to search in
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct In {
    pub path: String,
    /// Only what's directly in it, leaving its subfolders alone
    pub shallow: bool,
}

/// One Refine row: "Name", "begins with", "night".
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Rule {
    /// name, any, content, ext, kind, size, modified, created, opened or tags
    pub field: String,
    /// contains, is, isnt, begins, ends, prefixes, words or all. For sizes gt or lt. For dates within, before or after.
    pub how: String,
    /// Text, or a number: bytes, seconds ago, or seconds since 1970
    pub value: String,
}

impl Rule {
    /// A row with nothing in it yet asks for nothing.
    pub fn on(&self) -> bool {
        !self.value.trim().is_empty() && !(self.field == "kind" && self.value == "any")
    }

    pub fn number(&self) -> i64 {
        self.value.trim().parse().unwrap_or(0)
    }

    /// Diskover doesn't index what's in a file, when it was made or its tags.
    pub fn mac_only(&self) -> bool {
        matches!(self.field.as_str(), "content" | "created" | "tags")
    }

    /// The extensions in "flac, .mp3 wav"
    pub fn exts(&self) -> Vec<String> {
        self.value.split([',', ' ']).map(|e| e.trim().trim_start_matches('.').to_lowercase()).filter(|e| !e.is_empty()).collect()
    }

    /// Is a date inside what this row asks for?
    pub fn when(&self, t: Option<i64>, now: i64) -> bool {
        match (t, self.how.as_str()) {
            (None, _) => false,
            (Some(t), "before") => t < self.number(),
            (Some(t), "after") => t >= self.number(),
            (Some(t), _) => t >= now - self.number(),
        }
    }

    /// Does this file pass? What only Spotlight knows is taken as read, as it was asked already.
    pub fn fits(&self, c: &Copy, now: i64) -> bool {
        let (how, value) = (self.how.as_str(), mac::plain(self.value.trim()));
        let name = mac::plain(&c.name);
        let named = |how: &str| if how == "is" { name == value || stem(&name) == value } else { text_fits(how, &name, &value) };
        match self.field.as_str() {
            "name" | "any" if how == "isnt" => !named("is"),
            "name" => named(how),
            "any" if matches!(how, "is" | "begins" | "ends") => named(how),
            "any" => text_fits(how, &mac::plain(&format!("{}/{}", c.folder, c.name)), &value),
            "ext" => (!c.is_dir && self.exts().contains(&crate::extension(&c.name))) != (how == "isnt"),
            "kind" => (kind_of(&c.name, c.is_dir) == self.value) != (how == "isnt"),
            "size" => c.size.is_some_and(|n| if how == "lt" { (n as i64) < self.number() } else { n as i64 >= self.number() }),
            "modified" => self.when(c.modified, now),
            "created" => c.created.is_none() || self.when(c.created, now),
            _ => true,
        }
    }
}

/// Hold some text against a rule. Both are lower case without accents already.
pub fn text_fits(how: &str, text: &str, value: &str) -> bool {
    let mut words = value.split_whitespace();
    let parts = || text.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty());
    match how {
        "is" => text == value,
        "isnt" => text != value,
        "begins" => text.starts_with(value),
        "ends" => text.ends_with(value),
        // Every word starts a word of the text
        "prefixes" => words.all(|w| parts().any(|t| t.starts_with(w))),
        // Every word is a whole word of the text
        "words" => words.all(|w| parts().any(|t| t == w)),
        // Every word is in there somewhere, in any order
        "all" => words.all(|w| text.contains(w)),
        _ => text.contains(value),
    }
}

/// Seconds since 1970
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// What was typed, taken apart.
#[derive(Debug, Default, PartialEq)]
pub struct Words {
    /// Words and "exact phrases" that have to be there
    pub yes: Vec<String>,
    /// -words that mustn't be
    pub no: Vec<String>,
    /// ".flac" means FLAC only
    pub exts: Vec<String>,
}

impl Query {
    /// night "midnight tram" -remix .flac
    pub fn words(&self) -> Words {
        let mut out = Words::default();
        let text: Vec<char> = self.text.chars().map(|c| if matches!(c, '\u{201c}' | '\u{201d}') { '"' } else { c }).collect();
        let mut i = 0;
        while i < text.len() {
            if text[i].is_whitespace() {
                i += 1;
                continue;
            }
            // A dash by itself is only a dash, as in "Artist - Track"
            let not = text[i] == '-' && text.get(i + 1).is_some_and(|c| !c.is_whitespace() && *c != '-');
            if not {
                i += 1;
            }
            let quoted = text[i] == '"';
            if quoted {
                i += 1;
            }
            let start = i;
            while i < text.len() && if quoted { text[i] != '"' } else { !text[i].is_whitespace() } {
                i += 1;
            }
            let word: String = text[start..i].iter().collect();
            if quoted {
                i += 1;
            }
            if word.trim().is_empty() {
                continue;
            }
            match word.strip_prefix('.') {
                Some(e) if !not && !quoted && (1..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric()) => out.exts.push(e.to_lowercase()),
                _ if not => out.no.push(word),
                _ => out.yes.push(word),
            }
        }
        out
    }

    /// How many files to list from each place this time.
    pub fn cap(&self) -> usize {
        if self.top > 0 { self.top } else if self.limit > 0 { self.limit } else if self.few { FEW } else { LIMIT }
    }

    /// The Refine rows that have something in them
    pub fn active(&self) -> impl Iterator<Item = &Rule> {
        self.rules.iter().filter(|r| r.on())
    }

    /// Asks for something only this Mac can answer, so the NAS is left out
    pub fn mac_only(&self) -> bool {
        !self.tags.is_empty() || self.active().any(Rule::mac_only) || (self.top > 0 && self.order == "created")
    }

    /// The folders to look in: the one that's open, or those chosen in Refine. None means everywhere.
    pub fn scopes(&self) -> Vec<In> {
        if !self.within.is_empty() {
            return vec![In { path: self.within.clone(), shallow: false }];
        }
        self.ins.iter().filter(|i| i.path.starts_with('/')).cloned().collect()
    }

    /// Is there enough typed to be worth searching?
    pub fn ready(&self) -> bool {
        let w = self.words();
        !self.within.is_empty() || !self.scopes().is_empty() || !self.tags.is_empty() || self.active().next().is_some() || !w.exts.is_empty() || w.yes.iter().any(|w| w.chars().filter(|c| c.is_alphanumeric()).count() >= 2)
    }
}

/// How many files to list from each place to begin with. Scrolling asks for more.
const LIMIT: usize = 500;
/// And for the small menu, which shows five
pub const FEW: usize = 40;

#[derive(Debug, Serialize)]
pub struct File {
    #[serde(flatten)]
    pub copy: Copy,
    pub kind: &'static str,
    /// Such as "FLAC". Blank if it hasn't got one.
    pub ext: String,
    /// Other files with the same name and size, to compare with this one
    pub same: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Place {
    pub searched: bool,
    pub error: Option<String>,
    /// How many matched, and how many of those were fetched
    pub total: u64,
    /// How many of those are folders
    pub folders: u64,
    pub fetched: usize,
    pub more: bool,
    /// The total is a floor: there were too many to count
    pub plus: bool,
    /// How long this place took to answer
    pub ms: u64,
}

#[derive(Debug, Default, Serialize)]
pub struct Results {
    pub files: Vec<File>,
    pub nas: Place,
    pub mac: Place,
    /// How many more matched, but are in a folder to leave out
    pub hidden: u64,
    /// Only one place has answered so far
    pub partial: bool,
    /// The NAS was left out, as it can't answer what was asked
    pub skipped: bool,
}

type Key = (bool, String);

fn stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !e.is_empty() && e.len() <= 5 && !e.contains(' ') => s,
        _ => name,
    }
}

fn label(c: &Copy, loose: bool) -> &str {
    if loose && !c.is_dir { stem(&c.name) } else { &c.name }
}

fn key(c: &Copy, loose: bool) -> Key {
    (c.is_dir, label(c, loose).nfc().collect::<String>().to_lowercase())
}

/// Names on one side that have no partner yet on the other.
fn lonely(mine: &[Copy], theirs: &[Copy], loose: bool) -> Vec<String> {
    let have: HashSet<Key> = theirs.iter().map(|c| key(c, loose)).collect();
    let mut seen = HashSet::new();
    mine.iter()
        .filter(|c| !have.contains(&key(c, loose)) && seen.insert(key(c, loose)))
        .map(|c| label(c, loose).to_string())
        .collect()
}

/// The search the window is waiting for. Older ones give up early.
pub static LATEST: AtomicU64 = AtomicU64::new(0);

/// Has a newer search started since this one? Turn 0 never goes stale.
pub fn stale(turn: u64) -> bool {
    turn != 0 && LATEST.load(AtomicOrdering::SeqCst) != turn
}

enum Side {
    Nas(Result<nas::Found, String>, u64),
    /// The files, whether that's all of them, how many were hidden, and how many matched
    Mac(Result<(Vec<Copy>, bool, u64, (usize, u64)), String>, u64),
}

pub fn search(s: &Settings, q: &Query) -> Results {
    search_with(s, q, &|_| {})
}

/// Search, handing over whichever place answers first as soon as it does.
pub fn search_with(s: &Settings, q: &Query, early: &dyn Fn(Results)) -> Results {
    let mut r = Results::default();
    if !q.ready() {
        return r;
    }
    let scopes = q.scopes();
    let (on_nas, on_mac) = if !q.within.is_empty() {
        // A folder is only ever in one of the two
        let nas = s.on_nas(&q.within);
        (nas, !nas)
    } else {
        // Each place is searched if it's wanted, and if any folder chosen in Refine is there
        let any = |nas: bool| scopes.is_empty() || scopes.iter().any(|i| s.on_nas(&i.path) == nas);
        (q.place != "mac" && any(true), q.place != "nas" && any(false))
    };
    r.skipped = on_nas && q.mac_only();
    let on_nas = on_nas && !r.skipped;
    // A folder that's been opened shows all it holds, ignored folders too
    let ignore: &[String] = if q.list { &[] } else { &s.ignore };
    // "Only on this Mac" and the like can't be shown until both have answered
    let simple = matches!(q.show.as_str(), "" | "all");
    let (mut found, mut macs) = (vec![], vec![]);
    std::thread::scope(|t| {
        let (tx, rx) = mpsc::channel();
        let ms = |from: Instant| from.elapsed().as_millis() as u64;
        if on_nas {
            let tx = tx.clone();
            t.spawn(move || {
                let from = Instant::now();
                let got = nas::search(s, q);
                let _ = tx.send(Side::Nas(got, ms(from)));
            });
        }
        if on_mac {
            let tx = tx.clone();
            t.spawn(move || {
                let from = Instant::now();
                let got = if q.list { mac::list(s, q) } else { mac::search(s, q) }.map(|(mut c, whole, hidden)| {
                    // Only Spotlight knows when a file was last opened, so ask before sorting by it
                    let early = q.sort == "opened" || (q.top > 0 && q.order == "opened");
                    if early {
                        mac::extras(&mut c);
                    }
                    if q.top > 0 {
                        pick(q, &mut c);
                    }
                    arrange(q, &mut c);
                    let total = (c.len(), c.iter().filter(|c| c.is_dir).count() as u64);
                    // Only the ones that will be listed need their size and date read
                    c.truncate(q.cap());
                    let mut c = if q.list { c } else { mac::fill(s, q, c) };
                    if q.extras && !early {
                        mac::extras(&mut c);
                    }
                    (c, whole, hidden, total)
                });
                let _ = tx.send(Side::Mac(got, ms(from)));
            });
        }
        drop(tx);
        let mut first = on_nas && on_mac && simple && q.top == 0;
        for side in rx {
            match side {
                Side::Nas(Ok(f), ms) => {
                    r.nas = Place { searched: true, total: f.total, folders: f.folders, fetched: f.copies.len(), more: f.at_least || f.total as usize > f.copies.len(), plus: f.at_least, error: None, ms };
                    r.hidden += f.hidden;
                    found = f.copies;
                }
                Side::Nas(Err(e), ms) => r.nas = Place { error: Some(e), ms, ..Default::default() },
                Side::Mac(Ok((c, whole, hidden, (total, folders))), ms) => {
                    r.hidden += hidden;
                    r.mac = Place { searched: true, total: total as u64, folders, fetched: c.len(), more: !whole || total > c.len(), plus: !whole, error: None, ms };
                    macs = c;
                }
                Side::Mac(Err(e), ms) => r.mac = Place { error: Some(e), ms, ..Default::default() },
            }
            if first && !(found.is_empty() && macs.is_empty()) && !stale(q.turn) {
                early(Results { files: list(q, ignore, found.clone(), macs.clone(), false, false), nas: r.nas.clone(), mac: r.mac.clone(), hidden: r.hidden, partial: true, skipped: false });
            }
            first = false;
        }
    });
    if stale(q.turn) {
        // Nobody is waiting for this one any more
        return r;
    }
    if q.top > 0 {
        // Each place gave its own top few. Keep the top few of them all.
        let mut all: Vec<Copy> = found.drain(..).chain(macs.drain(..)).collect();
        pick(q, &mut all);
        (found, macs) = all.into_iter().partition(|c| c.on_nas);
        for (place, kept) in [(&mut r.nas, &found), (&mut r.mac, &macs)] {
            *place = Place { total: kept.len() as u64, folders: kept.iter().filter(|c| c.is_dir).count() as u64, fetched: kept.len(), more: false, plus: false, ..place.clone() };
        }
    }

    // A partner can be missing from the first search: past the limit, or in a
    // folder that doesn't match what was typed. Look each one up by name before
    // saying a file is only in one place. Only needed when that's been asked.
    let (mut sure_nas, mut sure_mac) = (false, false);
    if r.nas.searched && r.mac.searched && !matches!(q.show.as_str(), "" | "all") {
        let (for_nas, for_mac) = (lonely(&macs, &found, q.loose), lonely(&found, &macs, q.loose));
        let (x, y) = std::thread::scope(|t| {
            let x = t.spawn(|| nas::twins(s, &for_nas, q.loose));
            let y = t.spawn(|| mac::twins(s, &for_mac, q.loose));
            (x.join().expect("no panics"), y.join().expect("no panics"))
        });
        if let Ok((c, whole)) = x {
            found.extend(c);
            sure_nas = whole;
        }
        if let Ok((c, whole)) = y {
            macs.extend(c);
            sure_mac = whole;
        }
        // Looking up by name can bring back near misses, so keep real partners only
        let (ck, mk): (HashSet<Key>, HashSet<Key>) =
            (found.iter().map(|c| key(c, q.loose)).collect(), macs.iter().map(|c| key(c, q.loose)).collect());
        let first: HashSet<String> = found.iter().take(r.nas.fetched).chain(macs.iter().take(r.mac.fetched)).map(|c| c.path.clone()).collect();
        found.retain(|c| first.contains(&c.path) || mk.contains(&key(c, q.loose)));
        macs.retain(|c| first.contains(&c.path) || ck.contains(&key(c, q.loose)));
    }
    r.files = list(q, ignore, found, macs, sure_nas, sure_mac);
    r
}

/// Keep the most (or least) recently modified, created or opened. Files with no such date go last.
fn pick(q: &Query, files: &mut Vec<Copy>) {
    let when = |c: &Copy| match q.order.as_str() {
        "created" => c.created,
        "opened" => c.opened,
        _ => c.modified,
    };
    files.sort_by(|a, b| match (when(a), when(b)) {
        (Some(x), Some(y)) => if q.least { x.cmp(&y) } else { y.cmp(&x) },
        (x, y) => y.is_some().cmp(&x.is_some()),
    });
    files.truncate(q.top);
}

/// `sure_nas` means a file that isn't in `found` really isn't on the NAS.
fn list(q: &Query, ignore: &[String], found: Vec<Copy>, macs: Vec<Copy>, sure_nas: bool, sure_mac: bool) -> Vec<File> {
    let mut seen = HashSet::new();
    let mut all: Vec<Copy> = found.into_iter().chain(macs).collect();
    // The same file can be in more than one Diskover index
    all.retain(|c| seen.insert(c.path.clone()));
    let mut groups: HashMap<Key, Vec<usize>> = HashMap::new();
    for (i, c) in all.iter().enumerate() {
        groups.entry(key(c, q.loose)).or_default().push(i);
    }
    let wanted = |c: &Copy| {
        // Still counts as a copy, so "Only on this Mac" stays true
        if ignored(c, ignore) {
            return false;
        }
        let group: Vec<&Copy> = groups[&key(c, q.loose)].iter().map(|&i| &all[i]).collect();
        let (nas, mac) = (group.iter().any(|c| c.on_nas), group.iter().any(|c| !c.on_nas));
        match q.show.as_str() {
            "both" => nas && mac,
            "differs" => nas && mac && !c.is_dir && group.iter().any(|x| x.size != c.size),
            "nas" => nas && !mac && sure_mac,
            "mac" => mac && !nas && sure_nas,
            _ => true,
        }
    };
    let mut keep: Vec<Copy> = all.iter().filter(|c| wanted(c)).cloned().collect();
    arrange(q, &mut keep);
    let mut same: HashMap<(Key, Option<u64>), Vec<String>> = HashMap::new();
    for c in all.iter().filter(|c| !c.is_dir) {
        same.entry((key(c, false), c.size)).or_default().push(c.path.clone());
    }
    keep.into_iter()
        .map(|c| File {
            kind: kind_of(&c.name, c.is_dir),
            ext: if c.is_dir { "Folder".into() } else { crate::extension(&c.name).to_uppercase() },
            same: same.get(&(key(&c, false), c.size)).map_or(vec![], |l| l.iter().filter(|p| **p != c.path).cloned().collect()),
            copy: c,
        })
        .collect()
}

/// Compare the way a person would, so "Track 2" comes before "Track 10".
fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let number = |c: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut n = String::new();
                    while let Some(d) = c.next_if(char::is_ascii_digit) {
                        n.push(d);
                    }
                    n.trim_start_matches('0').to_string()
                };
                let (x, y) = (number(&mut a), number(&mut b));
                match x.len().cmp(&y.len()).then_with(|| x.cmp(&y)) {
                    Ordering::Equal => {}
                    other => return other,
                }
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(&y);
                }
                a.next();
                b.next();
            }
        }
    }
}

/// Put files in the order asked for. Anything unknown goes last either way up.
fn arrange(q: &Query, files: &mut Vec<Copy>) {
    struct Sortable {
        name: String,
        folder: String,
        path: String,
        ext: String,
        misses: bool,
        file: Copy,
    }
    let typed: Vec<String> = q.words().yes.iter().map(|w| mac::plain(w)).collect();
    let mut list: Vec<Sortable> = files
        .drain(..)
        .map(|c| {
            let name = mac::plain(&c.name);
            Sortable {
                misses: !typed.iter().all(|w| mac::contains(&name, w)),
                // So "music/a" and "music/b" stay together, with "music-old" after
                folder: mac::plain(&c.folder).replace('/', "\u{1}"),
                path: mac::plain(&c.path).replace('/', "\u{1}"),
                ext: if c.is_dir { "folder".into() } else { crate::extension(&c.name) },
                name,
                file: c,
            }
        })
        .collect();
    let turn = |o: Ordering| if q.up { o } else { o.reverse() };
    fn known<T: Ord>(a: Option<T>, b: Option<T>, turn: impl Fn(Ordering) -> Ordering) -> Ordering {
        match (a, b) {
            (Some(a), Some(b)) => turn(a.cmp(&b)),
            (a, b) => b.is_some().cmp(&a.is_some()),
        }
    }
    list.sort_by(|a, b| {
        // Folders always come first, in name order, as they do in Windows
        let (da, db) = (a.file.is_dir, b.file.is_dir);
        if da != db {
            return db.cmp(&da);
        }
        if da {
            // For "best match", a folder whose own name matches beats one that only sits in a matching folder
            let best = if matches!(q.sort.as_str(), "name" | "type" | "size" | "date" | "where" | "folder" | "path" | "created" | "opened" | "tags") { Ordering::Equal } else { a.misses.cmp(&b.misses) };
            return best.then_with(|| natural(&a.name, &b.name)).then_with(|| b.file.on_nas.cmp(&a.file.on_nas)).then_with(|| natural(&a.folder, &b.folder));
        }
        let first = match q.sort.as_str() {
            "name" => turn(natural(&a.name, &b.name)),
            "type" => known(Some(&a.ext).filter(|e| !e.is_empty()), Some(&b.ext).filter(|e| !e.is_empty()), turn),
            "size" => known(a.file.size, b.file.size, turn),
            "date" => known(a.file.modified, b.file.modified, turn),
            "created" => known(a.file.created, b.file.created, turn),
            "opened" => known(a.file.opened, b.file.opened, turn),
            "tags" => known(a.file.tags.first(), b.file.tags.first(), turn),
            "path" => turn(natural(&a.path, &b.path)),
            "where" => turn(b.file.on_nas.cmp(&a.file.on_nas)),
            "folder" => turn(natural(&a.folder, &b.folder)),
            // Best match: names that match, before files that only sit in a matching folder
            _ => a.misses.cmp(&b.misses),
        };
        first
            .then_with(|| natural(&a.name, &b.name))
            .then_with(|| b.file.on_nas.cmp(&a.file.on_nas))
            .then_with(|| natural(&a.folder, &b.folder))
    });
    files.extend(list.into_iter().map(|s| s.file));
}

/// One folder offered while a path is being typed
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hint {
    /// What goes in the box
    pub value: String,
    /// The folder's own name
    pub label: String,
    /// Where it is, when the name alone doesn't say
    pub note: String,
    pub on_nas: bool,
}

/// How many folders to offer at once. The list scrolls.
const HINTS: usize = 200;

/// Folders to offer as a location is built up, one level at a time. Nothing is searched for: the box starts
/// with the places to begin from, and each folder taken leads to the folders directly inside it. What's
/// typed after the last slash narrows those by the start of their names.
///
/// With `exclude` the levels are the NAS's own, from the top of the share, and what's offered is a name or
/// a path such as music/old to leave out of searches. Without it they're full paths on this Mac, the NAS's
/// among them. Folders on the NAS come from the index, so they're offered even when it isn't connected.
pub fn hints(s: &Settings, text: &str, exclude: bool) -> Vec<Hint> {
    let text = text.trim_start();
    let same = |a: &str| a.nfc().collect::<String>().to_lowercase();
    let mut out: Vec<Hint> = vec![];
    if exclude {
        let text = text.trim_start_matches('/');
        let (under, prefix) = text.rsplit_once('/').map_or((None, text), |(u, p)| (Some(u.trim_end_matches('/')), p));
        let at = under.map_or(s.index_root.clone(), |u| format!("{}/{u}", s.index_root));
        for (_, name) in nas::folders(s, Some(&at), None, prefix, HINTS).unwrap_or_default() {
            let value = under.map_or(name.clone(), |u| format!("{u}/{name}"));
            if !s.ignore.iter().any(|i| same(i) == same(&value)) {
                out.push(Hint { value, label: name, note: String::new(), on_nas: true });
            }
        }
        return out;
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let typed = match text.strip_prefix('~') {
        Some(rest) if !home.is_empty() && (rest.is_empty() || rest.starts_with('/')) => format!("{home}{rest}"),
        _ => text.to_string(),
    };
    let last = |p: &str| p.rsplit('/').next().unwrap_or(p).to_string();
    if !typed.starts_with('/') {
        // The places to start from, narrowed by what's typed of their names
        if !s.mount.is_empty() {
            out.push(Hint { value: s.mount.clone(), label: s.name.clone(), note: s.mount.clone(), on_nas: true });
        }
        if !home.is_empty() {
            out.push(Hint { value: home.clone(), label: "This Mac".into(), note: home, on_nas: false });
        }
        out.retain(|h| same(&h.label).starts_with(&same(typed.trim())));
        return out;
    }
    let (parent, prefix) = typed.rsplit_once('/').map_or(("", typed.as_str()), |(p, n)| (p, n));
    let parent = if parent.is_empty() { "/" } else { parent };
    if s.on_nas(parent) {
        let at = format!("{}{}", s.index_root, &parent[s.mount.len()..]);
        for (_, name) in nas::folders(s, Some(&at), None, prefix, HINTS).unwrap_or_default() {
            out.push(Hint { value: format!("{parent}/{name}"), label: name, note: String::new(), on_nas: true });
        }
        return out;
    }
    let join = |name: &str| if parent == "/" { format!("/{name}") } else { format!("{parent}/{name}") };
    // The NAS's folder is offered even while it isn't connected
    if !s.mount.is_empty() && s.mount.rsplit_once('/').is_some_and(|(p, _)| p == parent) && same(&last(&s.mount)).starts_with(&same(prefix)) {
        out.push(Hint { value: s.mount.clone(), label: last(&s.mount), note: s.name.clone(), on_nas: true });
    }
    for name in inside_mac(parent, prefix, same) {
        if join(&name) != s.mount {
            out.push(Hint { value: join(&name), label: name, note: String::new(), on_nas: false });
        }
    }
    out.truncate(HINTS);
    out
}

/// Folders directly inside one on this Mac whose names begin with `prefix`. Hidden ones only once a dot is typed.
fn inside_mac(parent: &str, prefix: &str, same: impl Fn(&str) -> String) -> Vec<String> {
    let Ok(dir) = std::fs::read_dir(parent) else { return vec![] };
    let mut names: Vec<String> = dir
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| same(n).starts_with(&same(prefix)) && (prefix.starts_with('.') || !n.starts_with('.')))
        .collect();
    names.sort_by_key(|n| same(n));
    names.truncate(HINTS);
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_folders_on_this_mac_as_a_path_is_typed() {
        let dir = std::env::temp_dir().join(format!("uncrate-hints-{}", std::process::id()));
        for d in ["Alpha", "albums", ".alias", "Beta"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        std::fs::write(dir.join("alone.txt"), "").unwrap();
        let s = Settings { mount: "/Volumes/media".into(), ..Default::default() };
        let at = dir.to_str().unwrap();
        let names = |t: &str| hints(&s, &format!("{at}/{t}"), false).into_iter().map(|h| h.label).collect::<Vec<_>>();
        assert_eq!(names("al"), ["albums", "Alpha"]);
        assert_eq!(names(""), ["albums", "Alpha", "Beta"]);
        assert_eq!(names(".a"), [".alias"]);
        assert_eq!(hints(&s, &format!("{at}/be"), false)[0].value, format!("{at}/Beta"));
        // The NAS's own folder is offered under /Volumes even when it isn't connected
        assert!(hints(&s, "/Volumes/me", false).iter().any(|h| h.value == "/Volumes/media" && h.on_nas));
        // An empty box starts with the NAS, and typing a name narrows the starting places only
        let s = Settings { name: "Tower".into(), ..s };
        assert_eq!(hints(&s, "", false)[0].value, "/Volumes/media");
        assert_eq!(hints(&s, "to", false).len(), 1);
        assert!(hints(&s, "albums", false).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn c(path: &str, size: u64) -> Copy {
        let (folder, name) = path.rsplit_once('/').unwrap();
        Copy { name: name.into(), folder: folder.into(), path: path.into(), size: (size > 0).then_some(size), modified: Some(size as i64), on_nas: path.starts_with("/N"), ..Default::default() }
    }
    fn split(all: Vec<Copy>) -> (Vec<Copy>, Vec<Copy>) {
        all.into_iter().partition(|c| c.on_nas)
    }
    fn paths(q: &Query, all: Vec<Copy>) -> Vec<String> {
        let (n, m) = split(all);
        list(q, &[], n, m, true, true).into_iter().map(|f| f.copy.path).collect()
    }
    fn by(sort: &str, up: bool) -> Query {
        Query { sort: sort.into(), up, ..Default::default() }
    }

    #[test]
    fn every_file_has_its_own_row() {
        let got = paths(&by("name", true), vec![c("/N/a/x.mp3", 5), c("/N/b/x.mp3", 5), c("/M/x.mp3", 5), c("/N/a/x.mp3", 5)]);
        assert_eq!(got, ["/N/a/x.mp3", "/N/b/x.mp3", "/M/x.mp3"], "only a repeat of the same path is dropped");
    }

    #[test]
    fn sorts_both_ways() {
        let all = || vec![c("/N/b/Track 10.wav", 3), c("/M/a/track 2.flac", 9), c("/N/c/Track 1.mp3", 0)];
        assert_eq!(paths(&by("name", true), all()), ["/N/c/Track 1.mp3", "/M/a/track 2.flac", "/N/b/Track 10.wav"]);
        assert_eq!(paths(&by("name", false), all())[0], "/N/b/Track 10.wav");
        assert_eq!(paths(&by("type", true), all())[0], "/M/a/track 2.flac");
        assert_eq!(paths(&by("folder", true), all())[0], "/M/a/track 2.flac");
        assert_eq!(paths(&by("where", true), all())[2], "/M/a/track 2.flac");
        // No size goes last both ways
        assert_eq!(paths(&by("size", false), all()), ["/M/a/track 2.flac", "/N/b/Track 10.wav", "/N/c/Track 1.mp3"]);
        assert_eq!(paths(&by("size", true), all()), ["/N/b/Track 10.wav", "/M/a/track 2.flac", "/N/c/Track 1.mp3"]);
    }

    #[test]
    fn best_match_puts_names_before_folders() {
        let q = Query { text: "night".into(), sort: "best".into(), ..Default::default() };
        assert_eq!(paths(&q, vec![c("/N/night/a.mp3", 1), c("/N/x/z night.mp3", 1)])[0], "/N/x/z night.mp3");
    }

    #[test]
    fn show_filters() {
        let all = || vec![c("/N/a.mp3", 5), c("/M/A.mp3", 5), c("/N/b.mp3", 5), c("/M/b.mp3", 6), c("/N/c.flac", 5), c("/M/c.mp3", 1), c("/N/caf\u{e9}.mp3", 5), c("/M/cafe\u{301}.mp3", 5)];
        let show = |show: &str, loose| paths(&Query { show: show.into(), loose, ..by("name", true) }, all());
        assert_eq!(show("both", false).len(), 6);
        assert_eq!(show("both", true).len(), 8);
        assert_eq!(show("differs", false), ["/N/b.mp3", "/M/b.mp3"]);
        assert_eq!(show("nas", false), ["/N/c.flac"]);
        assert_eq!(show("mac", false), ["/M/c.mp3"]);
        // Not claimed unless we're sure
        let (n, m) = split(all());
        assert!(list(&Query { show: "nas".into(), ..by("name", true) }, &[], n, m, true, false).is_empty());
    }

    #[test]
    fn finds_copies_to_compare() {
        let (n, m) = split(vec![c("/N/a.mp3", 5), c("/N/x/a.mp3", 5), c("/M/a.mp3", 6)]);
        let f = list(&by("name", true), &[], n, m, true, true);
        assert_eq!(f[0].same, ["/N/x/a.mp3"]);
        assert!(f[2].same.is_empty());
    }

    #[test]
    fn an_ignored_copy_still_counts() {
        let (n, m) = split(vec![c("/N/appdata/a.mp3", 5), c("/M/a.mp3", 5), c("/M/b.mp3", 5)]);
        let q = Query { show: "mac".into(), ..by("name", true) };
        let got: Vec<String> = list(&q, &["appdata".into()], n, m, true, true).into_iter().map(|f| f.copy.path).collect();
        assert_eq!(got, ["/M/b.mp3"]);
    }

    #[test]
    fn folders_come_first_in_name_order() {
        let dir = |p: &str| Copy { is_dir: true, size: None, ..c(p, 0) };
        for sort in ["best", "name", "size", "date"] {
            for up in [true, false] {
                let mut l = vec![c("/M/b.mp3", 9), dir("/M/Zed"), c("/M/a.mp3", 1), dir("/M/alpha"), dir("/M/Beta 10"), dir("/M/Beta 2")];
                arrange(&by(sort, up), &mut l);
                let names: Vec<&str> = l.iter().map(|c| c.name.as_str()).collect();
                assert_eq!(names[..4], ["alpha", "Beta 2", "Beta 10", "Zed"], "{sort} {up}");
                assert!(!l[4].is_dir && !l[5].is_dir);
            }
        }
    }

    #[test]
    fn refine_rows() {
        let rule = |field: &str, how: &str, value: &str| Rule { field: field.into(), how: how.into(), value: value.into() };
        let f = c("/M/Music/Late Mixes/Night Bus (remix).FLAC", 5_000_000);
        let fits = |field: &str, how: &str, value: &str| rule(field, how, value).fits(&f, 1_000_000_000);
        assert!(fits("name", "contains", "bus (re") && !fits("name", "contains", "tram"));
        assert!(fits("name", "is", "night bus (remix)") && fits("name", "is", "Night Bus (remix).flac") && !fits("name", "is", "night"));
        assert!(fits("name", "isnt", "night") && !fits("name", "isnt", "night bus (remix)"));
        assert!(fits("name", "begins", "night b") && !fits("name", "begins", "bus"));
        assert!(fits("name", "ends", ".flac") && !fits("name", "ends", "bus"));
        assert!(fits("name", "prefixes", "rem ni") && !fits("name", "prefixes", "ight"));
        assert!(fits("name", "words", "bus night") && !fits("name", "words", "nigh"));
        assert!(fits("name", "all", "mix igh") && !fits("name", "all", "mix tram"));
        assert!(!fits("name", "contains", "late") && fits("any", "contains", "late") && fits("any", "words", "mixes bus"));
        assert!(fits("ext", "is", "mp3, .flac") && !fits("ext", "isnt", "flac") && fits("ext", "isnt", "mp3"));
        assert!(fits("kind", "is", "audio") && fits("kind", "isnt", "folder") && !fits("kind", "is", "video"));
        assert!(fits("size", "gt", "1000000") && !fits("size", "lt", "1000000"));
        // "modified" is 5,000,000 in these tests
        assert!(fits("modified", "after", "4000000") && fits("modified", "before", "6000000") && !fits("modified", "within", "86400"));
        assert!(!rule("name", "contains", " ").on() && !rule("kind", "is", "any").on());
        let q = Query { rules: vec![rule("tags", "is", "Work")], ..Default::default() };
        assert!(q.ready() && q.mac_only());
        assert!(!Query { rules: vec![rule("opened", "within", "86400")], ..Default::default() }.mac_only());
    }

    #[test]
    fn the_limit_keeps_the_most_recent() {
        let mut all = vec![c("/N/a", 10), c("/M/b", 30), c("/N/c", 20), Copy { modified: None, ..c("/M/d", 0) }];
        let q = Query { top: 2, ..Default::default() };
        pick(&q, &mut all);
        assert_eq!(all.iter().map(|c| c.path.as_str()).collect::<Vec<_>>(), ["/M/b", "/N/c"]);
        let mut all = vec![c("/N/a", 10), c("/M/b", 30), Copy { modified: None, ..c("/M/d", 0) }];
        pick(&Query { top: 2, least: true, ..Default::default() }, &mut all);
        assert_eq!(all.iter().map(|c| c.path.as_str()).collect::<Vec<_>>(), ["/N/a", "/M/b"]);
    }

    #[test]
    fn only_the_latest_search_matters() {
        assert!(!stale(0) && !stale(LATEST.load(AtomicOrdering::SeqCst)));
        LATEST.store(7, AtomicOrdering::SeqCst);
        assert!(stale(6) && !stale(7) && !stale(0));
        LATEST.store(0, AtomicOrdering::SeqCst);
    }

    #[test]
    fn typed_text_is_taken_apart() {
        let w = |t: &str| Query { text: t.into(), ..Default::default() }.words();
        let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(w("night \"midnight  tram\" -remix -\"live at\" .FLAC"), Words { yes: v(&["night", "midnight  tram"]), no: v(&["remix", "live at"]), exts: v(&["flac"]) });
        // Pasted names, curly quotes and half-typed text
        assert_eq!(w("Ferry - Tram a-b").yes, ["Ferry", "-", "Tram", "a-b"]);
        assert_eq!(w("\u{201c}one two\u{201d}three").yes, ["one two", "three"]);
        assert_eq!(w("\"half typed").yes, ["half typed"]);
        for t in ["-", "\"", "-\"", "\"\"", " - ", "--"] {
            assert!(!Query { text: t.into(), ..Default::default() }.ready() && w(t).no.is_empty(), "{t}");
        }
    }

    #[test]
    fn short_text_is_not_searched() {
        for (t, want) in [("", false), ("a", false), ("* ?", false), ("-remix", false), ("dj", true), (".flac", true)] {
            assert_eq!(Query { text: t.into(), ..Default::default() }.ready(), want, "{t}");
        }
    }
}
