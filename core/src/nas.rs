//! Files on the NAS, from the Diskover index in Elasticsearch.

use crate::find::{Query, Rule, Words};
use crate::{extensions, Copy, Settings};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use unicode_normalization::UnicodeNormalization;

pub const LIMIT: usize = 500;
const TWIN_LIMIT: usize = 2000;

#[derive(Debug, Default)]
pub struct Found {
    pub copies: Vec<Copy>,
    pub total: u64,
    pub at_least: bool,
    /// How many more matched, but are in a folder to leave out
    pub hidden: u64,
    /// How many of the matches are folders
    pub folders: u64,
}

/// Files copied from a Mac can store accents in a different form from the one
/// you type, so look for both.
fn forms(s: &str) -> BTreeSet<String> {
    [s.nfc().collect(), s.nfd().collect()].into()
}

fn contains(field: &str, word: &str, boost: u32) -> Value {
    let value = format!("*{}*", word.replace('\\', "\\\\"));
    json!({"wildcard": {field: {"value": value, "case_insensitive": true, "boost": boost}}})
}

fn body(size: usize, sort: Value, query: Value) -> Value {
    json!({
        "size": size,
        "track_total_hits": 10000,
        "_source": ["name", "parent_path", "size", "mtime", "atime", "type"],
        "sort": sort,
        "query": {"bool": query},
    })
}

/// Only the part of the index that's inside the shared folder.
fn inside(root: &str) -> Value {
    json!({"bool": {"should": [
        {"term": {"parent_path": root}},
        {"prefix": {"parent_path": format!("{root}/")}},
    ], "minimum_should_match": 1}})
}

/// Any of these folders, and everything in them.
fn in_folders(s: &Settings, folders: &[String]) -> Value {
    let root = s.index_root.as_str();
    let plain = |s: &str| s.replace('\\', "\\\\").replace('*', "\\*").replace('?', "\\?");
    let wild = |field: &str, value: String| json!({"wildcard": {field: {"value": value, "case_insensitive": true}}});
    let root = plain(root);
    let mut any = vec![];
    // A full path is one folder. On the NAS that's a place in the index; on this Mac it's nothing here.
    // "=" in front: only what's directly in that folder, not its subfolders
    for f in folders.iter().filter_map(|f| f.strip_prefix('=')) {
        let Some(rest) = f.strip_prefix(s.mount.as_str()).filter(|r| !s.mount.is_empty() && r.starts_with('/')) else { continue };
        for at in forms(&format!("{}{rest}", s.index_root)) {
            any.push(json!({"bool": {"filter": [{"term": {"type": "file"}}, {"term": {"parent_path": at}}]}}));
        }
    }
    for f in folders.iter().filter(|f| f.starts_with('/')) {
        let Some(rest) = f.strip_prefix(s.mount.as_str()).filter(|r| !s.mount.is_empty() && r.starts_with('/')) else { continue };
        for at in forms(&format!("{}{rest}", s.index_root)) {
            let (above, name) = at.rsplit_once('/').unwrap_or(("", at.as_str()));
            any.push(json!({"term": {"parent_path": at}}));
            any.push(json!({"prefix": {"parent_path": format!("{at}/")}}));
            any.push(json!({"bool": {"filter": [{"term": {"type": "directory"}}, {"term": {"name": name}}, {"term": {"parent_path": above}}]}}));
        }
    }
    for f in folders.iter().filter(|f| !f.starts_with('/') && !f.starts_with('=')).flat_map(|f| forms(f)) {
        let (above, name) = f.rsplit_once('/').map_or(("", f.as_str()), |(a, n)| (a, n));
        let (above, name, f) = (plain(above), plain(name), plain(&f));
        for start in [format!("{root}/"), format!("{root}/*/")] {
            any.push(wild("parent_path", format!("{start}{f}")));
            any.push(wild("parent_path", format!("{start}{f}/*")));
            if !above.is_empty() {
                any.push(json!({"bool": {"filter": [{"term": {"type": "directory"}}, wild("name", name.clone()), wild("parent_path", format!("{start}{above}"))]}}));
            }
        }
        if above.is_empty() {
            any.push(json!({"bool": {"filter": [{"term": {"type": "directory"}}, wild("name", name)]}}));
        }
    }
    if any.is_empty() {
        return json!({"match_none": {}});
    }
    json!({"bool": {"should": any, "minimum_should_match": 1}})
}

/// One Refine row as a filter, and whether it's one to leave out.
/// None if the index can't answer it.
fn rule_filter(r: &Rule, now: i64) -> Option<(Value, bool)> {
    let wild = |field: &str, value: String| json!({"wildcard": {field: {"value": value, "case_insensitive": true}}});
    let regex = |field: &str, value: String| json!({"regexp": {field: {"value": value, "case_insensitive": true}}});
    let any = |list: Vec<Value>| json!({"bool": {"should": list, "minimum_should_match": 1}});
    let every = |list: Vec<Value>| json!({"bool": {"filter": list}});
    let (how, value) = (r.how.as_str(), r.value.trim());
    let escape = |s: &str, special: &str| s.chars().flat_map(|c| if special.contains(c) { vec!['\\', c] } else { vec![c] }).collect::<String>();
    let plain = |s: &str| escape(s, "\\*?");
    let exact = |s: &str| escape(s, "\\.?+*|{}[]()\"#@&<>~");
    let edge = "[^a-zA-Z0-9]";
    let text = |fields: &[&str]| {
        // One test, in either form of an accent and in any of the fields
        let one = |make: &dyn Fn(&str, &str) -> Value, v: &str| any(forms(v).iter().flat_map(|f| fields.iter().map(move |field| make(field, f))).collect());
        let words = |make: &dyn Fn(&str, &str) -> Value| every(value.split_whitespace().map(|w| one(make, w)).collect());
        match how {
            // The name, with or without its extension
            "is" | "isnt" => any(vec![one(&|f, v| wild(f, plain(v)), value), one(&|f, v| regex(f, format!("{}\\.[^. ]{{1,5}}", exact(v))), value)]),
            "begins" => one(&|f, v| wild(f, format!("{}*", plain(v))), value),
            "ends" => one(&|f, v| wild(f, format!("*{}", plain(v))), value),
            "prefixes" => words(&|f, v| regex(f, format!("(.*{edge})?{}.*", exact(v)))),
            "words" => words(&|f, v| regex(f, format!("(.*{edge})?{}({edge}.*)?", exact(v)))),
            "all" => words(&|f, v| wild(f, format!("*{}*", plain(v)))),
            _ => one(&|f, v| wild(f, format!("*{}*", plain(v))), value),
        }
    };
    let date = |field: &str| {
        let range = match how {
            "before" => json!({"lt": r.number(), "format": "epoch_second"}),
            "after" => json!({"gte": r.number(), "format": "epoch_second"}),
            _ => json!({"gte": now - r.number(), "format": "epoch_second"}),
        };
        json!({"range": {field: range}})
    };
    let not = how == "isnt";
    Some(match r.field.as_str() {
        "name" => (text(&["name"]), not),
        "any" if matches!(how, "is" | "isnt" | "begins" | "ends") => (text(&["name"]), not),
        "any" => (text(&["name", "parent_path"]), false),
        "ext" => (every(vec![json!({"term": {"type": "file"}}), json!({"terms": {"extension": r.exts()}})]), not),
        "kind" if value == "folder" => (json!({"term": {"type": "directory"}}), not),
        "kind" => (every(vec![json!({"term": {"type": "file"}}), json!({"terms": {"extension": extensions(value)}})]), not),
        "size" => (every(vec![json!({"term": {"type": "file"}}), json!({"range": {"size": {if how == "lt" { "lt" } else { "gte" }: r.number()}}})]), false),
        "modified" => (date("mtime"), false),
        "opened" => (date("atime"), false),
        _ => return None,
    })
}

pub fn search_query(s: &Settings, q: &Query) -> Value {
    let Words { yes, no, exts } = q.words();
    let root = s.index_root.as_str();
    let any_form = |w: &String| {
        let any: Vec<Value> = forms(w)
            .iter()
            .flat_map(|f| [contains("name", f, 5), contains("parent_path", f, 1)])
            .collect();
        json!({"bool": {"should": any, "minimum_should_match": 1}})
    };
    let must: Vec<Value> = yes.iter().map(any_form).collect();
    let mut must_not: Vec<Value> = no.iter().map(any_form).collect();
    let mut filter = vec![match q.kind.as_str() {
        "any" | "" => json!({"terms": {"type": ["file", "directory"]}}),
        "folder" => json!({"term": {"type": "directory"}}),
        _ => json!({"term": {"type": "file"}}),
    }];
    if !extensions(&q.kind).is_empty() {
        filter.push(json!({"terms": {"extension": extensions(&q.kind)}}));
    }
    if !exts.is_empty() {
        filter.push(json!({"terms": {"extension": exts}}));
    }
    // One folder, or everything shared
    let mut scopes: Vec<Value> = q
        .scopes()
        .iter()
        .filter(|i| s.on_nas(&i.path))
        .map(|i| {
            let at = format!("{root}{}", &i.path[s.mount.len()..]);
            // Browsing lists only what's directly in the folder, and so does a folder without its subfolders
            if q.list || i.shallow { json!({"term": {"parent_path": at}}) } else { inside(&at) }
        })
        .collect();
    match scopes.len() {
        0 => filter.push(inside(root)),
        1 => filter.push(scopes.remove(0)),
        _ => filter.push(json!({"bool": {"should": scopes, "minimum_should_match": 1}})),
    }
    if q.min_size > 0 {
        filter.push(json!({"range": {"size": {"gte": q.min_size}}}));
    }
    let now = crate::find::now();
    for (test, not) in q.active().filter_map(|r| rule_filter(r, now)) {
        if not { must_not.push(test) } else { filter.push(test) }
    }
    // Sorted here, before the limit, so "biggest first" really has the biggest
    let order = if q.up { "asc" } else { "desc" };
    let first = match q.sort.as_str() {
        "name" => json!({"name": order}),
        "type" => json!({"extension": {"order": order, "missing": "_last"}}),
        "size" => json!({"size": {"order": order, "missing": "_last"}}),
        "date" => json!({"mtime": {"order": order, "missing": "_last"}}),
        "folder" | "path" => json!({"parent_path": order}),
        "opened" => json!({"atime": {"order": order, "missing": "_last"}}),
        _ => json!("_score"),
    };
    if q.few && !q.list && !s.ignore.is_empty() {
        // The small menu doesn't say how many are hidden, so just leave them out
        must_not.push(in_folders(s, &s.ignore));
    }
    let size = q.cap().min(PAGE);
    // "directory" sorts before "file", which puts folders first, as the window shows them
    let sort = if q.top > 0 {
        // Only the most (or least) recent few are wanted, whatever they are
        let field = if q.order == "opened" { "atime" } else { "mtime" };
        json!([{field: {"order": if q.least { "asc" } else { "desc" }, "missing": "_last"}}, {"name": "asc"}, {"parent_path": "asc"}])
    } else {
        json!([{"type": "asc"}, first, {"name": "asc"}, {"parent_path": "asc"}])
    };
    let mut all = body(size, sort, json!({"must": must, "must_not": must_not, "filter": filter}));
    // Counted apart from files, for "3 folders | 19 files"
    let folder = json!({"term": {"type": "directory"}});
    all["aggs"] = json!({"folders": {"filter": folder}});
    if !q.few && !q.list && !s.ignore.is_empty() {
        // Left out after matching, so they can still be counted
        let out = in_folders(s, &s.ignore);
        all["aggs"] = json!({"hidden": {"filter": out}, "folders": {"filter": {"bool": {"filter": [folder], "must_not": [out]}}}});
        all["post_filter"] = json!({"bool": {"must_not": out}});
    }
    all
}

/// Everything on the NAS with one of these names. With `loose`, names are given
/// without their extension and any extension matches.
fn twin_query(root: &str, names: &[String], loose: bool) -> Value {
    let any: Vec<Value> = names
        .iter()
        .flat_map(|n| forms(n))
        .flat_map(|n| {
            let exact = json!({"term": {"name": {"value": n, "case_insensitive": true}}});
            let other = json!({"prefix": {"name": {"value": format!("{n}."), "case_insensitive": true}}});
            if loose { vec![exact, other] } else { vec![exact] }
        })
        .collect();
    body(
        TWIN_LIMIT,
        json!([{"name": "asc"}, {"parent_path": "asc"}]),
        json!({"filter": [{"terms": {"type": ["file", "directory"]}}, inside(root), {"bool": {"should": any, "minimum_should_match": 1}}]}),
    )
}

/// Diskover stores UTC times such as 2026-12-26T09:10:00
pub fn epoch(iso: &str) -> Option<i64> {
    let n = |a: usize, b: usize| iso.get(a..b)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let (h, min, s) = (n(11, 13).unwrap_or(0), n(14, 16).unwrap_or(0), n(17, 19).unwrap_or(0));
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468;
    Some(days * 86400 + h * 3600 + min * 60 + s)
}

/// The other way: 1798275000 to 2026-12-26T09:10:00Z
pub fn iso(t: i64) -> String {
    let (days, rest) = (t.div_euclid(86400), t.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// Index path to (folder inside the share, full path on this Mac).
fn map_path(s: &Settings, parent: &str, name: &str) -> (String, String) {
    let full = format!("{}/{}", parent.trim_end_matches('/'), name);
    let rel = match full.strip_prefix(s.index_root.as_str()) {
        Some(r) if r.is_empty() || r.starts_with('/') => r,
        _ => full.as_str(),
    };
    let folder = rel.rsplit_once('/').map_or("", |(f, _)| f).trim_start_matches('/');
    (folder.to_string(), format!("{}{}", s.mount, rel))
}

fn parse(s: &Settings, reply: &Value) -> Found {
    let copies: Vec<Copy> = reply["hits"]["hits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|h| {
            let src = &h["_source"];
            let name = src["name"].as_str()?;
            let (folder, path) = map_path(s, src["parent_path"].as_str()?, name);
            Some(Copy {
                name: name.into(),
                folder,
                path,
                size: src["size"].as_u64(),
                modified: src["mtime"].as_str().and_then(epoch),
                opened: src["atime"].as_str().and_then(epoch),
                is_dir: src["type"] == "directory",
                on_nas: true,
                ..Default::default()
            })
        })
        .collect();
    let total = &reply["hits"]["total"];
    Found {
        total: total["value"].as_u64().unwrap_or(copies.len() as u64),
        at_least: total["relation"] == "gte",
        hidden: reply["aggregations"]["hidden"]["doc_count"].as_u64().unwrap_or(0),
        folders: reply["aggregations"]["folders"]["doc_count"].as_u64().unwrap_or(0),
        copies,
    }
}

/// One connection is kept open between searches, as opening it each time is slow.
/// It isn't kept for long, in case the Mac has slept or changed network since.
static AGENT: Mutex<Option<ureq::Agent>> = Mutex::new(None);

fn agent(fresh: bool) -> ureq::Agent {
    let mut kept = AGENT.lock().unwrap();
    if fresh || kept.is_none() {
        *kept = Some(
            ureq::Agent::config_builder()
                .timeout_connect(Some(Duration::from_secs(4)))
                .max_idle_age(Duration::from_secs(20))
                .http_status_as_error(false)
                .proxy(None)
                .build()
                .into(),
        );
    }
    kept.clone().expect("just set")
}

fn post(s: &Settings, query: &Value, limit: Duration) -> Result<Value, String> {
    post_to(s, "diskover-*", query, limit)
}

fn post_to(s: &Settings, index: &str, query: &Value, limit: Duration) -> Result<Value, String> {
    let send = |agent: ureq::Agent| {
        agent
            .post(format!("{}/{index}/_search", s.es_url))
            .config()
            .timeout_global(Some(limit))
            .build()
            .header("Content-Type", "application/json")
            .send(query.to_string())
    };
    let lost = |e: ureq::Error| {
        format!(
            "Can't reach the Diskover index at {}. Check you're on your home network and the Elasticsearch \
             container is running. If macOS asked about local network access, allow it in System Settings > \
             Privacy & Security > Local Network. ({e})",
            s.es_url
        )
    };
    let from = Instant::now();
    let mut resp = match send(agent(false)) {
        // A kept connection can have gone away. That fails at once, so try a new one.
        Err(_) if from.elapsed() < Duration::from_secs(1) => send(agent(true)),
        other => other,
    }
    .map_err(lost)?;
    let status = resp.status();
    let text = resp.body_mut().with_config().limit(50 << 20).read_to_string().map_err(lost)?;
    let reply: Value = serde_json::from_str(&text)
        .map_err(|_| format!("{} replied, but not like Elasticsearch does (HTTP {status}).", s.es_url))?;
    if !reply["error"].is_null() {
        let why = reply["error"]["root_cause"][0]["reason"]
            .as_str()
            .or(reply["error"]["reason"].as_str())
            .unwrap_or("no reason given");
        return Err(format!("The Diskover index couldn't run that search: {why}"));
    }
    if reply["_shards"]["total"] == 0 && index == "diskover-*" {
        return Err(NO_INDEX.into());
    }
    Ok(reply)
}

/// Elasticsearch hands over at most 10,000 at once, so a long list comes in pages
const PAGE: usize = 5000;

pub fn search(s: &Settings, q: &Query) -> Result<Found, String> {
    let mut ask = search_query(s, q);
    if !q.few {
        // The footer gives the real number, however many there are
        ask["track_total_hits"] = json!(true);
    }
    let mut reply = post(s, &ask, Duration::from_secs(30))?;
    let mut found = parse(s, &reply);
    ask.as_object_mut().expect("an object").remove("aggs");
    ask["track_total_hits"] = json!(false);
    loop {
        let hits = reply["hits"]["hits"].as_array().map_or(&[][..], |h| h.as_slice());
        let left = q.cap().saturating_sub(found.copies.len());
        // Carry on from the last one, if the page was full and more are wanted
        let after = hits.last().map(|h| h["sort"].clone()).filter(|v| v.is_array());
        let (Some(after), false) = (after, left == 0 || hits.len() < ask["size"].as_u64().unwrap_or(0) as usize || crate::find::stale(q.turn)) else { break };
        ask["search_after"] = after;
        ask["size"] = json!(left.min(PAGE));
        reply = post(s, &ask, Duration::from_secs(30))?;
        let more = parse(s, &reply).copies;
        if more.is_empty() {
            break;
        }
        found.copies.extend(more);
    }
    Ok(found)
}

/// Find copies by name. The flag is false if there were too many to list, so a
/// name that's missing from the answer might still be on the NAS.
pub fn twins(s: &Settings, names: &[String], loose: bool) -> Result<(Vec<Copy>, bool), String> {
    let (mut all, mut complete) = (vec![], true);
    for part in names.chunks(200) {
        let found = parse(s, &post(s, &twin_query(&s.index_root, part, loose), Duration::from_secs(30))?);
        complete &= found.total as usize <= found.copies.len();
        all.extend(found.copies);
    }
    Ok((all, complete))
}

/// When Diskover last looked at one folder, in seconds since 1970.
#[derive(Debug, PartialEq, Serialize)]
pub struct Scan {
    pub path: String,
    pub finished: Option<i64>,
    /// It has started again since
    pub running: bool,
}

/// A scan that started longer ago than this and never finished has failed
const STUCK: i64 = 36 * 3600;

/// Diskover adds a note to the index when a scan starts, and another when it ends.
fn scans_from(reply: &Value, root: &str, now: i64) -> Vec<Scan> {
    let mut notes: BTreeMap<String, (Option<i64>, Option<i64>)> = BTreeMap::new();
    for h in reply["hits"]["hits"].as_array().into_iter().flatten() {
        let src = &h["_source"];
        let Some(path) = src["path"].as_str() else { continue };
        let path = if path == "/" { path } else { path.trim_end_matches('/') };
        // Only scans that cover some of the shared folder
        let covers = |a: &str, b: &str| a == b || b.starts_with(&format!("{}/", a.trim_end_matches('/')));
        if !covers(path, root) && !covers(root, path) {
            continue;
        }
        let note = notes.entry(path.to_string()).or_default();
        let at = |f: &str| src[f].as_str().and_then(epoch);
        note.0 = note.0.max(at("start_at"));
        note.1 = note.1.max(at("end_at"));
    }
    notes
        .into_iter()
        .map(|(path, (start, finished))| Scan { path, finished, running: start.is_some_and(|t| Some(t) > finished && now - t < STUCK) })
        .filter(|s| s.running || s.finished.is_some())
        .collect()
}

pub fn scans(s: &Settings) -> Result<Vec<Scan>, String> {
    let q = json!({"size": 500, "_source": ["path", "start_at", "end_at"], "query": {"bool": {"filter": [{"term": {"type": "indexinfo"}}]}}});
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    Ok(scans_from(&post(s, &q, Duration::from_secs(8))?, &s.index_root, now))
}

/// What the Index page shows about the index searches use
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct IndexInfo {
    /// None if nothing has been scanned yet
    pub index: Option<String>,
    /// The folder the scan started from
    pub root: String,
    pub files: u64,
    pub folders: u64,
    /// The sizes of all the files added up
    pub bytes: u64,
    /// When the last scan to finish started and ended
    pub started: Option<i64>,
    pub finished: Option<i64>,
    /// One has started since
    pub running: bool,
    /// How long Elasticsearch took to answer
    pub ms: u64,
}

pub fn index_info(s: &Settings) -> Result<IndexInfo, String> {
    let from = std::time::Instant::now();
    let Some((index, root)) = newest_index(s)? else {
        return Ok(IndexInfo { root: s.index_root.clone(), ms: from.elapsed().as_millis() as u64, ..Default::default() });
    };
    let ms = from.elapsed().as_millis() as u64;
    let q = json!({
        "size": 0,
        "aggs": {
            "files": {"filter": {"term": {"type": "file"}}, "aggs": {"bytes": {"sum": {"field": "size"}}}},
            "folders": {"filter": {"term": {"type": "directory"}}},
            "notes": {"filter": {"term": {"type": "indexinfo"}}, "aggs": {"all": {"top_hits": {"size": 50, "_source": ["path", "start_at", "end_at"]}}}}
        }
    });
    let a = &post_to(s, &format!("{index}*"), &q, Duration::from_secs(15))?["aggregations"];
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let (mut starts, mut ends) = (vec![], vec![]);
    for h in a["notes"]["all"]["hits"]["hits"].as_array().into_iter().flatten() {
        starts.extend(h["_source"]["start_at"].as_str().and_then(epoch));
        ends.extend(h["_source"]["end_at"].as_str().and_then(epoch));
    }
    let finished = ends.iter().copied().max();
    let latest = starts.iter().copied().max();
    Ok(IndexInfo {
        index: Some(index),
        root,
        files: a["files"]["doc_count"].as_u64().unwrap_or(0),
        folders: a["folders"]["doc_count"].as_u64().unwrap_or(0),
        bytes: a["files"]["bytes"]["value"].as_f64().unwrap_or(0.0) as u64,
        started: finished.and_then(|f| starts.iter().copied().filter(|t| *t <= f).max()),
        finished,
        running: latest.is_some_and(|t| finished.is_none_or(|f| t > f) && now - t < STUCK),
        ms,
    })
}

/// The window offers to start a scan when it sees this
pub const NO_INDEX: &str = "There's no Diskover index yet, so the NAS can't be searched.";

/// Is this a name Diskover would give an index? It goes into a command, so be strict.
/// Folders in the index whose names begin with `prefix`, as (the folder they're in, name), in name order.
/// `parent` is a folder in the index to look directly inside. Without it the whole share is looked through,
/// or with `under` only folders whose own folder's path ends with it ("music" finds music/o...).
pub fn folders(s: &Settings, parent: Option<&str>, under: Option<&str>, prefix: &str, limit: usize) -> Result<Vec<(String, String)>, String> {
    let plain = |t: &str| t.replace('\\', "\\\\").replace('*', "\\*").replace('?', "\\?");
    let wild = |field: &str, value: String| json!({"wildcard": {field: {"value": value, "case_insensitive": true}}});
    let mut filter = vec![json!({"term": {"type": "directory"}})];
    if !prefix.is_empty() {
        let any: Vec<Value> = forms(prefix).iter().map(|f| wild("name", format!("{}*", plain(f)))).collect();
        filter.push(json!({"bool": {"should": any, "minimum_should_match": 1}}));
    }
    match (parent, under) {
        (Some(p), _) => filter.push(json!({"term": {"parent_path": p}})),
        (None, Some(u)) => {
            filter.push(inside(&s.index_root));
            filter.push(wild("parent_path", format!("*/{}", plain(u))));
        }
        (None, None) => filter.push(inside(&s.index_root)),
    }
    let q = json!({"size": limit, "_source": ["name", "parent_path"], "sort": [{"name": "asc"}], "query": {"bool": {"filter": filter}}});
    let reply = post(s, &q, Duration::from_secs(4))?;
    Ok(reply["hits"]["hits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|h| Some((h["_source"]["parent_path"].as_str()?.to_string(), h["_source"]["name"].as_str()?.to_string())))
        .collect())
}

/// Where something in the index is: (its folder under the share, its path on this Mac)
pub fn place(s: &Settings, parent: &str, name: &str) -> (String, String) {
    map_path(s, parent, name)
}

pub fn index_name(name: &str) -> bool {
    name.starts_with("diskover-") && name.len() <= 200 && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
}

/// The index that the last scan covering the shared folder filled, and the folder
/// that scan started from, if there is one.
pub fn newest_index(s: &Settings) -> Result<Option<(String, String)>, String> {
    let q = json!({"size": 500, "_source": ["path", "start_at", "end_at"], "query": {"bool": {"filter": [{"term": {"type": "indexinfo"}}]}}});
    let reply = match post(s, &q, Duration::from_secs(8)) {
        Err(e) if e == NO_INDEX => return Ok(None),
        other => other?,
    };
    let root = s.index_root.trim_end_matches('/');
    let mut best: Option<((bool, i64), String, String)> = None;
    for h in reply["hits"]["hits"].as_array().into_iter().flatten() {
        let (Some(index), Some(path)) = (h["_index"].as_str(), h["_source"]["path"].as_str()) else { continue };
        let path = if path == "/" { path } else { path.trim_end_matches('/') };
        // The scan of the folder itself, or failing that of one above it
        let exact = path == root;
        if !(exact || root.starts_with(&format!("{}/", path.trim_end_matches('/')))) || !index_name(index) {
            continue;
        }
        let at = ["start_at", "end_at"].iter().filter_map(|f| h["_source"][*f].as_str().and_then(epoch)).max().unwrap_or(0);
        if best.as_ref().is_none_or(|(t, _, _)| (exact, at) > *t) {
            best = Some(((exact, at), index.to_string(), path.to_string()));
        }
    }
    Ok(best.map(|(_, i, p)| (i, p)))
}

/// How many files and folders one index holds so far. Nought if it isn't there yet.
pub fn count_in(s: &Settings, index: &str) -> Result<u64, String> {
    let q = json!({"size": 0, "track_total_hits": true, "query": {"bool": {"filter": [{"terms": {"type": ["file", "directory"]}}]}}});
    // The star stops Elasticsearch complaining while the index is being replaced
    let target = if index_name(index) { format!("{index}*") } else { "diskover-*".into() };
    Ok(post_to(s, &target, &q, Duration::from_secs(8))?["hits"]["total"]["value"].as_u64().unwrap_or(0))
}

/// How many entries the index holds, for the health check.
pub fn count(s: &Settings) -> Result<u64, String> {
    let q = json!({"size": 0, "track_total_hits": true});
    Ok(post(s, &q, Duration::from_secs(8))?["hits"]["total"]["value"].as_u64().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(text: &str) -> Query {
        Query { text: text.into(), ..Default::default() }
    }
    fn at(root: &str) -> Settings {
        Settings { index_root: root.into(), mount: "/Volumes/media".into(), ..Default::default() }
    }

    #[test]
    fn several_folders_to_search_in() {
        use crate::find::In;
        let s = at("/data");
        let ins = vec![In { path: "/Volumes/media/music".into(), shallow: false }, In { path: "/Volumes/media/films".into(), shallow: true }, In { path: "/Users/me/Music".into(), shallow: false }];
        let v = search_query(&s, &Query { ins: ins.clone(), ..q("abc") }).to_string();
        // Each NAS folder is a choice, the one without its subfolders by its own path alone, and the Mac's isn't asked about
        assert!(v.contains(r#"{"prefix":{"parent_path":"/data/music/"}}"#) && v.contains(r#"{"term":{"parent_path":"/data/films"}}"#), "{v}");
        assert!(!v.contains(r#"{"prefix":{"parent_path":"/data/films/"}}"#) && !v.contains("Users") && !v.contains(r#"{"prefix":{"parent_path":"/data/"}}"#), "{v}");
        // The folder that's open comes before any chosen in Refine
        let open = search_query(&s, &Query { within: "/Volumes/media/tv".into(), ins, ..q("abc") }).to_string();
        assert!(open.contains("/data/tv") && !open.contains("/data/music"), "{open}");
        // And with none on the NAS, the whole share
        assert!(Query { ins: vec![In { path: "/Users/me/Music".into(), shallow: false }], ..q("") }.ready());
    }

    #[test]
    fn a_full_path_is_left_out_by_its_place_in_the_index() {
        let s = Settings { ignore: vec!["/Volumes/media/music/old".into(), "/Users/me/Library".into()], ..at("/data") };
        let out = in_folders(&s, &s.ignore).to_string();
        assert!(out.contains(r#"{"term":{"parent_path":"/data/music/old"}}"#) && out.contains(r#"{"prefix":{"parent_path":"/data/music/old/"}}"#), "{out}");
        assert!(out.contains(r#"{"term":{"name":"old"}}"#) && out.contains(r#"{"term":{"parent_path":"/data/music"}}"#), "{out}");
        assert!(!out.contains("Library") && !out.contains("wildcard"), "{out}");
        // Only folders on this Mac: nothing on the NAS is left out
        assert_eq!(in_folders(&s, &["/Users/me/Library".to_string()]), json!({"match_none": {}}));
        // Without its subfolders: only the files directly in it
        let own = in_folders(&s, &["=/Volumes/media/music/old".to_string()]).to_string();
        assert!(own.contains(r#"{"term":{"type":"file"}}"#) && own.contains(r#"{"term":{"parent_path":"/data/music/old"}}"#) && !own.contains("prefix"), "{own}");
    }

    #[test]
    fn words_folders_and_ignored_folders() {
        let s = Settings { ignore: vec!["appdata".into(), "music/o*d".into()], ..at("/data") };
        let v = search_query(&s, &Query { within: "/Volumes/media/music/x".into(), ..q("\"midnight tram\" -remix") });
        assert_eq!(v["query"]["bool"]["must"][0]["bool"]["should"][0]["wildcard"]["name"]["value"], "*midnight tram*");
        assert_eq!(v["query"]["bool"]["must_not"][0]["bool"]["should"][1]["wildcard"]["parent_path"]["value"], "*remix*");
        assert!(v["query"]["bool"]["filter"].to_string().contains(r#""/data/music/x/""#));
        let out = v["post_filter"].to_string();
        for want in [r#""/data/appdata""#, r#""/data/*/appdata/*""#, r#""/data/music/o\\*d/*""#] {
            assert!(out.contains(want), "{want} in {out}");
        }
        assert!(search_query(&Settings { ignore: vec![], ..at("/data") }, &q("abc")).get("post_filter").is_none());
    }

    #[test]
    fn the_small_menu_asks_for_less() {
        let s = Settings { ignore: vec!["appdata".into()], ..at("/data") };
        let v = search_query(&s, &Query { few: true, ..q("night") });
        assert_eq!(v["size"], crate::find::FEW);
        assert_eq!(search_query(&s, &Query { limit: 2000, ..q("night") })["size"], 2000);
        assert_eq!(search_query(&s, &Query { limit: 80_000, ..q("night") })["size"], PAGE);
        assert!(v["aggs"].get("hidden").is_none() && v["aggs"].get("folders").is_some() && v.get("post_filter").is_none());
        assert!(v["query"]["bool"]["must_not"].to_string().contains(r#""/data/appdata""#));
        assert_eq!(search_query(&s, &q("night"))["size"], LIMIT);
    }

    #[test]
    fn scan_age() {
        let note = |path: &str, key: &str, t: &str| json!({"_source": {"path": path, key: t}});
        let day = epoch("2026-12-26T00:00:00").unwrap();
        let reply = json!({"hits": {"hits": [
            note("/data/media/music", "start_at", "2026-12-20T01:00:00"), note("/data/media/music", "end_at", "2026-12-20T02:00:00"),
            note("/data/media/music", "end_at", "2026-11-20T02:00:00"),
            note("/data", "end_at", "2026-12-24T00:00:00"), note("/data", "start_at", "2026-12-25T23:00:00"),
            note("/data/other", "end_at", "2026-12-25T00:00:00"), note("/data/media/x", "start_at", "2026-12-01T00:00:00"),
        ]}});
        assert_eq!(scans_from(&reply, "/data/media", day), [
            Scan { path: "/data".into(), finished: Some(day - 2 * 86400), running: true },
            Scan { path: "/data/media/music".into(), finished: epoch("2026-12-20T02:00:00"), running: false },
        ]);
    }

    #[test]
    fn every_word_must_match_name_or_folder() {
        let v = search_query(&at("/data"), &q("lee  butler"));
        let must = v["query"]["bool"]["must"].as_array().unwrap();
        assert_eq!(must.len(), 2);
        assert_eq!(must[0]["bool"]["should"][0]["wildcard"]["name"]["value"], "*lee*");
        assert_eq!(must[0]["bool"]["should"][1]["wildcard"]["parent_path"]["value"], "*lee*");
        // Accents are looked for in both forms
        assert_eq!(search_query(&at("/data"), &q("caf\u{e9}"))["query"]["bool"]["must"][0]["bool"]["should"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn filters() {
        let v = search_query(&at("/data"), &Query { text: "mix .FLAC".into(), kind: "audio".into(), min_size: 100, sort: "size".into(), ..Default::default() });
        let f = v["query"]["bool"]["filter"].to_string();
        assert!(f.contains("aiff") && f.contains(r#"["flac"]"#) && f.contains(r#""gte":100"#), "{f}");
        assert_eq!(v["sort"][1]["size"]["order"], "desc");
    }

    #[test]
    fn refine_rows_become_filters() {
        let rule = |field: &str, how: &str, value: &str| Rule { field: field.into(), how: how.into(), value: value.into() };
        let ask = |rules: Vec<Rule>| search_query(&at("/data"), &Query { rules, ..q("") })["query"]["bool"].to_string();
        let b = ask(vec![rule("name", "begins", "Night*"), rule("ext", "isnt", "mp3 .wav"), rule("size", "gt", "5000"), rule("opened", "within", "60"), rule("tags", "is", "Red"), rule("name", "contains", "")]);
        assert!(b.contains(r#""value":"Night\\**""#), "{b}");
        assert!(b.contains(r#""must_not":[{"bool":{"filter":[{"term":{"type":"file"}},{"terms":{"extension":["mp3","wav"]}}]}}]"#), "{b}");
        assert!(b.contains(r#"{"range":{"size":{"gte":5000}}}"#) && b.contains(r#""atime":{"format":"epoch_second","gte":"#), "{b}");
        assert!(!b.contains("Red"));
        let b = ask(vec![rule("any", "words", "late bus"), rule("kind", "is", "folder")]);
        assert!(b.contains(r#"{"regexp":{"parent_path":{"case_insensitive":true,"value":"(.*[^a-zA-Z0-9])?late([^a-zA-Z0-9].*)?"}}}"#), "{b}");
        assert!(b.contains(r#"{"term":{"type":"directory"}}"#));
        let top = search_query(&at("/data"), &Query { top: 100, order: "opened".into(), limit: 2000, ..q("night") });
        assert_eq!(top["size"], 100);
        assert_eq!(top["sort"][0]["atime"]["order"], "desc");
    }

    #[test]
    fn browsing_lists_one_folder() {
        let mut s = at("/data");
        s.mount = "/Volumes/Media".into();
        s.ignore = vec!["appdata".into()];
        let ask = search_query(&s, &Query { within: "/Volumes/Media/music/sets".into(), list: true, sort: "name".into(), up: true, ..q("") });
        let b = ask["query"]["bool"].to_string();
        assert!(b.contains(r#"{"term":{"parent_path":"/data/music/sets"}}"#), "{b}");
        assert!(!b.contains("prefix") && ask.get("post_filter").is_none());
        let top = search_query(&s, &Query { within: "/Volumes/Media".into(), list: true, ..q("") });
        assert!(top["query"]["bool"].to_string().contains(r#"{"term":{"parent_path":"/data"}}"#));
    }

    #[test]
    fn times() {
        assert_eq!(iso(epoch("2026-12-26T09:10:07").unwrap()), "2026-12-26T09:10:07Z");
        assert_eq!(iso(epoch("2024-02-29T23:59:59").unwrap()), "2024-02-29T23:59:59Z");
        assert_eq!(epoch("1970-01-01T00:00:00"), Some(0));
        assert_eq!(epoch("2026-12-26T11:38:00"), Some(1798285080));
        assert_eq!(epoch("2024-02-29"), Some(1709164800));
        assert_eq!(epoch("rubbish"), None);
    }

    #[test]
    fn paths_map_onto_the_mount() {
        let s = Settings { export: "/mnt/user/media".into(), ..Default::default() }.filled();
        assert_eq!(map_path(&s, "/data/media/music/- Labels", "a.mp3"), ("music/- Labels".into(), "/Volumes/media/music/- Labels/a.mp3".into()));
        assert_eq!(map_path(&s, "/data", "media"), ("".into(), "/Volumes/media".into()));
        assert_eq!(map_path(&s, "/data/media2", "x").1, "/Volumes/media/data/media2/x");
        // Other shares in the index can't be opened, so they aren't searched
        assert!(search_query(&at("/data/media"), &q("abc")).to_string().contains(r#""prefix":{"parent_path":"/data/media/"}"#));
    }
}
