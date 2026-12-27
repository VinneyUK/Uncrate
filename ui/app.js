"use strict";
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);
const all = (sel) => [...document.querySelectorAll(sel)];
const win = $("win"), q = $("q"), list = $("list");

let large = false, place = "both", kind = "any";
let files = [], rows = [], selected = 0, anchor = 0, chosen = new Set(), route = null, shortcutText = "";
let nas = "NAS", ready = true;
const SMALL_ROWS = 5;
const MAC = navigator.platform.startsWith("Mac");
let within = null; // {path, label, nas} when searching one folder

// What each sort is called each way up, and which way it starts
const SORTS = {
  name: ["A to Z", "Z to A", true], type: ["A to Z", "Z to A", true], size: ["smallest first", "biggest first", false],
  date: ["oldest first", "newest first", false], where: ["NAS first", "this Mac first", true], folder: ["A to Z", "Z to A", true],
  created: ["oldest first", "newest first", false], opened: ["oldest first", "newest first", false], path: ["A to Z", "Z to A", true], tags: ["A to Z", "Z to A", true],
};
let sort = { by: "name", up: true };
try {
  const kept = JSON.parse(localStorage.getItem("sort"));
  if (SORTS[kept?.by]) sort = { by: kept.by, up: !!kept.up };
} catch { /* nothing kept, so A to Z */ }
const view = { compact: false, heads: false };
try { Object.assign(view, JSON.parse(localStorage.getItem("view"))); } catch { /* nothing kept */ }

// ---- drawing helpers ----

const PATHS = {
  folder: "M2.5 5.5v9a1 1 0 0 0 1 1h13a1 1 0 0 0 1-1v-7a1 1 0 0 0-1-1H10l-1.5-2h-5a1 1 0 0 0-1 1Z",
  audio: "M7.5 14.5V5l8-1.5V13M7.5 14.5a2 2 0 1 1-4 0 2 2 0 0 1 4 0ZM15.5 13a2 2 0 1 1-4 0 2 2 0 0 1 4 0Z",
  video: "M3 5h14v10H3ZM8.5 7.8v4.4l3.6-2.2Z",
  image: "M3 4h14v12H3ZM3 13l4-4 4 4 2-2 4 4M13 7.5h.01",
  document: "M5 2.5h6.5L15 6v11.5H5ZM11.5 2.5V6H15M7.5 10h5M7.5 13h5",
  archive: "M2.5 4h15v3.5h-15ZM3.5 7.5v8.5h13V7.5M8 11h4",
  file: "M5 2.5h6.5L15 6v11.5H5ZM11.5 2.5V6H15",
  nas: "M3 3.5h14v5.5H3ZM3 11h14v5.5H3ZM6 6.2h.01M6 13.7h.01M10 6.2h4M10 13.7h4",
  mac: "M4 4.5h12V13H4ZM2 15.5h16",
  play: "M7 4.5v11l8.5-5.5Z",
  pause: "M7 4.5v11M13 4.5v11",
  grow: "M11.5 3.5h5v5M16.5 3.5 11 9M8.5 16.5h-5v-5M3.5 16.5 9 11",
  shrink: "M16.5 8.5h-5v-5M11.5 8.5 17 3M3.5 11.5h5v5M8.5 11.5 3 17",
  x: "M5.5 5.5l9 9M14.5 5.5l-9 9",
  both: "M3 5h8v6H3ZM9 9h8v6H9Z",
  star: "M10 2.8l2.2 4.6 5 .7-3.6 3.5.9 5-4.5-2.4-4.5 2.4.9-5L2.8 8.1l5-.7Z",
  gear: "M3 6h7M14 6h3M3 14h3M10 14h7M14 6a2 2 0 1 1-4 0 2 2 0 0 1 4 0ZM10 14a2 2 0 1 1-4 0 2 2 0 0 1 4 0Z",
  up: "M6 12l4-4 4 4",
  index: "M4 5.5c0-1.1 2.7-2 6-2s6 .9 6 2-2.7 2-6 2-6-.9-6-2ZM4 5.5V10c0 1.1 2.7 2 6 2M16 5.5V9M4 10v4.5c0 1.1 2.7 2 6 2M13 14.5h4.5M15.5 12.5l2 2-2 2",
  play: "M7 4.5v11l9-5.5Z",
  plug: "M7 2.5v4M13 2.5v4M5 6.5h10v3a5 5 0 0 1-10 0ZM10 14.5v3",
  app: "M3.5 4.5h13v11h-13ZM3.5 8h13",
  key: "M12.5 7.5a3 3 0 1 1-2.8 4H7v2H5v2H2.5v-2.5l5.3-5.3a3 3 0 0 1 4.7-.2Z",
  tick: "M4.5 10.5 8 14l7.5-8",
  alert: "M10 3l7.5 13h-15ZM10 8v4M10 14.2v.1",
  left: "M12 5.5 7.5 10l4.5 4.5",
  right: "M8 5.5 12.5 10 8 14.5",
  search: "M13.5 13.5l4 4M14 8.5a5.5 5.5 0 1 1-11 0 5.5 5.5 0 0 1 11 0Z",
  filter: "M4.5 6.5h11M6.5 10h7M8.5 13.5h3",
  plus: "M10 5.5v9M5.5 10h9",
  minus: "M5.5 10h9",
  down: "M6 8l4 4 4-4",
};
const SVG = "http://www.w3.org/2000/svg";
function icon(name) {
  const s = document.createElementNS(SVG, "svg"), p = document.createElementNS(SVG, "path");
  s.setAttribute("viewBox", "0 0 20 20"); s.setAttribute("class", "ic"); s.setAttribute("aria-hidden", "true");
  p.setAttribute("d", PATHS[name]); s.append(p);
  return s;
}
function el(tag, cls, ...kids) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  e.append(...kids.filter((k) => k !== null && k !== undefined));
  return e;
}
function button(text, go) {
  const b = el("button", "", text);
  b.type = "button"; b.onclick = go;
  return b;
}
function bytes(n) {
  if (n === null || n === undefined) return "";
  const units = ["bytes", "KB", "MB", "GB", "TB"];
  let u = 0;
  while (n >= 999.5 && u < 4) { n /= 1000; u++; }
  return `${u && n < 9.95 ? n.toFixed(1) : Math.round(n)} ${units[u]}`;
}
const day = (t) => t == null ? "" : new Date(t * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
let summary = "";
// What the footer says when nothing has just happened
function idle() {
  if (chosen.size < 2) return large ? summary : "";
  const sizes = picked().map((f) => f.size), known = sizes.filter((n) => n !== null);
  return `${chosen.size.toLocaleString()} of ${files.length.toLocaleString()} selected, ${bytes(known.reduce((a, n) => a + n, 0))}${known.length < sizes.length ? " plus folders" : ""}`;
}
function say(text, bad = false) {
  $("say").textContent = text || idle();
  $("say").classList.toggle("bad", bad);
  fit();
}
const oops = (e) => say(String(e), true);

// ---- searching ----

let timer, turn = 0, settled = 0, speed = null;
function changed() { clearTimeout(timer); timer = setTimeout(run, 150); }

// Every search starts at once. Replies to anything but the latest are dropped,
// so a slow search for two letters never holds up the one you typed next.
// more: the small menu has been scrolled to its end, so fetch everything that matched
let hasMore = false, loadingMore = false, limit = 0, quiet = 0;
// "same": the search hasn't changed, only something about the list (a favourite, a column, a heading),
// so fetch it again but stay on the same file at the same place in the list
async function run(more) {
  const same = more === "same" && rows.length > 0;
  more = more === true;
  const mine = ++turn;
  loadingMore = more;
  // A new search has nothing to add to until its own results are in
  if (!more && !same) { hasMore = false; leave(); }
  // Each time the end is reached, ask for twice as many. A refresh asks for as many as are there now.
  limit = more ? (limit ? limit * 2 : large ? 1000 : 500) : same ? limit : 0;
  if (more || same) quiet = mine;
  // Favourites are kept on this Mac, so there's nothing to ask the NAS
  if (favOnly) {
    settled = mine;
    $("busy").hidden = true;
    hasMore = false;
    show({ files: favourites(), nas: {}, mac: {}, hidden: 0, favs: true }, null, same ? "same" : false);
    return;
  }
  setTimeout(() => { if (mine === turn && settled < mine) $("busy").hidden = false; }, 250);
  const query = large
    ? { text: q.value, place, sort: sort.by, up: sort.up, kind, min_size: +$("min").value, within: within?.path || "", show: place === "both" && !within ? $("show").value : "all", loose: $("loose").checked, limit, turn: mine, list: !!within && !q.value.trim(),
      rules: refine.rules.map(wire), ins: refine.ins || [], tags: refine.tags, top: refine.top, least: refine.least, order: refine.order, extras: cols.shown.includes("opened") || cols.shown.includes("tags") }
    : { text: q.value, place, kind, sort: "best", up: true, few: !limit, limit, turn: mine };
  let r = null, error = null;
  try { r = await invoke("search", { query }); } catch (e) { error = String(e); }
  if (mine !== turn) return;
  const first = settled < mine && !showing;
  settled = mine;
  $("busy").hidden = true;
  if (r && (r.nas.searched || r.mac.searched)) speed = { text: query.text, nas: r.nas.searched ? r.nas.ms : null, mac: r.mac.searched ? r.mac.ms : null };
  loadingMore = false;
  hasMore = !!r && (r.nas.more || r.mac.more);
  show(r, error, more ? "more" : same ? "same" : !first);
  if (!more && !same) noteSoon();
  scanAge(false);
}
// Whichever place answers first is shown while the other is still looking
let showing = false;
listen("partial", (e) => {
  const [t, r] = e.payload;
  // Not while more is being added to a list you're part-way down
  if (t !== turn || settled >= t || t === quiet) return;
  show(r, null, false);
  showing = true;
});

// keep: the list is being filled in, so stay on the same file
function show(r, error, keep) {
  const was = keep ? { paths: new Set(picked().map((f) => f.path)), at: files[selected]?.path, top: list.scrollTop, held: hold() } : null;
  showing = false;
  if (keep === "more" && r && !error && rows.length) return extend(r);
  files = r ? r.files : [];
  selected = 0;
  // Spotlight leaves out folders macOS hasn't let Uncrate into, without saying so
  const shut = r?.mac.searched && blockedFolders.length ? `macOS isn't letting Uncrate see ${blockedFolders.join(", ").replace(/, ([^,]*)$/, " or $1")}, so files there are missing.` : "";
  const trouble = [error, r?.nas.error, r?.mac.error, shut].filter(Boolean).join(" ");
  $("warn").textContent = trouble; $("warn").hidden = !trouble;
  if (shut) $("warn").append(" ", button("Open Privacy settings", () => invoke("privacy")), " ", button("Check again", async () => { await checkBlocked(); run("same"); }));
  // Nothing to search until Diskover has scanned the NAS, so offer to start it
  if (/no Diskover index yet/.test(trouble) && !scanning) $("warn").append(" ", button("Open the Index page", openIndex));
  draw(r);
  if (!was) return;
  const still = new Set(), at = files.findIndex((f) => f.path === was.at);
  rows.forEach((_, i) => { if (was.paths.has(files[i].path)) still.add(i); });
  const found = at >= 0 && still.size > 0;
  if (found) { chosen = still; selected = anchor = at; mark(); }
  // A refreshed list stays where it was, even if the file that was selected has gone from it
  if (!found && keep !== "same") return;
  // The file at the top of the view stays there, wherever it now is in the list
  if (keep !== "same" || !release(was.held)) { list.scrollTop = was.top; paint(); }
  if (found && keep === true) reveal(at);
}

// More have arrived for a list that's part-way scrolled. The rows already there stay exactly
// where they are and the new ones go on the end, so nothing moves under the pointer.
function extend(r) {
  const have = new Set(files.map((f) => f.path)), extra = r.files.filter((f) => !have.has(f.path)), from = files.length;
  let last = from ? section(files[from - 1]).toLowerCase() : null;
  files = files.concat(extra);
  const added = extra.map((f, k) => row(f, from + k));
  rows.push(...added);
  addItems(added.flatMap((e, k) => {
    const name = section(extra[k]);
    if (!large || !view.heads || name.toLowerCase() === last) return [e];
    last = name.toLowerCase();
    const head = el("div", "sec", el("b", "", name), el("span"));
    head.setAttribute("role", "presentation");
    return [head, e];
  }));
  tally(r); brackets(); say("");
}

// The footer's count, and what the small menu's last line offers
function tally(r) {
  const hidden = r?.hidden ? `${r.hidden.toLocaleString()} hidden in ignored folders` : "";
  // The small menu fetches only a few, so it counts what matched instead
  const matched = large ? files.length : [r?.nas, r?.mac].reduce((n, p) => n + (p?.searched ? p.total : 0), 0);
  const count = files.length.toLocaleString(), plus = !large && (r?.nas.plus || r?.mac.plus) ? "+" : "";
  // While there's more to come, say how many there are in all. The rest load as you scroll.
  const total = [r?.nas, r?.mac].reduce((n, p) => n + (p?.searched ? p.total : 0), 0), some = (r?.nas.more || r?.mac.more) && total > files.length;
  // A folder that's open holds items: files and folders
  const [one, many] = large && within && !q.value.trim() ? ["item", "items"] : ["file", "files"];
  const said = some ? `Showing ${count} of ${total.toLocaleString()}${r.nas.plus || r.mac.plus ? "+" : ""} ${many}. Scroll for more.` : `${count} ${files.length === 1 ? one : many}`;
  summary = !files.length ? "" : some ? `${said}${hidden ? ` Also ${hidden}.` : ""}` : [said, hidden].filter(Boolean).join(", ");
  if (r?.favs) summary = files.length ? `${count} ${files.length === 1 ? "favourite" : "favourites"}` : "";
  else if (large && files.length && refine.top) summary += `, the ${refine.least ? "least" : "most"} recently ${refine.order}`;
  // Diskover keeps no tags, file contents or creation dates
  if (r?.skipped) summary = `${summary}${summary ? ". " : ""}${nas} was left out: it keeps no tags, file contents or creation dates.`;
  // The small menu's last line: how many were found in all
  const found = Math.max(matched, files.length);
  // Folders and files apart. Favourites are all here to count. A search says how many of each it matched.
  const dirs = r?.favs ? files.filter((f) => f.is_dir).length : [r?.nas, r?.mac].reduce((n, p) => n + (p?.searched ? p.folders || 0 : 0), 0);
  const n = (count, one, many, more = "") => `${count.toLocaleString()}${more} ${count === 1 ? one : many}`;
  $("more").textContent = !found ? "" : `${n(dirs, "folder", "folders")}  |  ${n(Math.max(0, found - dirs), "file", "files", plus)}`;
}

// ---- identical files ----

// What a full read of some copies found, kept until one of them changes size or date
let proven = {};
try { proven = JSON.parse(localStorage.getItem("proven")) || {}; } catch { /* nothing kept */ }
const proofKey = (group) => group.map((f) => `${f.path}|${f.size}|${f.modified}`).sort().join("\n");
const checking = new Set();
const tip = el("div", "tip");
tip.hidden = true; tip.setAttribute("role", "tooltip");
win.append(tip);
// A dot on the icon of every file that has a namesake in the list. Hollow: same size, not read yet.
// Green: read in full and identical. Amber: not the same file. Hover to see which, click a hollow one to check.
function brackets() {
  tip.hidden = true;
  for (const e of rows) {
    if (!e.dataset.m) continue;
    delete e.dataset.m;
    e.querySelector(".md")?.remove();
  }
  if (!large) return;
  const groups = new Map();
  files.forEach((f, i) => {
    if (f.is_dir) return;
    const name = f.name.normalize("NFC").toLowerCase();
    if (!groups.has(name)) groups.set(name, []);
    groups.get(name).push(i);
  });
  const where = (f) => (f.on_nas ? nas : "this Mac");
  for (const at of groups.values()) {
    if (at.length < 2) continue;
    const group = at.map((i) => files[i]), key = proofKey(group);
    const sized = group.every((f) => f.size !== null && f.size === group[0].size);
    const state = !sized ? "differs" : key in proven ? (proven[key] ? "exact" : "differs") : checking.has(key) ? "checking" : "same";
    for (const i of at) {
      const f = files[i], rest = group.filter((x) => x !== f);
      const others = rest.length === 1 ? `the copy on ${where(rest[0])}` : `${rest.length} other copies`;
      const text = !sized ? `Not the same as ${others}: sizes differ.`
        : state === "exact" ? `Identical to ${others}.`
        : state === "differs" ? `Not the same as ${others}: contents differ.`
        : state === "checking" ? "Checking…"
        : `Same name and size as ${others}. Click to check.`;
      const dot = el("span", "md", el("i"));
      // An empty title stops the row's own tooltip showing over the dot
      dot.title = ""; dot.setAttribute("aria-label", text);
      dot.onmouseenter = () => {
        const box = dot.getBoundingClientRect(), frame = win.getBoundingClientRect();
        tip.textContent = text; tip.dataset.m = state; tip.hidden = false;
        const below = box.bottom + 6 + tip.offsetHeight < frame.bottom - 4;
        tip.style.left = `${box.left - frame.left - 4}px`;
        tip.style.top = `${(below ? box.bottom + 6 : box.top - 6 - tip.offsetHeight) - frame.top}px`;
      };
      dot.onmouseleave = () => { tip.hidden = true; };
      dot.onmousedown = (ev) => ev.stopPropagation();
      dot.ondblclick = (ev) => ev.stopPropagation();
      dot.onclick = (ev) => { ev.stopPropagation(); if (state === "same") prove(group, key); };
      if (state === "same") dot.setAttribute("role", "button");
      rows[i].dataset.m = state;
      rows[i].append(dot);
    }
  }
}
async function prove(group, key) {
  checking.add(key); brackets();
  try {
    proven[key] = await invoke("compare", { paths: group.map((f) => f.path) });
    // Only the latest few thousand are worth keeping
    const keys = Object.keys(proven);
    for (const old of keys.slice(0, Math.max(0, keys.length - 3000))) delete proven[old];
    keep("proven", proven);
  } catch (e) { oops(e); }
  checking.delete(key); brackets();
}

// ---- only the rows in view are in the page ----

// A list of thousands is slow to scroll if every row is in the page. So every row is made once and kept
// in `rows`, and only the ones near the part in view are put in the list, between two gaps that stand in for the rest.
let items = [], tops = [0], rowAt = [], headAt = [], span = [-1, -1], pitch = { mode: "" };
const isHead = (e) => e.classList.contains("sec");
// How far down each row and heading starts
function lay(from) {
  tops.length = from + 1;
  for (let i = from; i < items.length; i++) {
    tops[i + 1] = tops[i] + (isHead(items[i]) ? pitch.head : pitch.row);
    headAt[i] = isHead(items[i]) ? i : i ? headAt[i - 1] : -1;
  }
}
function setItems(all) {
  const mode = `${large} ${view.compact}`;
  // A guess at the heights until some are on screen to measure
  if (pitch.mode !== mode) pitch = { mode, row: large ? 30 : 54, head: 32, sure: false };
  items = []; rowAt = []; headAt = []; span = [-1, -1];
  addItems(all);
  if (pitch.sure || !items.length) return;
  const box = (i) => items[i].getBoundingClientRect();
  const pair = (head) => items.findIndex((e, i) => isHead(e) === head && items[i + 1] && !isHead(items[i + 1]) && e.isConnected && items[i + 1].isConnected);
  const [r, h] = [pair(false), pair(true)];
  if (r < 0) return;
  const row = box(r + 1).top - box(r).top, head = h < 0 ? pitch.head : box(h + 1).top - box(h).top;
  if (row < 8) return;
  const same = row === pitch.row && head === pitch.head;
  pitch = { mode, row, head, sure: true };
  if (!same) { lay(0); paint(true); }
}
function addItems(more) {
  const from = items.length;
  for (const e of more) {
    if (!isHead(e)) rowAt.push(items.length);
    items.push(e);
  }
  lay(from); paint(true);
}
// The last row or heading that starts at or above y
function itemAt(y) {
  let lo = 0, hi = items.length - 1;
  while (lo < hi) { const m = (lo + hi + 1) >> 1; if (tops[m] <= y) lo = m; else hi = m - 1; }
  return lo;
}
function paint(force) {
  const n = items.length;
  if (!n) return;
  const y = list.scrollTop, h = list.clientHeight || 700;
  // A screenful to spare each way, moved on eight rows at a time
  const a = Math.max(0, Math.floor(itemAt(y - 500) / 8) * 8), b = Math.min(n, Math.ceil((itemAt(y + h + 500) + 1) / 8) * 8);
  if (!force && a === span[0] && b === span[1]) return;
  span = [a, b];
  const gap = (px) => { const d = el("div", "vs"); d.style.height = `${Math.max(0, px)}px`; return d; };
  // The heading of the section in view stays, so it can stick to the top
  const pin = a && headAt[a - 1] >= 0 ? items[headAt[a - 1]] : null;
  list.replaceChildren(...(pin ? [pin] : []), gap(tops[a] - (pin ? pitch.head : 0)), ...items.slice(a, b), gap(tops[n] - tops[b]));
}
// Scroll just far enough to see a row
function reveal(i) {
  const k = rowAt[i];
  if (k === undefined) return;
  const lead = headAt[k] >= 0 ? pitch.head : 0, room = list.clientHeight;
  if (tops[k] - lead < list.scrollTop) list.scrollTop = tops[k] - lead;
  else if (room && tops[k + 1] > list.scrollTop + room) list.scrollTop = tops[k + 1] - room;
  paint();
}
addEventListener("resize", () => paint());
// Which file is at the top of the view, and how far down it starts
function hold() {
  if (!items.length) return null;
  let k = itemAt(list.scrollTop);
  while (k < items.length && isHead(items[k])) k++;
  const i = rowAt.indexOf(k);
  return i < 0 ? null : { path: files[i].path, off: tops[k] - list.scrollTop };
}
// Put that file back where it was. False if it's no longer in the list.
function release(held) {
  const i = held ? files.findIndex((f) => f.path === held.path) : -1;
  if (i < 0) return false;
  list.scrollTop = Math.max(0, tops[rowAt[i]] - held.off);
  paint();
  return true;
}
// Draw the same files again, after a change to how they're shown. Nothing is fetched and nothing moves.
function redraw() {
  if (!rows.length) return;
  const held = hold(), keep = [new Set(chosen), selected, anchor];
  rows = files.map(row);
  setItems(headed(files));
  [chosen, selected, anchor] = keep;
  mark(); brackets();
  release(held);
}

function draw(r) {
  $("report").hidden = true; list.hidden = false;
  const shown = files;
  const hidden = r?.hidden ? `${r.hidden.toLocaleString()} hidden in ignored folders` : "";
  const none = el("p", "none", r?.favs
    ? (favs.length ? "No favourites match that." : "No favourites yet. Right-click a file and choose Add to Favourites, or press ⌘D.")
    : large && within && !q.value.trim() ? (refined() || kind !== "any" ? "Nothing in this folder passes the filters." : "This folder is empty.")
    : !within && !(large && refined()) && (q.value.match(/[\p{L}\p{N}]/gu) || []).length < 2
    ? `Type part of a file or folder name.${shortcutText ? ` ${shortcutText} opens this from anywhere.` : ""}`
    : hidden ? `Nothing else matches, but there are ${hidden}.` : "Nothing matches. Try fewer letters or clear a filter.");
  list.dataset.by = sort.by;
  rows = shown.map(row);
  list.scrollTop = 0;
  setItems(rows.length ? headed(shown) : []);
  if (!rows.length) list.replaceChildren(none);
  tally(r); brackets();
  select(0);
  say("");
}

// Rows with a heading each time the section changes
function headed(shown) {
  if (!large || !view.heads) return rows;
  const out = [];
  let last = null, tally = null, n = 0;
  shown.forEach((f, i) => {
    const name = section(f);
    if (name.toLowerCase() !== last) {
      last = name.toLowerCase(); n = 0; tally = el("span");
      const head = el("div", "sec", el("b", "", name), tally);
      head.setAttribute("role", "presentation");
      out.push(head);
    }
    tally.textContent = (++n).toLocaleString();
    out.push(rows[i]);
  });
  return out;
}
function section(f) {
  if (f.is_dir) return "Folders";
  if (sort.by === "type") return f.ext || "No extension";
  if (sort.by === "where") return f.on_nas ? nas : "This Mac";
  if (sort.by === "folder") return (f.folder || "Top folder").split("/")[0].normalize("NFC");
  if (sort.by === "date") return f.modified === null ? "No date" : String(new Date(f.modified * 1000).getFullYear());
  if (sort.by === "created" || sort.by === "opened") return f[sort.by] == null ? "No date" : String(new Date(f[sort.by] * 1000).getFullYear());
  if (sort.by === "tags") return f.tags?.[0] || "No tags";
  if (sort.by === "path") return f.on_nas ? nas : "This Mac";
  if (sort.by === "size") return f.size === null ? "No size" : f.size >= 1e9 ? "Over 1 GB" : f.size >= 1e8 ? "100 MB to 1 GB" : f.size >= 1e7 ? "10 to 100 MB" : "Under 10 MB";
  const c = [...f.name.normalize("NFD")][0].toUpperCase();
  return /\p{L}/u.test(c) ? c : /\d/.test(c) ? "0 to 9" : "Symbols";
}

// Long text loses its middle, never its end, so ".flac" and the last folder stay in view
function mid(cls, text, tail, marks = []) {
  let at = Math.max(0, text.length - tail);
  const over = marks.find(([a, b]) => a < at && b > at);
  if (over) at = over[0];
  if (/[\uDC00-\uDFFF]/.test(text[at] || "")) at--;
  const part = (from, to) => {
    const out = el("span");
    let i = from;
    for (const [a, b] of marks) if (a >= from && b <= to) { out.append(text.slice(i, a), el("b", "", text.slice(a, b))); i = b; }
    out.append(text.slice(i, to));
    return out;
  };
  return el("span", `mid ${cls}`, part(0, at), part(at, text.length));
}

// Where the typed words are in a name
function marked(name) {
  const words = [...q.value.replace(/[\u201c\u201d]/g, '"').matchAll(/(-(?=[^\s-]))?(?:"([^"]*)"?|(\S+))/g)]
    .filter((m) => !m[1] && (m[2] || (m[3] && !/^\.[a-z0-9]{1,5}$/i.test(m[3])))).map((m) => m[2] || m[3])
    .map((w) => w.normalize("NFC").replace(/[.+^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*").replace(/\?/g, "."));
  if (!words.length) return [];
  return [...name.matchAll(new RegExp(words.join("|"), "gi"))].filter((m) => m[0]).map((m) => [m.index, m.index + m[0].length]);
}

function row(f, i) {
  const name = f.name.normalize("NFC"), parts = (f.folder || "Top folder").normalize("NFC").split("/");
  const last = ` › ${parts[parts.length - 1]}`, two = ` › ${parts.slice(-2).join(" › ")}`;
  const e = large ? el("button", "row", placed(f), icon(f.kind), el("span", "nm", mid("name", name, 10, marked(name))), ...cols.shown.map((id) => cell(f, id, parts))) : el("button", "row", icon(f.kind),
    el("span", "two", mid("name", name, 10, marked(name)),
      el("span", "under", el("span", `at ${f.on_nas ? "nas" : "mac"}`, icon(f.on_nas ? "nas" : "mac"), el("span", "", f.on_nas ? nas : "This Mac")), mid("dir", parts.join(" › "), Math.min((two.length <= 24 ? two : last).length, 30)))),
    el("span", "n ty", f.ext), el("span", "n", el("span", "b-size", bytes(f.size) || "–"), el("span", "b-date", day(f.modified))));
  e.type = "button"; e.tabIndex = -1; e.draggable = true; e.title = f.path;
  e.classList.toggle("faved", isFav(f));
  e.classList.add(`k-${f.kind}`);
  e.classList.toggle("alt", i % 2 === 1);
  e.setAttribute("role", "option");
  const adds = (ev) => MAC ? ev.metaKey : ev.ctrlKey;
  // Clicking one of several keeps them all until you let go, so they can be dragged
  e.onmousedown = (ev) => {
    if (ev.button) return;
    if (adds(ev)) select(i, "add"); else if (ev.shiftKey) select(i, "run"); else if (!chosen.has(i)) select(i);
  };
  e.onclick = (ev) => { if (!adds(ev) && !ev.shiftKey && chosen.size > 1) select(i); list.focus({ preventScroll: true }); };
  // A folder opens here. A file is shown in Finder.
  e.ondblclick = (ev) => { if (!adds(ev) && !ev.shiftKey) act(f.is_dir ? "within" : "finder"); };
  e.oncontextmenu = () => { if (!chosen.has(i)) select(i); menu(); };
  e.ondragstart = (ev) => { ev.preventDefault(); invoke("drag_out", { paths: paths() }).catch(oops); };
  return e;
}

// how: nothing for just this one, "add" to add or remove it, "run" for everything up to it
function select(i, how) {
  const n = rows.length;
  selected = Math.max(0, Math.min(n - 1, i));
  if (how === "add") {
    if (chosen.has(selected) && chosen.size > 1) { chosen.delete(selected); selected = Math.max(...chosen); } else chosen.add(selected);
    anchor = selected;
  } else if (how === "run") {
    anchor = Math.min(anchor, n - 1);
    chosen = new Set();
    for (let k = Math.min(anchor, selected); k <= Math.max(anchor, selected); k++) chosen.add(k);
  } else {
    chosen = new Set(n ? [selected] : []); anchor = selected;
  }
  mark();
  if (n) { if (selected) reveal(selected); else { list.scrollTop = 0; paint(); } }
}
function selectAll() {
  chosen = new Set(rows.keys());
  mark();
}
function mark() {
  rows.forEach((e, k) => { e.classList.toggle("sel", chosen.has(k)); e.setAttribute("aria-selected", chosen.has(k)); });
  say("");
  if (looking) { if (rows.length) lookSoon(); else closeLook(); }
}
const picked = () => [...chosen].sort((a, b) => a - b).map((k) => files[k]).filter(Boolean);
const paths = () => picked().map((f) => f.path);

// ---- doing things with files ----

function menu() {
  const all = picked();
  if (all.length) invoke("file_menu", { paths: paths(), isDir: all[0].is_dir, same: all[0].same.length > 0, fav: all.every(isFav) }).catch(oops);
}
async function act(what) {
  const all = picked(), f = files[selected];
  if (!all.length) return;
  const label = all.length === 1 ? all[0].name : `${all.length} files`;
  const go = async (doing, done, command, args) => {
    say(doing);
    try { await invoke(command, { paths: paths(), ...args }); say(done); } catch (e) { oops(e); }
  };
  if (what === "open") await go("Opening…", "", "reveal", { open: true });
  else if (what.startsWith("with:")) await go("Opening…", "", "reveal", { open: true, with: what.slice(5) });
  else if (what === "finder") await go("Showing in Finder…", "", "reveal", { open: false });
  else if (what === "copy") await go("Copying…", `Copied ${label}, ready to paste in Finder`, "copy_files");
  else if (what === "name") await go("", all.length === 1 ? "Name copied" : "Names copied", "copy_text", { what });
  else if (what === "path") await go("", all.length === 1 ? "Mac path copied" : "Mac paths copied", "copy_text", { what });
  else if (what === "unraid") await go("", all.length === 1 ? "Unraid path copied" : "Unraid paths copied", "copy_text", { what });
  else if (what === "look") openLook();
  else if (what === "fav") toggleFav(all);
  else if (what === "compare") await compare(f);
  else if (what === "within") {
    const path = f.is_dir ? f.path : f.path.slice(0, f.path.lastIndexOf("/"));
    const parts = [f.folder, f.is_dir && f.name].filter(Boolean).join("/").split("/");
    visit({ within: { path, nas: f.on_nas, label: `In ${parts.slice(-2).join(" › ") || (f.on_nas ? nas : "This Mac")}` }, text: "" });
  } else if (what === "copies") {
    // Any type, so "Track.flac" finds "Track.mp3" too
    const stem = f.is_dir ? f.name : f.name.replace(/(.)\.[^.\s]{1,5}$/, "$1");
    q.value = `"${stem.replace(/["\u201c\u201d]/g, "?")}"`;
    within = null; place = "both"; kind = "any"; favOnly = false; clearFilters();
    showLarge();
  }
}
function showLarge() {
  filters();
  if (large) { run(); q.focus(); } else setLarge(true);
}
listen("menu", (e) => act(e.payload));

// Same name and size doesn't prove two files are identical, so read them
async function compare(f) {
  const n = f.same.length + 1;
  say(`Reading all ${n} copies in full…`);
  try {
    const same = await invoke("compare", { paths: [f.path, ...f.same] });
    say(same ? `Identical. All ${n} copies have the same contents.` : `Not identical. The ${n} copies are the same size, but their contents differ.`, !same);
  } catch (e) { oops(e); }
}

// ---- Quick Look ----

let looking = false, lookTimer, lookTurn = 0, player = null, playing = false;
const clock = (t) => { t = Math.floor(t || 0); const m = Math.floor(t / 60), h = Math.floor(m / 60); return `${h ? `${h}:${String(m % 60).padStart(2, "0")}` : m}:${String(t % 60).padStart(2, "0")}`; };

function openLook() {
  if (!rows.length) return;
  looking = true; playing = false;
  list.focus({ preventScroll: true });
  drawLook();
}
function closeLook() {
  looking = false; playing = false;
  clearTimeout(lookTimer); lookTurn++;
  stopPlayer();
  $("look").hidden = true; $("look").replaceChildren();
}
function stopPlayer() {
  if (!player) return;
  const p = player;
  player = null; // first, so stopping it isn't taken for an error
  p.pause(); p.removeAttribute("src"); p.load();
}
// Moving through files quickly shouldn't load every one
function lookSoon() { stopPlayer(); clearTimeout(lookTimer); lookTimer = setTimeout(drawLook, 120); }

async function drawLook(still = false) {
  const f = files[selected], turn = ++lookTurn;
  if (!f) return;
  stopPlayer();
  const x = button("", closeLook);
  x.append(icon("x"));
  x.className = "x"; x.setAttribute("aria-label", "Close Quick Look");
  const body = el("div", "lb", el("p", "wait", "Loading…"));
  $("look").replaceChildren(
    el("div", "lh", x, mid("", f.name.normalize("NFC"), 10), button("Open", () => act("open"))), body,
    el("div", "lf", el("span", `at ${f.on_nas ? "nas" : "mac"}`, icon(f.on_nas ? "nas" : "mac"), el("span", "", f.on_nas ? nas : "This Mac")),
      el("span", "", bytes(f.size)), el("span", "", day(f.modified)), el("span", "hint", "↑ ↓ for the next file")));
  $("look").hidden = false;
  const note = (text) => { body.className = "lb"; body.replaceChildren(icon(f.kind), el("p", "", text)); };
  let got;
  try { got = await invoke("preview", { path: f.path, still }); } catch (e) { if (turn === lookTurn) note(String(e)); return; }
  if (turn !== lookTurn) return;
  body.className = `lb ${got.kind}`;
  if (got.kind === "audio") sound(body, got.url, () => note("macOS can't play this here. Open it in another app instead."));
  else if (got.kind === "video") {
    const v = el("video");
    v.controls = true; v.src = got.url; v.onerror = () => { if (player === v) drawLook(true); };
    v.onplay = () => { playing = true; }; v.onpause = () => { if (player === v) playing = false; };
    player = v; body.replaceChildren(v);
    if (playing) v.play().catch(() => {});
  } else if (got.kind === "image") {
    const i = el("img");
    i.alt = `Preview of ${f.name}`; i.src = got.url; i.onerror = () => { if (turn === lookTurn) note("There's no preview for this file."); };
    body.replaceChildren(i);
  } else if (got.kind === "folder") {
    const more = got.count - got.items.length;
    body.replaceChildren(el("b", "", got.count ? `${got.count.toLocaleString()} ${got.count === 1 ? "item" : "items"}` : "This folder is empty"),
      ...got.items.map(([name, dir]) => el("div", "kid", icon(dir ? "folder" : "file"), mid("", name.normalize("NFC"), 8))), ...(more > 0 ? [el("span", "hint", `and ${more.toLocaleString()} more`)] : []));
  } else note("There's no preview for this file.");
}
function sound(body, url, failed) {
  const a = new Audio(), at = el("span", "", "0:00"), end = el("span", "", "–"), bar = el("input"), b = button("", () => (a.paused ? a.play().catch(() => {}) : a.pause()));
  bar.type = "range"; bar.min = 0; bar.max = 1000; bar.value = 0; bar.setAttribute("aria-label", "Position"); bar.disabled = true;
  const face = () => { b.replaceChildren(icon(a.paused ? "play" : "pause")); b.setAttribute("aria-label", a.paused ? "Play" : "Pause"); };
  const known = () => Number.isFinite(a.duration) && a.duration > 0;
  a.onloadedmetadata = a.ondurationchange = () => { if (known()) { end.textContent = clock(a.duration); bar.disabled = false; } };
  a.ontimeupdate = () => { at.textContent = clock(a.currentTime); if (known()) bar.value = (a.currentTime / a.duration) * 1000; };
  a.onplay = () => { playing = true; face(); };
  a.onpause = () => { if (player === a) playing = false; face(); };
  a.onerror = () => { if (player === a) { stopPlayer(); failed(); } };
  bar.oninput = () => { if (known()) a.currentTime = (bar.value / 1000) * a.duration; };
  bar.onchange = () => list.focus({ preventScroll: true });
  a.preload = "metadata"; a.src = url; player = a;
  face();
  body.replaceChildren(b, el("div", "seek", at, bar, end));
  if (playing) a.play().catch(() => {});
}
listen("hidden", () => { if (looking) closeLook(); });

// ---- small and large ----

let lastFit = "";
function fit() {
  requestAnimationFrame(() => {
    const want = large ? "large" : `small ${win.offsetHeight}`;
    if (want === lastFit) return;
    lastFit = want;
    invoke("resize", { large, height: win.offsetHeight });
  });
}
function setLarge(v) {
  large = v;
  closeLook();
  win.classList.toggle("large", v); win.classList.toggle("small", !v);
  $("grow").replaceChildren(icon(v ? "shrink" : "grow"));
  $("grow").title = v ? "Small menu (⌘E)" : "Larger view (⌘E)";
  $("grow").setAttribute("aria-label", v ? "Back to the small menu" : "Open the larger view");
  if (!v) closePages();
  // The small menu only searches, so going back to it leaves the folder for the search that led there
  if (!v && within) { q.value = cameFrom()?.text || ""; within = null; crossed(); }
  // The path bar and the search box's prompt depend on which view this is
  filters();
  tools(false); say(""); fit(); run(); scanAge(true); q.focus();
}
$("grow").onclick = () => setLarge(!large);

const FILTERS = ["show", "min"];
function filters() {
  const at = within ? (within.nas ? "nas" : "mac") : place;
  for (const b of all("[data-place]")) b.setAttribute("aria-pressed", b.dataset.place === at);
  $("within").hidden = !within || large;
  drawTrail(); drawNav();
  if (within) $("within").replaceChildren(tag(within.label, "Search everywhere again", () => { within = null; refilter(); q.focus(); }));
  for (const b of all("[data-kind]")) b.setAttribute("aria-pressed", b.dataset.kind === kind);
  $("favs").setAttribute("aria-pressed", favOnly);
  // Column headings, as in Finder: the sorted one carries an arrow
  for (const b of all("[data-sort]")) {
    const on = b.dataset.sort === sort.by;
    b.dataset.label ||= b.textContent;
    b.setAttribute("aria-pressed", on);
    if (b.dataset.col === "place") {
      // The narrow strip of place icons has no room for a name
      b.replaceChildren(icon(on ? (sort.up ? "up" : "down") : "both"));
      b.title = on ? `${SORTS.where[sort.up ? 0 : 1].replace("NAS", nas)}. Click to flip.` : `Sort by where it is: ${nas} or this Mac`;
      b.setAttribute("aria-label", b.title);
      continue;
    }
    b.replaceChildren(el("span", "", b.dataset.label), ...(on ? [icon(sort.up ? "up" : "down")] : []), ...(b.dataset.sort === "name" ? [] : [el("i", "grip")]));
    b.title = on ? `${SORTS[sort.by][sort.up ? 0 : 1].replace("NAS", nas)}. Click to flip.` : `Sort by ${b.dataset.label.toLowerCase()}`;
  }
  $("show").disabled = at !== "both";
  for (const id of FILTERS) $(id).classList.toggle("on", $(id).selectedIndex > 0 && !$(id).disabled);
  const used = $("loose").checked || FILTERS.some((id) => $(id).classList.contains("on"));
  $("extra").classList.toggle("on", used);
  $("refine-btn").classList.toggle("on", refined());
  $("refine-clear").hidden = !refined();
  $("clear").hidden = !used;
}
function tag(text, title, off) {
  const b = button("", off);
  b.append(icon("x"));
  b.title = title; b.setAttribute("aria-label", title);
  return el("span", "tag", el("span", "", text), b);
}
const refilter = () => { filters(); run(); };
for (const b of all("[data-icon]")) b.append(icon(b.dataset.icon));
// The rail shows its own labels at once, in place of the system's slow tooltips
for (const b of all(".rail button[title]")) { b.dataset.hint = b.title; b.removeAttribute("title"); }
// Nothing is cut off: scroll towards the end of either list and more arrive
list.addEventListener("scroll", () => {
  paint();
  if (loadingMore || !hasMore || !$("report").hidden) return;
  if (list.scrollTop + list.clientHeight > list.scrollHeight - 400) run(true);
});
for (const b of all("[data-place]")) b.onclick = () => { closePages(); place = b.dataset.place; within = null; refilter(); };
// A type filter is on or off: click the lit one to clear it
for (const b of all("[data-kind]")) b.onclick = () => { closePages(); kind = kind === b.dataset.kind ? "any" : b.dataset.kind; refilter(); };
$("favs").onclick = () => { closePages(); favOnly = !favOnly; refilter(); q.focus(); };
const keep = (key, value) => { try { localStorage.setItem(key, JSON.stringify(value)); } catch { /* it just won't be remembered */ } };
function sortBy(by) {
  sort = { by, up: by === sort.by ? !sort.up : SORTS[by][2] };
  keep("sort", sort);
  refilter();
}
for (const id of ["show", "min", "loose"]) $(id).onchange = refilter;
const clearFilters = () => { for (const id of FILTERS) $(id).selectedIndex = 0; $("loose").checked = false; };
$("clear").onclick = () => { clearFilters(); refilter(); };

$("heads").checked = view.heads;
$("heads").onchange = () => {
  view.heads = $("heads").checked;
  try { localStorage.setItem("view", JSON.stringify(view)); } catch { /* it just won't be remembered */ }
  redraw();
};

// ---- browsing into folders ----

// `within` is the folder that's open. With nothing typed its contents are listed, and typing searches inside it.
// Each place visited is kept, with what was typed there, so Back and Forward work as in Finder.
let homePath = "", mountPath = "", past = [], ahead = [];
// Where you are: the folder, what's typed, and the rail's filters
const spot = () => ({ within, text: q.value, place, kind, fav: favOnly });
const sameSpot = (a, b) => !!a && !!b && (a.within?.path || "") === (b.within?.path || "") && a.text.trim() === b.text.trim() && a.place === b.place && a.kind === b.kind && !!a.fav === !!b.fav;
// Nothing typed, no folder and no filter isn't anywhere worth going back to
const nowhere = (s) => !s.within && !s.text.trim() && !s.fav && s.kind === "any";
function keepPast(s) {
  if (nowhere(s) || sameSpot(s, past[past.length - 1])) return;
  past.push(s);
  if (past.length > 60) past.shift();
}
function land(to) {
  within = to.within; q.value = to.text; crossed();
  place = to.place || place; kind = to.kind || "any"; favOnly = !!to.fav;
  // Before searching, so arriving here isn't taken for moving on from the last place
  rested = spot(); clearTimeout(restTimer);
  showLarge();
  drawNav();
}
function visit(to) { keepPast(spot()); ahead = []; land({ place, kind: "any", ...to }); }
function back() { if (past.length) { if (!nowhere(spot())) ahead.unshift(spot()); land(past.pop()); } }
function forward() { if (ahead.length) { keepPast(spot()); land(ahead.shift()); } }
// A search you stay on for a moment counts as somewhere you've been. The moment you move on from it,
// by typing or changing a filter, it goes into the history, so Back is ready straight away.
let rested = null, restTimer;
function leave() {
  if (!rested || sameSpot(spot(), rested)) return;
  keepPast(rested); ahead = []; rested = null;
  drawNav();
}
function noteSoon() {
  clearTimeout(restTimer);
  restTimer = setTimeout(() => { rested = spot(); }, 700);
}
function drawNav() { $("nav-back").disabled = !past.length; $("nav-fwd").disabled = !ahead.length; }
$("nav-back").onclick = () => { back(); q.focus(); };
$("nav-fwd").onclick = () => { forward(); q.focus(); };
// The search that led here
const cameFrom = () => [...past].reverse().find((p) => !p.within);
function results() { visit({ within: null, text: cameFrom()?.text || "" }); }
// The open folder as steps from the top of its place, each with its full path
function trail() {
  if (!within) return [];
  const p = within.path, under = (root) => !!root && `${p}/`.startsWith(`${root}/`);
  const root = within.nas && under(mountPath) ? mountPath : !within.nas && under(homePath) ? homePath : "";
  const steps = [{ name: within.nas ? nas : "This Mac", path: root, top: true }];
  let at = root;
  for (const part of p.slice(root.length).split("/").filter(Boolean)) { at += `/${part}`; steps.push({ name: part.normalize("NFC"), path: at }); }
  return steps;
}
const folderAt = (step) => ({ within: { path: step.path, nas: within.nas, label: `In ${step.name}` }, text: "" });
function upFolder() {
  const steps = trail(), above = steps[steps.length - 2];
  if (above?.path) visit(folderAt(above)); else results();
}
// The footer turns into a path bar while a folder is open
function drawTrail() {
  const bar = $("trail"), on = large && !!within, steps = trail();
  bar.hidden = !on;
  $("find").classList.toggle("browsing", on);
  const all = `Search ${nas === "NAS" ? "your NAS" : nas} and this Mac`;
  for (const at of ["placeholder", "aria-label"]) q.setAttribute(at, on ? `Search in ${steps[steps.length - 1].name}` : all);
  if (!on) return;
  const nav = (name, title, live, go) => {
    const b = button("", go);
    b.append(icon(name)); b.className = "sq"; b.disabled = !live; b.title = title; b.setAttribute("aria-label", title);
    return b;
  };
  const first = button("", results);
  first.append(icon("search"), cameFrom()?.text.trim() || "Search");
  first.className = "st from"; first.title = "Back to the search results (Esc)";
  bar.replaceChildren(
    nav("up", "Up a folder (⌘↑)", true, upFolder),
    el("span", "steps", first, ...steps.flatMap((s, i) => {
      const last = i === steps.length - 1;
      const e = last ? el("b", "st", s.name) : button(s.name, () => visit(folderAt(s)));
      if (!last) { e.className = "st"; e.disabled = !s.path; }
      if (s.top) e.prepend(icon(within.nas ? "nas" : "mac"));
      return [el("i", "sep", "›"), e];
    })));
}

// ---- columns ----

// Every column the larger view can show, in the order they sit. A width of 0 shares out the room that's left.
const COLS = {
  where: ["Where", 96], folder: ["Folder", 0], path: ["File Path", 0], date: ["Date Modified", 108], created: ["Date Created", 108],
  opened: ["Date Last Opened", 128], size: ["Size", 76], type: ["Kind", 64], tags: ["Tags", 120],
};
// Where a file is shows as an icon at the start of its row, so Where isn't one of the usual columns
const cols = { shown: ["folder", "date", "size", "type"], w: {}, v: 2 };
try {
  const kept = JSON.parse(localStorage.getItem("cols"));
  // From before the icon: Where was a column for everyone, so take it out once
  if (Array.isArray(kept?.shown)) Object.assign(cols, { shown: Object.keys(COLS).filter((id) => kept.shown.includes(id) && (kept.v === 2 || id !== "where")), w: kept.w || {} });
} catch { /* nothing kept, so the usual four */ }

function drawCols() {
  const width = (id) => cols.w[id] ? `${cols.w[id]}px` : COLS[id][1] ? `${COLS[id][1]}px` : `minmax(90px,${id === "path" ? 2 : 1.4}fr)`;
  win.style.setProperty("--grid", ["10px", "20px", "minmax(120px,2.3fr)", ...cols.shown.map(width)].join(" "));
  $("cols").replaceChildren(...["place", "name", ...cols.shown].map((id) => {
    const by = id === "place" ? "where" : id;
    const b = button(id === "name" ? "Name" : id === "place" ? "" : COLS[id][0], (e) => { if (!e.target.closest(".grip")) sortBy(by); });
    b.dataset.sort = by; b.dataset.col = id;
    return b;
  }));
  // A column that has gone can't stay the one sorted by
  if (!["name", "where"].includes(sort.by) && !cols.shown.includes(sort.by)) { sort = { by: "name", up: true }; keep("sort", sort); }
}
// Drag the edge of a heading to make its column wider or narrower
$("cols").addEventListener("mousedown", (e) => {
  const head = e.target.closest(".grip")?.parentElement;
  if (!head || e.button) return;
  e.preventDefault();
  const id = head.dataset.col, from = e.clientX, was = head.getBoundingClientRect().width;
  const move = (ev) => { cols.w[id] = Math.round(Math.max(44, Math.min(900, was + ev.clientX - from))); drawCols(); filters(); };
  const up = () => { removeEventListener("mousemove", move); removeEventListener("mouseup", up); keep("cols", cols); };
  addEventListener("mousemove", move); addEventListener("mouseup", up);
});
// Right-click the headings to choose which columns show
$("cols").addEventListener("contextmenu", () => {
  const columns = Object.keys(COLS).map((id) => [id, COLS[id][0], cols.shown.includes(id)]).sort((a, b) => a[1].localeCompare(b[1]));
  invoke("cols_menu", { columns }).catch(oops);
});
listen("cols", (e) => {
  const id = e.payload;
  if (id === "auto") cols.w = {};
  else if (COLS[id]) cols.shown = Object.keys(COLS).filter((c) => (c === id) !== cols.shown.includes(c));
  keep("cols", cols);
  drawCols(); filters();
  // Last opened dates and tags have to be asked for. Any other column is already known.
  if (["opened", "tags"].includes(id) && cols.shown.includes(id)) run("same"); else redraw();
});

const TAG_COLOURS = { Red: "#ff5f57", Orange: "#ff9f0a", Yellow: "#ffd60a", Green: "#30d158", Blue: "#0a84ff", Purple: "#bf5af2", Grey: "#98989d", Gray: "#98989d" };
const dot = (name) => { const d = el("i", "dot"); d.style.background = TAG_COLOURS[name]; return d; };
// The icon at the start of a row: the NAS or this Mac
function placed(f) {
  const s = icon(f.on_nas ? "nas" : "mac");
  s.classList.add("pl", f.on_nas ? "nas" : "mac");
  return s;
}
// One file's entry under a column
function cell(f, id, parts) {
  const last = ` › ${parts[parts.length - 1]}`, two = ` › ${parts.slice(-2).join(" › ")}`;
  if (id === "where") return el("span", `at ${f.on_nas ? "nas" : "mac"}`, icon(f.on_nas ? "nas" : "mac"), el("span", "", f.on_nas ? nas : "This Mac"));
  if (id === "folder") return mid("dir", parts.join(" › "), Math.min((two.length <= 24 ? two : last).length, 30));
  if (id === "path") return mid("dir", f.path.normalize("NFC"), Math.min(f.name.length + 1, 16));
  if (id === "size") return el("span", "b-size", bytes(f.size) || "–");
  if (id === "type") return el("span", "n ty", f.ext);
  if (id === "tags") return el("span", "tgs", ...(f.tags || []).flatMap((t) => [...(TAG_COLOURS[t] ? [dot(t)] : []), el("span", "", t)]));
  return el("span", "b-date", day(f[id === "date" ? "modified" : id]) || "–");
}

// ---- refine ----

// What a row can test, and the ways it can test it
const RULES = {
  name: ["Name", "text"], any: ["Name or Folder", "text"], content: ["Text Content", "content"], ext: ["File Extension", "list"], kind: ["Content Kind", "kind"],
  size: ["File Size", "size"], modified: ["Modified", "date"], created: ["Created", "date"], opened: ["Last Opened", "date"], tags: ["Tags", "tag"],
};
const HOWS = {
  text: [["contains", "contains"], ["is", "is"], ["isnt", "is not"], ["begins", "begins with"], ["ends", "ends with"], null, ["prefixes", "contains prefixes"], ["words", "contains words"], ["all", "contains all"]],
  content: [["contains", "contains"], ["words", "contains words"]],
  list: [["is", "is"], ["isnt", "is not"]], kind: [["is", "is"], ["isnt", "is not"]],
  size: [["gt", "is greater than"], ["lt", "is less than"]],
  date: [["within", "is within the last"], ["after", "is after"], ["before", "is before"]],
  tag: [["is", "is"], ["contains", "contains"]],
};
const UNITS = { size: [["1000", "KB"], ["1000000", "MB"], ["1000000000", "GB"]], date: [["86400", "days"], ["604800", "weeks"], ["2592000", "months"], ["31536000", "years"]] };
const KINDS = [["any", "Any"], ["folder", "Folder"], ["audio", "Audio"], ["video", "Video"], ["image", "Image"], ["document", "Document"], ["archive", "Archive"]];
const blank = () => ({ field: "name", how: "contains", v: "", u: "" });
const refine = { rules: [blank()], tags: [], top: 0, least: false, order: "modified", open: false };
try {
  const kept = JSON.parse(localStorage.getItem("refine"));
  if (Array.isArray(kept?.rules) && kept.rules.length) Object.assign(refine, kept, { rules: kept.rules.filter((r) => RULES[r.field]) });
  if (!refine.rules.length) refine.rules = [blank()];
} catch { /* nothing kept */ }

// A row as the search wants it: sizes in bytes, "the last 3 weeks" in seconds, dates as seconds since 1970
function wire(r) {
  const type = RULES[r.field][1], n = parseFloat(r.v);
  let value = r.v;
  if (type === "size") value = n > 0 ? String(Math.round(n * (+r.u || 1e6))) : "";
  else if (type === "date" && r.how === "within") value = n > 0 ? String(Math.round(n * (+r.u || 86400))) : "";
  else if (type === "date") { const t = Date.parse(`${r.v}T00:00:00`); value = Number.isNaN(t) ? "" : String(t / 1000); }
  else if (type === "kind") value = r.v || "any";
  return { field: r.field, how: r.how, value };
}
const refined = () => refine.tags.length > 0 || refine.top > 0 || (refine.ins || []).length > 0 || refine.rules.some((r) => { const w = wire(r); return w.value.trim() && w.value !== "any"; });

function choice(options, value, label, on) {
  const s = el("select");
  for (const o of options) {
    const opt = el("option", "", o ? o[1] : "──────────");
    if (o) opt.value = o[0]; else opt.disabled = true;
    s.append(opt);
  }
  s.value = value; s.setAttribute("aria-label", label);
  s.onchange = () => on(s.value);
  return s;
}
function drawRules() {
  const changedRule = () => { keep("refine", refine); filters(); changed(); };
  $("rules").replaceChildren(...refine.rules.map((r, i) => {
    const type = RULES[r.field][1], hows = HOWS[type];
    if (!hows.some((h) => h && h[0] === r.how)) r.how = hows[0][0];
    const typed = (kind, hint) => {
      const b = el("input");
      b.type = kind; b.value = r.v; b.placeholder = hint; b.spellcheck = false; b.autocomplete = "off";
      b.setAttribute("aria-label", "Value"); b.setAttribute("autocorrect", "off"); b.setAttribute("autocapitalize", "off");
      if (kind === "number") b.min = "0";
      b.oninput = () => { r.v = b.value; changedRule(); };
      return b;
    };
    const unit = () => { r.u ||= UNITS[type][type === "size" ? 1 : 0][0]; return choice(UNITS[type], r.u, "Unit", (u) => { r.u = u; changedRule(); }); };
    const value = type === "kind" ? [choice(KINDS, r.v || "any", "Kind", (v) => { r.v = v; changedRule(); })]
      : type === "size" ? [typed("number", "0"), unit()]
      : type === "date" ? (r.how === "within" ? [typed("number", "0"), unit()] : [typed("date", "")])
      : [typed("text", type === "list" ? "flac, mp3" : type === "tag" ? "A tag on this Mac" : type === "content" ? "Words inside the file, on this Mac" : "")];
    const less = button("", () => { refine.rules.splice(i, 1); if (!refine.rules.length) refine.rules = [blank()]; drawRules(); changedRule(); });
    const more = button("", () => { refine.rules.splice(i + 1, 0, blank()); drawRules(); keep("refine", refine); $("rules").children[i + 1].querySelector("input")?.focus(); });
    less.className = more.className = "sq pm"; less.append(icon("minus")); more.append(icon("plus"));
    less.title = "Remove this row"; more.title = "Add a row"; less.setAttribute("aria-label", less.title); more.setAttribute("aria-label", more.title);
    return el("div", "rr rule",
      choice(Object.entries(RULES).map(([id, [text]]) => [id, text]), r.field, "What to test", (f) => { const same = RULES[f][1] === type; Object.assign(r, { field: f, v: same ? r.v : "", u: same ? r.u : "" }); drawRules(); changedRule(); }),
      choice(hows, r.how, "How", (h) => { const was = r.how; r.how = h; if (type === "date" && (was === "within") !== (h === "within")) { r.v = ""; r.u = ""; } drawRules(); changedRule(); }),
      el("span", "val", ...value), less, more);
  }));
}
function drawRefine() {
  drawRules();
  $("tagdots").replaceChildren(...["Red", "Orange", "Yellow", "Green", "Blue", "Purple", "Grey"].map((name) => {
    const b = button("", () => { refine.tags = refine.tags.includes(name) ? refine.tags.filter((t) => t !== name) : [...refine.tags, name]; keep("refine", refine); drawRefine(); refilter(); });
    b.append(dot(name), name);
    b.setAttribute("aria-pressed", refine.tags.includes(name));
    return b;
  }));
  $("top").value = String(refine.top); $("least").value = refine.least ? "1" : ""; $("order").value = refine.order;
  // "100 most recently modified": the last two only mean something once there's a number
  $("least").hidden = $("order").hidden = !refine.top;
  $("limit-note").hidden = !!refine.top;
}
function setRefine(open) {
  refine.open = open; keep("refine", refine);
  $("refine").hidden = !open;
  $("refine-btn").setAttribute("aria-expanded", open);
  $("refine-btn").setAttribute("aria-pressed", open);
}
$("refine-btn").onclick = () => setRefine($("refine").hidden);
// Folders to leave out are a setting, so Clear all keeps them
$("refine-clear").onclick = () => { Object.assign(refine, { rules: [blank()], ins: [], tags: [], top: 0, least: false, order: "modified" }); keep("refine", refine); locs = locs.filter((r) => r.side === "out" && r.path); tidyLocs(); drawLocs(); drawRefine(); refilter(); };
for (const id of ["top", "least", "order"]) $(id).onchange = () => { Object.assign(refine, { top: +$("top").value, least: !!$("least").value, order: $("order").value }); keep("refine", refine); drawRefine(); refilter(); };
// Folders offered under a box as a location is typed. ↓ and ↑ move, Return or Tab takes one, Esc closes.
const hintBox = el("div", "hints");
hintBox.id = "hints"; hintBox.setAttribute("role", "listbox"); hintBox.hidden = true;
win.append(hintBox);
let hintFor = null, hintList = [], hintAt = -1, hintTurn = 0, hintTimer;
function closeHints() {
  hintBox.hidden = true; hintList = []; hintAt = -1;
  if (hintFor) { hintFor.box.setAttribute("aria-expanded", "false"); hintFor.box.removeAttribute("aria-activedescendant"); }
}
function drawHints() {
  const { box } = hintFor;
  hintBox.replaceChildren(...hintList.map((h, i) => {
    const o = el("div", `hint${i === hintAt ? " on" : ""}`, icon(h.on_nas ? "nas" : "mac"), el("b", "", h.label), el("small", "", h.note));
    o.id = `hint-${i}`; o.setAttribute("role", "option"); o.setAttribute("aria-selected", i === hintAt);
    // Before the box loses the pointer, so it keeps the keyboard
    o.onmousedown = (e) => { e.preventDefault(); takeHint(i); };
    return o;
  }));
  hintBox.hidden = !hintList.length;
  box.setAttribute("aria-expanded", String(!!hintList.length));
  if (hintAt >= 0) box.setAttribute("aria-activedescendant", `hint-${hintAt}`); else box.removeAttribute("aria-activedescendant");
  if (!hintList.length) return;
  // Under the box, or above it when there's no room below
  const r = box.getBoundingClientRect(), w = win.getBoundingClientRect(), tall = Math.min(hintBox.scrollHeight, 232);
  const below = w.bottom - r.bottom > tall + 12;
  Object.assign(hintBox.style, { left: `${r.left - w.left}px`, width: `${Math.max(r.width, 260)}px`, top: below ? `${r.bottom - w.top + 4}px` : `${r.top - w.top - tall - 4}px` });
  hintBox.children[hintAt]?.scrollIntoView({ block: "nearest" });
}
function askHints(spec) {
  hintFor = spec;
  clearTimeout(hintTimer);
  const mine = ++hintTurn;
  hintTimer = setTimeout(async () => {
    let found = [];
    try { found = await invoke("folder_hints", { text: spec.box.value, exclude: spec.exclude }); } catch { /* nothing to offer */ }
    if (mine !== hintTurn || document.activeElement !== spec.box) return;
    hintList = found;
    hintAt = -1;
    drawHints();
  }, 110);
}
function takeHint(i, onward) {
  const h = hintList[i], spec = hintFor;
  if (!h || !spec) return;
  closeHints();
  spec.take(h, onward);
}
function hinted(box, exclude, take) {
  const spec = { box, exclude, take };
  box.setAttribute("role", "combobox"); box.setAttribute("aria-autocomplete", "list"); box.setAttribute("aria-controls", "hints"); box.setAttribute("aria-expanded", "false");
  box.addEventListener("input", () => askHints(spec));
  // The box opens on the places to start from, or the folders inside the one it holds
  box.addEventListener("focus", () => askHints(spec));
  box.addEventListener("blur", () => { hintTurn++; closeHints(); });
  box.addEventListener("keydown", (e) => {
    if (hintBox.hidden && e.key === "ArrowDown") { e.preventDefault(); e.stopPropagation(); askHints(spec); return; }
    if (hintBox.hidden || hintFor !== spec) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault(); e.stopPropagation();
      hintAt = (hintAt + (e.key === "ArrowDown" ? 1 : hintAt < 0 ? 0 : -1) + hintList.length) % hintList.length;
      drawHints();
    } else if ((e.key === "Enter" && hintAt >= 0) || (e.key === "Tab" && !e.shiftKey && hintList.length)) {
      e.preventDefault(); e.stopPropagation();
      takeHint(Math.max(hintAt, 0), e.key === "Tab");
    } else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeHints(); }
  });
  return spec;
}
$("refine").addEventListener("scroll", closeHints);

// Locations: a row for each folder to search in or leave out, built like the rows above them.
// Folders to search in are part of this search and kept on this Mac. Folders to leave out are a setting:
// they hold for every search, the small menu's too. A row with nothing in it yet changes nothing.
let locs = [];
const blankLoc = (side = "in") => ({ side, path: "", deep: true });
// A full path reads as where it is: Tower › music › old, or ~/Library
const wherePath = (f) => (!f.startsWith("/") ? f : mountPath && `${f}/`.startsWith(`${mountPath}/`) ? [nas, ...f.slice(mountPath.length + 1).split("/").filter(Boolean)].join(" › ") : homePath && `${f}/`.startsWith(`${homePath}/`) ? `~${f.slice(homePath.length)}` : f);
const outRow = (f) => (f.startsWith("=") ? { side: "out", path: f.slice(1), deep: false } : { side: "out", path: f, deep: true });
const outText = (r) => (r.path.startsWith("/") && !r.deep ? `=${r.path}` : r.path);
function loadLocs(ignore) {
  // What's being typed stays, and so do the folders to search in
  const kept = locs.filter((r) => r.side === "in" || !r.path);
  const ins = locs.length ? kept : (refine.ins || []).map((i) => ({ side: "in", path: i.path, deep: !i.shallow }));
  locs = [...ins, ...ignore.map(outRow)];
  tidyLocs();
  drawLocs();
}
// There's always a "Search in" row to start from, first, even when it's empty: that's "everywhere"
function tidyLocs() {
  if (!locs.some((r) => r.side === "in")) locs.unshift(blankLoc());
}
async function saveLocs() {
  refine.ins = locs.filter((r) => r.side === "in" && r.path).map((r) => ({ path: r.path, shallow: !r.deep }));
  keep("refine", refine);
  const outs = locs.filter((r) => r.side === "out" && r.path).map(outText);
  if (JSON.stringify(outs) !== JSON.stringify(saved.ignore)) {
    try { saved.ignore = await invoke("set_ignore", { folders: outs }); } catch (e) { oops(e); }
  }
  filters(); changed();
}
// Put a folder in a row. Says why not, if it can't be.
function setLoc(r, text) {
  let path = text.trim().replace(/\/+$/, "");
  if (path.startsWith("~") && homePath) path = homePath + path.slice(1);
  if (path === r.path) return true;
  if (path && r.side === "in" && !path.startsWith("/")) { say("Pick a folder to search in, starting from your NAS or this Mac.", true); return false; }
  if (path && r.side === "out" && [mountPath, homePath].includes(path)) { say(`Pick a folder inside ${path === mountPath ? nas : "this Mac"} to leave out.`, true); return false; }
  if (path && locs.some((x) => x !== r && x.side === r.side && x.path.toLowerCase() === path.toLowerCase())) { say("That folder already has a row.", true); return false; }
  r.path = path;
  saveLocs();
  return true;
}
function drawLocs() {
  $("locs").replaceChildren(...locs.map((r, i) => {
    // A name with no slash in front, such as appdata, is left out wherever it turns up
    const named = r.side === "out" && !!r.path && !r.path.startsWith("/");
    const side = choice([["in", "Search in"], ["out", "Leave out"]], r.side, "Search in or leave out", (v) => {
      if (v === "out" && [mountPath, homePath].includes(r.path)) { say(`Pick a folder inside ${r.path === mountPath ? nas : "this Mac"} to leave out.`, true); drawLocs(); return; }
      if (v === "in" && named) { say("A name on its own can only be left out. Pick a folder to search in.", true); drawLocs(); return; }
      r.side = v; tidyLocs(); drawLocs(); if (r.path) saveLocs();
    });
    const box = el("input");
    box.value = wherePath(r.path); box.placeholder = r.side === "in" ? "Everywhere. Pick a folder to search only there." : "Pick a folder, or type a name such as appdata";
    box.spellcheck = false; box.autocomplete = "off"; box.setAttribute("autocorrect", "off"); box.setAttribute("autocapitalize", "off");
    box.setAttribute("aria-label", r.side === "in" ? "Folder to search in" : "Folder to leave out");
    // Clicked into, it shows the path as it's built up: /Volumes/Tower/music/
    box.addEventListener("focus", () => { box.value = r.path && r.path.startsWith("/") ? `${r.path}/` : r.path; }, true);
    const spec = hinted(box, false, (h) => {
      // The NAS or this Mac as a whole can't be left out, but they're the way in to the folders that can
      const through = r.side === "out" && [mountPath, homePath].includes(h.value);
      if (through || setLoc(r, h.value)) { box.value = `${h.value}/`; askHints(spec); }
    });
    // Return on its own keeps what's typed. Return on a folder in the list has already taken that folder.
    box.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.defaultPrevented) { e.preventDefault(); closeHints(); if (setLoc(r, box.value)) box.blur(); } });
    const isNamed = () => r.side === "out" && !!r.path && !r.path.startsWith("/");
    const subs = () => {
      const d = choice(isNamed() ? [["1", "wherever it turns up"]] : [["1", "and its subfolders"], ["", "this folder only"]], isNamed() || r.deep ? "1" : "", "Subfolders", (v) => { r.deep = !!v; if (r.path) saveLocs(); });
      d.disabled = isNamed();
      return d;
    };
    let deep = subs();
    box.addEventListener("blur", () => {
      // Left at the NAS or this Mac itself, a "Leave out" row goes back to what it had, without complaint
      const whole = r.side === "out" && [mountPath, homePath].includes(box.value.trim().replace(/\/+$/, ""));
      if (!whole) setLoc(r, box.value);
      box.value = wherePath(r.path);
      // A name and a folder have different choices beside them
      if (deep.disabled !== isNamed()) { const fresh = subs(); deep.replaceWith(fresh); deep = fresh; }
    });
    const less = button("", () => { locs.splice(i, 1); tidyLocs(); drawLocs(); saveLocs(); });
    const more = button("", () => { locs.splice(i + 1, 0, blankLoc(r.side)); drawLocs(); $("locs").children[i + 1].querySelector("input").focus(); });
    less.className = more.className = "sq pm"; less.append(icon("minus")); more.append(icon("plus"));
    less.title = "Remove this row"; more.title = "Add a row"; less.setAttribute("aria-label", less.title); more.setAttribute("aria-label", more.title);
    return el("div", `rr loc ${r.side}`, side, el("span", "val", box), deep, less, more);
  }));
}
drawCols(); drawRefine(); setRefine(!!refine.open);

// ---- favourites ----

// Kept on this Mac with enough about each file to show it without searching
let favs = [], favOnly = false;
try { favs = (JSON.parse(localStorage.getItem("favourites")) || []).filter((f) => f && typeof f.path === "string" && typeof f.name === "string"); } catch { /* none kept */ }
const isFav = (f) => favs.some((x) => x.path === f.path);
function toggleFav(picked) {
  if (!picked.length) return;
  const add = !picked.every(isFav), label = picked.length === 1 ? picked[0].name : `${picked.length} files`;
  favs = add
    ? [...picked.filter((f) => !isFav(f)).map((f) => ({ name: f.name, folder: f.folder, path: f.path, size: f.size, modified: f.modified, is_dir: f.is_dir, on_nas: f.on_nas, kind: f.kind, ext: f.ext, same: [] })), ...favs]
    : favs.filter((x) => !picked.some((f) => f.path === x.path));
  try { localStorage.setItem("favourites", JSON.stringify(favs)); } catch { /* it just won't be remembered */ }
  // Only the list of favourites itself changes. Anywhere else the star just goes on or off the row.
  if (favOnly) run("same"); else for (const [i, e] of rows.entries()) e.classList.toggle("faved", isFav(files[i]));
  say(add ? `Added ${label} to Favourites` : `Removed ${label} from Favourites`);
}
// The ones that fit what's typed and the rail's filters. Folders first, as everywhere.
function favourites() {
  const words = q.value.toLowerCase().split(/\s+/).filter(Boolean);
  const text = (a, b) => a.localeCompare(b, undefined, { numeric: true, sensitivity: "base" });
  const by = { name: (a, b) => text(a.name, b.name), type: (a, b) => text(a.ext, b.ext), size: (a, b) => (a.size ?? -1) - (b.size ?? -1), date: (a, b) => (a.modified ?? 0) - (b.modified ?? 0), where: (a, b) => b.on_nas - a.on_nas, folder: (a, b) => text(a.folder, b.folder) }[sort.by];
  return favs
    .filter((f) => (place === "both" || (place === "nas") === f.on_nas) && (kind === "any" || (kind === "folder" ? f.is_dir : !f.is_dir && f.kind === kind)))
    .filter((f) => words.every((w) => `${f.folder}/${f.name}`.toLowerCase().includes(w)))
    .sort((a, b) => b.is_dir - a.is_dir || (a.is_dir ? text(a.name, b.name) : large ? by(a, b) * (sort.up ? 1 : -1) || text(a.name, b.name) : 0));
}

// ---- scanning the NAS with Diskover ----

let scanning = null;
async function scanStart(plan) {
  let before = null;
  try { before = (await invoke("scan_status", { index: plan.index })).finished; } catch { /* nothing to compare with */ }
  await invoke("scan_start", { index: plan.index, root: plan.root });
  logText = ""; logError = "";
  scanning = { index: plan.index, base: plan.count, before, count: null, moved: Date.now(), going: false, began: Date.now() };
  drawScan();
  setTimeout(scanPoll, 3000);
}
async function scanPoll() {
  if (!scanning) return;
  let st = null;
  try { st = await invoke("scan_status", { index: scanning.index }); } catch { /* try again next time */ }
  if (st) {
    // A rescan empties the index first, so the count only means something once it has dropped
    if (st.running || st.count < scanning.base * 0.9 || !scanning.base) scanning.going = true;
    if (st.count !== scanning.count) { scanning.count = st.count; scanning.moved = Date.now(); }
    if (!st.running && st.finished !== null && st.finished !== scanning.before) return scanEnd(`Indexing finished: ${st.count.toLocaleString()} files and folders`, false, "done");
    if (Date.now() - scanning.moved > 10 * 60000) return scanEnd("Indexing seems to have stopped. Check Diskover on the NAS.", true, "stalled");
  }
  drawScan();
  setTimeout(scanPoll, 3000);
}
function drawScan() {
  const s = scanning, bar = $("scan-bar"), n = (s.count ?? 0).toLocaleString();
  $("scan").hidden = false;
  if (s.going && s.base) {
    bar.value = Math.min(99, Math.round(((s.count ?? 0) / s.base) * 100));
    $("scan-say").textContent = `Indexing ${nas}: ${n} of about ${s.base.toLocaleString()}`;
  } else {
    bar.removeAttribute("value");
    $("scan-say").textContent = s.going ? `Indexing ${nas}: ${n} files so far` : `Starting to index ${nas}…`;
  }
  fit();
  drawIndex();
}
// Scans this Mac has started, newest first, for the Index page
let scanLog = [];
try { scanLog = JSON.parse(localStorage.getItem("scanlog")) || []; } catch { /* none kept */ }
function scanEnd(text, bad, how) {
  if (scanning && how) {
    scanLog.unshift({ at: Math.round(scanning.began / 1000), secs: Math.round((Date.now() - scanning.began) / 1000), count: scanning.count ?? 0, how });
    scanLog = scanLog.slice(0, 8);
    keep("scanlog", scanLog);
  }
  scanning = null;
  $("scan").hidden = true;
  say(text, bad);
  scanAge(true);
  run("same");
  loadIndex(true);
}

// ---- the Index page ----

// A dashboard for the Diskover index: how big and how fresh it is, what a scan needs, and Scan now and Stop.
// Opened from the rail, in the larger view.
let indexOpen = false, indexInfo = null, indexError = "", access = null, asking = false, indexBusy = "", indexNote = "", indexTimer;
function openIndex() {
  if (!ready) return openSettings();
  indexOpen = true; asking = false; indexNote = "";
  if (!large) setLarge(true);
  closeSettings();
  $("index").hidden = false;
  pages();
  drawIndex();
  loadIndex(true);
}
function closeIndex() {
  if (!indexOpen) return;
  indexOpen = false;
  clearTimeout(indexTimer);
  $("index").hidden = true;
  pages();
  drawIndex();
}
$("index-btn").onclick = () => { if (indexOpen) { closeIndex(); q.focus(); } else openIndex(); };
// The numbers every few seconds while the page is open. Whether Uncrate can get in is slower to ask, so less often.
let accessAt = 0;
// What Diskover has said during the scan Uncrate last started
let logText = "", logOpen = false, logError = "", lastIndex = null;
try { lastIndex = JSON.parse(localStorage.getItem("lastindex")); } catch { /* none kept */ }
async function loadLog() {
  try { logText = await invoke("scan_log"); logError = ""; } catch (e) { logError = String(e); }
}
async function copyLog() {
  try { await navigator.clipboard.writeText(logText); }
  catch {
    const t = el("textarea"); t.value = logText; document.body.append(t); t.select();
    document.execCommand("copy"); t.remove();
  }
  indexNote = "Log copied."; drawIndex();
}
async function loadIndex(all) {
  clearTimeout(indexTimer);
  const jobs = [invoke("index_info").then((i) => { indexInfo = i; indexError = ""; }, (e) => { indexInfo = null; indexError = String(e); })];
  if (all || Date.now() - accessAt > 30000) { accessAt = Date.now(); jobs.push(invoke("scan_access").then((a) => { access = a; }, () => { access = null; })); }
  if (access?.ssh !== false && (all || scanning)) jobs.push(loadLog());
  await Promise.all(jobs);
  // The figures from the last finished scan stay on the page while the next one rebuilds the index
  if (!scanning && indexInfo?.index && indexInfo.finished && indexInfo.files) {
    lastIndex = { finished: indexInfo.finished, started: indexInfo.started, files: indexInfo.files, folders: indexInfo.folders, bytes: indexInfo.bytes };
    keep("lastindex", lastIndex);
  }
  // A scan started somewhere else, such as Diskover's own schedule, is followed too
  if (!scanning && access?.scanning && indexInfo?.index) {
    scanning = { index: indexInfo.index, base: 0, before: indexInfo.finished, count: null, moved: Date.now(), going: true, began: Date.now(), elsewhere: true };
    setTimeout(scanPoll, 1000);
  }
  drawIndex();
  if (indexOpen) indexTimer = setTimeout(() => loadIndex(false), scanning ? 4000 : 15000);
}
const took = (secs) => (secs < 90 ? `${Math.round(secs)} sec` : secs < 5400 ? `${Math.round(secs / 60)} min` : `${(secs / 3600).toFixed(1)} hours`);
const whenAt = (t) => new Date(t * 1000).toLocaleString(undefined, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
function drawIndex() {
  const i = indexInfo, a = access, none = !!i && !i.index, down = !i && !!indexError;
  const old = i?.finished ? (Date.now() / 1000 - i.finished) / 86400 : 0;
  const state = scanning ? ["Indexing", "busy"] : down ? ["Not answering", "bad"] : none ? ["No index", "warn"] : !i ? ["Checking", ""] : old > 7 ? ["Out of date", "warn"] : ["Up to date", "ok"];
  // The rail's icon carries a dot when a scan is running or the index wants attention
  $("index-btn").setAttribute("aria-pressed", indexOpen);
  $("index-btn").dataset.dot = scanning ? "busy" : ["bad", "warn"].includes(state[1]) ? "warn" : "";
  if (!indexOpen) return;
  const n = (x) => (x ?? 0).toLocaleString();
  const lead = scanning ? `Diskover is crawling every folder on ${nas}. Indexing rebuilds the index, so until it finishes searches of ${nas} will miss files.`
    : down ? `Uncrate can't reach Diskover's index on ${nas}, so the NAS can't be searched.`
    : none ? `Diskover hasn't indexed ${nas} yet. Index it to make it searchable.`
    : !i ? "Looking at the index…"
    : old > 7 ? `The index is ${Math.round(old)} days old. Files added to or removed from ${nas} since then won't show correctly.`
    : `Searches of ${nas} use this index. It was last brought up to date ${ago(i.finished ?? 0)}.`;

  // The scan card: what can be done now, and the button that does it
  const act = (text, name, go, kind = "") => { const b = button(text, go); b.className = `act ${kind}`; if (name) b.prepend(icon(name)); b.disabled = !!indexBusy; return b; };
  const what = (title, text) => el("div", "what", el("b", "", title), el("small", "", text));
  let card;
  if (scanning) {
    const s = scanning, pct = s.going && s.base ? Math.min(99, Math.round(((s.count ?? 0) / s.base) * 100)) : null, secs = (Date.now() - s.began) / 1000;
    const bar = el("progress"); bar.max = 100; if (pct !== null) bar.value = pct;
    const left = pct && pct > 3 ? ` · about ${took((secs / pct) * (100 - pct))} left` : "";
    card = [el("div", "what", el("b", "", s.going ? (s.base ? `${n(s.count)} of about ${n(s.base)} files and folders` : `${n(s.count)} files and folders so far`) : "Starting to index…"), bar,
      el("small", "", `${s.elsewhere ? "Started outside Uncrate · " : ""}${pct !== null ? `${pct}% · ` : ""}${took(secs)} so far${left}`),
      ...(!s.elsewhere && logText ? [el("small", "now", logText.slice(logText.lastIndexOf("\n") + 1).replace(/^[\d-]+ [\d:,.]+ - \S+ - [A-Z]+ - /, ""))] : [])),
      act(indexBusy === "stop" ? "Stopping…" : "Stop indexing", "", stopScan, "danger")];
  } else if (down) card = [what("Nothing to index with", `Check that the Diskover and Elasticsearch containers are started on ${nas}.`), act("Check again", "", () => loadIndex(true))];
  else if (a && !a.ssh) card = [what("Indexing can't be started from here yet", `One step, once: give this Mac a key to ${nas}. You type the NAS password in Terminal, not here.`), act("Set up access", "key", setupAccess, "main")];
  else if (asking) card = [what(none ? `Index ${nas} for the first time?` : `Index ${nas} again?`, none ? "Diskover will build its first index. A large NAS can take an hour or more. It carries on if you close this window."
      : `Diskover will rebuild the index of ${n(i.files + i.folders)} files and folders. Until it finishes, searches of ${nas} will miss files. It carries on if you close this window.`),
    act(indexBusy === "start" ? "Starting…" : "Start indexing", "play", startScan, "main"), act("Cancel", "", () => { asking = false; drawIndex(); })];
  else card = [what(none ? "Build the first index" : "Index for changes", i?.started && i?.finished ? `The last crawl took ${took(i.finished - i.started)}.` : "A large NAS can take an hour or more."),
    act(none ? "Build index" : "Index now", "play", () => { asking = true; drawIndex(); }, "main")];

  const mini = (text, go) => { const b = button(text, go); b.className = "mini"; return b; };
  const tile = (name, value, sub) => el("div", "tile", el("small", "", name), el("b", "", value), el("small", "", sub || "\u00a0"));
  const has = !!i?.index;
  // While a scan rebuilds the index, the tiles keep the last finished scan's figures
  const t = scanning && lastIndex ? lastIndex : has ? i : null, was = scanning && lastIndex ? "before this indexing" : "";
  // The log keeps its place when the page is drawn again
  const oldLog = $("index").querySelector("pre.log"), atEnd = !oldLog || oldLog.scrollTop + oldLog.clientHeight >= oldLog.scrollHeight - 6, wasAt = oldLog?.scrollTop ?? 0;
  const canLog = !!logText || !!logError || (scanning && !scanning.elsewhere);
  const logBar = el("div", "logbar", el("b", "", "Indexing log"), el("small", "", logError ? logError : !logText ? "Nothing from Diskover yet." : scanning && !scanning.elsewhere ? "What Diskover is saying, newest at the bottom." : "From the last indexing started in Uncrate."),
    ...(logText ? [mini("Copy", copyLog)] : []), mini(logOpen ? "Hide log" : "Show log", () => { logOpen = !logOpen; drawIndex(); if (logOpen) loadLog().then(drawIndex); }));
  const logPre = el("pre", "log"); logPre.textContent = logText || "Nothing yet."; logPre.tabIndex = 0;
  const row = (ok, name, text, fix) => el("div", "need", el("i", `mk ${ok === true ? "ok" : ok === false ? "bad" : "warn"}`, icon(ok === true ? "tick" : "alert")), el("b", "", name), el("span", "", text), ...(fix ? [fix] : []));
  const trim = (p) => String(p || "").replace(/\/+$/, "");
  const sameRoot = has && (!saved.index_root || trim(i.root) === trim(saved.index_root));
  const log = scanLog.length ? scanLog : (i?.finished ? [{ at: i.started ?? i.finished, secs: i.started ? i.finished - i.started : null, count: i.files + i.folders, how: "done" }] : []);
  $("index").replaceChildren(
    el("div", "ih", el("h2", "", "Index"), el("span", `pill ${state[1]}`, state[0])),
    el("p", "lead", lead),
    el("div", `card scan${scanning ? " on" : ""}`, ...card),
    ...(indexNote ? [el("p", "inote", indexNote)] : []),
    ...(canLog ? [el("div", "card logs", logBar, ...(logOpen ? [logPre] : []))] : []),
    el("div", `tiles${t ? "" : " off"}`,
      tile("Last indexed", t?.finished ? ago(t.finished) : "–", t?.finished ? `${whenAt(t.finished)}${t.started ? ` · crawl time ${took(t.finished - t.started)}` : ""}` : ""),
      tile("Files", t ? n(t.files) : "–", was), tile("Folders", t ? n(t.folders) : "–", was), tile(`Size on ${nas}`, t ? bytes(t.bytes) || "0 bytes" : "–", t ? was || "all files added up" : "")),
    el("div", "two-up",
      el("div", "card", el("h3", "", "What indexing needs"),
        row(down ? false : i ? true : null, "Elasticsearch", down ? indexError.replace(/\s*\([^()]*\)\s*$/, "") : i ? `Answering in ${n(i.ms)} ms` : "Checking…", down ? mini("Settings", openSettings) : null),
        row(!a ? null : a.ssh, "Access to start indexing", !a ? "Checking…" : a.ssh ? `Key in place for ${a.to}` : `No key for ${a.to} yet`, a && !a.ssh ? mini("Set up", setupAccess) : null),
        row(!a || !a.ssh ? null : !!a.container, "Diskover container", !a ? "Checking…" : !a.ssh ? "Can't be seen until access is set up" : a.container ? `${a.container}, running${a.scanning ? " and indexing" : ""}` : "Not running. Start it in Unraid's Docker tab."),
        row(!has || sameRoot ? true : null, "Folder indexed", has ? (sameRoot ? `${i.root}, the shared folder` : `${i.root}. Settings says ${saved.index_root}.`) : `Will be ${i?.root || saved.index_root || "the shared folder"}`)),
      el("div", "card", el("h3", "", "Recent indexing"),
        ...(log.length ? log.map((s) => el("div", "past", el("i", `d ${s.how === "done" ? "ok" : "warn"}`), el("span", "", `Started ${whenAt(s.at)}`),
          el("small", "", s.how === "done" ? `${s.secs !== null ? `Crawl time ${took(s.secs)} · ` : ""}${n(s.count)} files and folders indexed` : s.how === "stopped" ? `Stopped after ${took(s.secs)}` : `Stalled after ${took(s.secs)}`)))
          : [el("small", "none", "None yet.")]))));
  if (logOpen) logPre.scrollTop = atEnd ? logPre.scrollHeight : wasAt;
}
async function startScan() {
  indexBusy = "start"; indexNote = ""; drawIndex();
  try {
    await scanStart(await invoke("scan_plan"));
    asking = false;
  } catch (e) { indexNote = String(e); }
  indexBusy = ""; drawIndex(); loadIndex(true);
}
async function stopScan() {
  indexBusy = "stop"; indexNote = ""; drawIndex();
  try {
    await invoke("scan_stop");
    indexBusy = "";
    scanEnd("Indexing stopped. The index is incomplete until indexing runs to the end.", true, "stopped");
    indexNote = `Indexing was stopped part-way, so the index is incomplete and searches of ${nas} will miss files. Index again and let it finish to put that right.`;
  } catch (e) { indexNote = String(e); }
  indexBusy = ""; drawIndex();
}
// Opens Terminal, where the NAS password is typed. Then keep looking until the key works.
async function setupAccess() {
  indexNote = "";
  try {
    await invoke("scan_setup");
    indexNote = "Terminal has opened. Type the NAS password there, then come back: this page notices when it has worked.";
    drawIndex();
    for (let tries = 0; tries < 40 && indexOpen && !access?.ssh; tries++) {
      await new Promise((r) => setTimeout(r, 3000));
      try { access = await invoke("scan_access"); } catch { /* ask again */ }
    }
    if (access?.ssh) indexNote = "";
  } catch (e) { indexNote = String(e); }
  drawIndex();
}

// How old the NAS's results are
let scans = [], asked = 0;
async function scanAge(now) {
  if (large && (now || Date.now() - asked > 60000)) {
    asked = Date.now();
    try { scans = await invoke("scans"); } catch { scans = []; } // a failed search says why
  }
  const done = scans.filter((s) => s.finished !== null), last = Math.max(...done.map((s) => s.finished));
  $("age").textContent = scans.some((s) => s.running) ? `Indexing ${nas} now, so results may be incomplete` : done.length ? `${nas} indexed ${ago(last)}` : "";
  $("age").title = scans.map((s) => `${s.path}: ${s.running ? "indexing now" : `finished ${new Date(s.finished * 1000).toLocaleString()}`}`).join("\n");
}
function ago(t) {
  const mins = (Date.now() / 1000 - t) / 60, n = (x, unit) => `${Math.round(x)} ${unit}${Math.round(x) === 1 ? "" : "s"} ago`;
  return mins < 2 ? "just now" : mins < 59.5 ? n(mins, "minute") : mins < 36 * 60 ? n(mins / 60, "hour") : mins < 60 * 1440 ? n(mins / 1440, "day") : `on ${day(t)}`;
}

function tools(open) {
  if (open) $("tools").style.right = `${win.offsetWidth - $("extra").getBoundingClientRect().right}px`;
  $("tools").hidden = !open;
  $("extra").setAttribute("aria-expanded", open);
}
$("extra").onclick = () => tools($("tools").hidden);
document.addEventListener("mousedown", (e) => { if (!e.target.closest("#tools, #extra")) tools(false); });

// ---- connecting ----

const ROUTE = { lan: "LAN or Wi-Fi", tb: "Thunderbolt", other: "another address" };
let trouble = false;
listen("trouble", (e) => { trouble = !!e.payload; setRoute(route); });
function setRoute(r) {
  route = r;
  // Red when connecting failed or the NAS couldn't be searched
  if (trouble) $("led").dataset.bad = ""; else delete $("led").dataset.bad;
  document.body.classList.toggle("connected", !!r);
  // The light: green for LAN or Wi-Fi, blue for Thunderbolt, grey when off
  const text = `${r ? `${nas}: ${ROUTE[r]}` : `${nas}: not connected`}${trouble ? ". There's a problem" : ""}`;
  if (r) $("led").dataset.route = r; else delete $("led").dataset.route;
  $("power").dataset.hint = text; $("power").setAttribute("aria-label", `${text}. Connection options`);
}

const DOING = { connect: "Connecting…", "connect-tb": "Connecting…", disconnect: "Disconnecting…", repair: "Repairing…", speed: "Testing with a temporary 512 MB file…", check: "Checking…", ssh: "Asking the NAS…" };
let working = false;
async function job(name) {
  if (working) return null;
  working = true;
  document.body.classList.add("working");
  // Connecting and disconnecting say nothing when they work: the light shows it. A failure still says why.
  const quiet = ["ssh", "connect", "connect-tb", "disconnect"].includes(name);
  // The small menu has no footer until there's something to say, so "Connecting…" would push
  // everything up and then let it drop back. The light turns amber there instead.
  if (large || !["connect", "connect-tb", "disconnect"].includes(name)) say(DOING[name]);
  let out = null;
  try { out = await invoke("job", { name }); if (typeof out === "string") say(quiet ? "" : out); } catch (e) { oops(e); }
  working = false;
  document.body.classList.remove("working");
  setRoute(await invoke("status"));
  return out;
}
// The light opens the connection menu: connect, switch, health check, speed test, repair
$("power").onclick = () => (ready ? invoke("conn_menu").catch(oops) : openSettings());
listen("conn", (e) => (e.payload === "check" ? check() : job(e.payload)));
function setName(name) {
  nas = name;
  for (const e of all("[data-t]")) e.textContent = e.dataset.t.replace("{nas}", nas);
  for (const at of ["placeholder", "aria-label"]) q.setAttribute(at, `Search ${nas === "NAS" ? "your NAS" : nas} and this Mac`);
  for (const b of all("[data-tip]")) { b.dataset.hint = b.dataset.tip.replace("{nas}", nas); b.setAttribute("aria-label", b.dataset.hint); }
  setRoute(route); filters();
}

async function check() {
  const checks = await job("check");
  if (!checks) return;
  const bad = checks.filter((c) => c.state === "no").length, unsure = checks.some((c) => c.state === "unknown");
  say(bad ? `${bad} ${bad === 1 ? "thing needs" : "things need"} attention` : unsure ? "Everything that could be checked is fine" : "All checks passed", bad > 0);
  const lines = checks.map((c) => el("div", c.state, el("em", "", { yes: "Yes", no: "No", unknown: "Not sure" }[c.state]), el("span", "", c.name), el("small", "", c.detail)));
  // How long the last search took in each place
  const took = (ms) => (ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(1)} s`);
  const parts = speed ? [speed.nas !== null && `${nas} answered in ${took(speed.nas)}`, speed.mac !== null && `this Mac in ${took(speed.mac)}`].filter(Boolean) : [];
  lines.push(el("div", "", el("em", "", "Speed"), el("span", "", "Last search"), el("small", "", parts.length ? `"${speed.text}": ${parts.join(", ")}` : "Search for something, then run this again.")));
  const out = el("pre");
  out.hidden = true;
  const ask = button("Check from the NAS's side", async () => {
    const t = await job("ssh");
    if (t) { out.textContent = t.trim(); out.hidden = false; say(""); }
  });
  $("report").replaceChildren(...lines, el("p", "", button("Back to results", closeReport), ask), out);
  $("report").hidden = false; list.hidden = true;
  fit();
}
function closeReport() {
  $("report").hidden = true; list.hidden = false;
  say(""); fit(); q.focus();
}

// ---- keyboard ----

document.addEventListener("keydown", (e) => {
  const cmd = e.metaKey || e.ctrlKey;
  if (settingsOpen) {
    if (e.key === "Escape") { closeSettings(); q.focus(); }
    else if (cmd && e.code === "KeyW") { e.preventDefault(); invoke("hide_window"); }
    return;
  }
  const typing = document.activeElement === q;
  const free = typing || document.activeElement === document.body || list.contains(document.activeElement);
  const step = (n) => { e.preventDefault(); if (!looking || !typing) list.focus({ preventScroll: true }); select(selected + n, e.shiftKey ? "run" : ""); };
  const noText = q.selectionStart === q.selectionEnd && !String(getSelection());
  if (e.key === "Escape" && document.activeElement.closest("#refine")) { q.focus(); return; }
  if (e.key === "Escape") { if (looking) closeLook(); else if (!$("tools").hidden) tools(false); else if (indexOpen) closeIndex(); else if (!$("report").hidden) closeReport(); else if (large && within) results(); else invoke("hide_window"); }
  else if (cmd && e.key === "[" && large) { e.preventDefault(); back(); }
  else if (cmd && e.key === "]" && large) { e.preventDefault(); forward(); }
  else if (cmd && e.key === ",") { e.preventDefault(); openSettings(); }
  else if (cmd && e.code === "KeyW") { e.preventDefault(); invoke("hide_window"); }
  else if (cmd && e.key.toLowerCase() === "e") { e.preventDefault(); setLarge(!large); }
  else if (!free || list.hidden) return;
  else if (cmd && e.code === "KeyD") { e.preventDefault(); act("fav"); }
  else if (cmd && e.code === "KeyC" && e.altKey) { e.preventDefault(); act("path"); }
  else if (cmd && e.code === "KeyC" && (!typing || noText)) { e.preventDefault(); act("copy"); }
  else if (cmd && e.code === "KeyY") { e.preventDefault(); if (looking) closeLook(); else openLook(); }
  else if (e.key === "Enter" && !e.isComposing && rows.length) { e.preventDefault(); act(cmd ? "open" : files[selected]?.is_dir ? "within" : "finder"); }
  else if (cmd && e.key === "ArrowUp" && large && within) { e.preventDefault(); upFolder(); }
  else if (e.key === "ArrowDown") step(1);
  else if (e.key === "ArrowUp") step(-1);
  else if (e.key === "PageDown") step(5);
  else if (e.key === "PageUp") step(-5);
  else if (typing) return;
  else if (e.key === " ") { e.preventDefault(); if (looking) closeLook(); else openLook(); }
  else if (cmd && e.code === "KeyA") { e.preventDefault(); selectAll(); }
  // Carry on typing the search
  else if (!cmd && $("tools").hidden && (e.key.length === 1 || e.key === "Backspace")) q.focus();
});
q.addEventListener("input", closePages);
q.addEventListener("input", changed);
// A cross in the search box empties it
const crossed = () => { $("q-clear").hidden = !q.value; };
q.addEventListener("input", crossed);
// Not waiting for the search itself: Back lights up on the first key
q.addEventListener("input", leave);
$("q-clear").onclick = (e) => { e.preventDefault(); q.value = ""; crossed(); run(); q.focus(); };
let blockedFolders = [];
async function checkBlocked() { try { blockedFolders = await invoke("blocked") || []; } catch { blockedFolders = []; } }
checkBlocked();
document.addEventListener("contextmenu", (e) => e.preventDefault());

// ---- settings ----

const SYMBOLS = { Control: "⌃", Alt: "⌥", Shift: "⇧", Super: "⌘" };
const pretty = (s) => s.split("+").map((k) => SYMBOLS[k] || k.replace(/^(Key|Digit)/, "")).join(" ");
const FIELDS = { name: "name", lan: "lan_host", tb: "tb_host", export: "export", mount: "mount", es: "es_url", root: "index_root", ssh: "ssh_user", look: "look" };
let draft = "", saved = {};
// The Mac frosts the window itself, so it has to know light from dark too
const setLook = (l) => {
  document.documentElement.dataset.look = l;
  invoke("theme", { look: l }).then((glass) => document.documentElement.classList.toggle("glass", !!glass)).catch(() => {});
};

async function loadSettings() {
  const { settings: s, filled, shortcut_error, home } = await invoke("get_settings");
  saved = s; homePath = home || ""; mountPath = filled.mount || "";
  ready = !!s.lan_host;
  setName(filled.name);
  // Show what a blank means
  for (const [id, key] of Object.entries({ mount: "mount", es: "es_url", root: "index_root" })) $(`s-${id}`).placeholder = filled[key] || "Worked out for you";
  $("s-name").placeholder = s.found_name || "Uses the NAS's own name";
  setLook(s.look);
  loadLocs(s.ignore);
  shortcutText = shortcut_error ? "" : pretty(s.shortcut);
  return shortcut_error;
}
async function loadNameOnly() {
  const { settings, filled } = await invoke("get_settings");
  saved.found_name = settings.found_name;
  $("s-name").placeholder = settings.found_name || $("s-name").placeholder;
  setName(filled.name);
}
// Settings is a page in the larger view, like the Index page. The small menu has no settings.
let settingsOpen = false, dirty = false;
function fillSettings(error) {
  draft = saved.shortcut;
  $("s-shortcut").value = pretty(draft);
  for (const [id, key] of Object.entries(FIELDS)) $(`s-${id}`).value = saved[key];
  $("s-login").checked = saved.open_at_login;
  $("s-auto").checked = !!saved.auto_connect;
  $("s-error").textContent = error || "";
  $("s-title").textContent = ready ? "Settings" : "Welcome to Uncrate";
  $("s-hello").hidden = ready; $("s-lead").hidden = !ready;
  $("nas-list").hidden = $("share-list").hidden = true;
  drawLooks();
  setDirty(false);
}
function drawLooks() {
  for (const b of all("#looks button")) b.setAttribute("aria-pressed", b.dataset.look === $("s-look").value);
}
function setDirty(v, text) {
  dirty = v;
  $("cancel").disabled = !v;
  $("settings").querySelector("[type=submit]").disabled = !v && ready;
  $("s-state").textContent = text || (v ? "You have changes that aren't saved." : ready ? "Everything is saved." : "");
}
function pages() {
  $("find").classList.toggle("paged", indexOpen || settingsOpen);
  $("gear").setAttribute("aria-pressed", settingsOpen);
}
async function openSettings() {
  const error = await loadSettings();
  closeLook(); closeIndex();
  settingsOpen = true;
  fillSettings(error);
  if (!large) {
    setLarge(true);
    lastFit = "large";
    await invoke("resize", { large: true, height: win.offsetHeight });
  }
  $("settings").hidden = false;
  pages();
  await invoke("show_window");
  if (!ready) $("s-lan").focus();
}
function closeSettings() {
  if (!settingsOpen) return;
  settingsOpen = false;
  setLook(saved.look);
  $("settings").hidden = true;
  pages();
}
// Either page gives way to the results
function closePages() { closeIndex(); closeSettings(); }
$("gear").onclick = () => { if (settingsOpen) { closeSettings(); q.focus(); } else openSettings(); };
$("cancel").onclick = () => { setLook(saved.look); fillSettings(""); };
for (const b of all("#looks button")) b.onclick = () => { $("s-look").value = b.dataset.look; setLook(b.dataset.look); drawLooks(); setDirty(true); };
$("settings").addEventListener("input", () => setDirty(true));

// Look on the network and offer what's found
async function offer(boxId, fieldId, none, ask) {
  const box = $(boxId);
  box.hidden = false; box.textContent = "Looking…"; fit();
  try {
    const found = await ask();
    box.replaceChildren(...(found.length ? found.map((x) => button(x, () => { $(fieldId).value = x; box.hidden = true; setDirty(true); })) : [none]));
  } catch (e) { box.textContent = String(e); }
  fit();
}
$("find-nas").onclick = () => offer("nas-list", "s-lan", "Nothing announced itself. Type the address you use to open Unraid.", () => invoke("find_servers"));
$("find-share").onclick = () => offer("share-list", "s-export", "Nothing is shared over NFS yet. Turn on NFS export for a share in Unraid.", () => invoke("find_shares", { host: $("s-lan").value }));
$("s-shortcut").addEventListener("keydown", (e) => {
  if (e.key === "Tab" || e.key === "Escape") return;
  e.preventDefault();
  if (/^(Control|Alt|Shift|Meta)/.test(e.code)) return;
  if (!e.ctrlKey && !e.altKey && !e.metaKey && !/^F\d+$/.test(e.code)) { $("s-error").textContent = "Include ⌃, ⌥ or ⌘ in the shortcut."; return; }
  $("s-error").textContent = "";
  draft = [e.ctrlKey && "Control", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super", e.code].filter(Boolean).join("+");
  e.target.value = pretty(draft);
  setDirty(true);
});
$("settings").onsubmit = async (e) => {
  e.preventDefault();
  const settings = { shortcut: draft, open_at_login: $("s-login").checked, auto_connect: $("s-auto").checked };
  for (const [id, key] of Object.entries(FIELDS)) settings[key] = $(`s-${id}`).value;
  const first = !ready;
  try {
    await invoke("save_settings", { settings });
    fillSettings(await loadSettings());
    setDirty(false, "Saved.");
    // The first time, the page has done its job: on to searching
    if (first && ready) { closeSettings(); q.focus(); }
    run();
  } catch (err) { $("s-error").textContent = String(err); }
};

// ---- start ----

listen("shown", () => { scanAge(true); if (settingsOpen) return; q.focus(); q.select(); });
listen("open-settings", openSettings);
listen("route", (e) => setRoute(e.payload));
listen("auto-failed", (e) => say(String(e.payload), true));
listen("name", async () => { await loadNameOnly(); redraw(); });
new ResizeObserver(fit).observe(win);
filters();
$("grow").replaceChildren(icon("grow")); $("grow").title = "Larger view (⌘E)"; $("grow").setAttribute("aria-label", "Open the larger view");
loadSettings().then(async (error) => {
  setRoute(await invoke("status"));
  if (error) say(error, true);
  if (ready) { run(); q.focus(); } else openSettings();
  if (await invoke("wants_large")) openLarge();
});
// Opened by hand or from the Dock, Uncrate comes up in the larger view. The window is sized before it's shown.
async function openLarge() {
  await invoke("wants_large");
  if (!large) {
    setLarge(true);
    lastFit = "large";
    await invoke("resize", { large: true, height: win.offsetHeight });
  }
  await invoke("show_window");
}
listen("open-large", openLarge);
listen("full", (e) => win.classList.toggle("full", !!e.payload));
