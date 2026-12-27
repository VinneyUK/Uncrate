//! Connecting the NAS over NFS, without needing an administrator password.
//! Unraid's usual NFS rule has "insecure" set, so it accepts a mount made by an
//! ordinary user. The password box is only a last resort.

use crate::run::{run, within};
use crate::{discover, nas, Settings};
use serde::Serialize;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const OPTIONS: &str = "resvport,vers=3";
const SECS_5: Duration = Duration::from_secs(5);

/// What's mounted at `folder`, from the output of `mount`.
fn source_of(mounts: &str, folder: &str) -> Option<String> {
    mounts.lines().find_map(|line| {
        let (source, rest) = line.split_once(" on ")?;
        let point = rest.rsplit_once(" (").map_or(rest, |(p, _)| p);
        let point = point.split(" type ").next().unwrap_or(point);
        point.eq_ignore_ascii_case(folder).then(|| source.to_string())
    })
}

/// The route the NAS is connected by: lan, tb or other. None if it isn't.
pub fn route(s: &Settings) -> Option<&'static str> {
    if s.mount.is_empty() {
        return None;
    }
    let out = run("/sbin/mount", &[], SECS_5).ok()??;
    let source = source_of(&out.out, &s.mount)?;
    let host = source.split(":/").next().unwrap_or("");
    Some(if host == s.lan_host { "lan" } else if !s.tb_host.is_empty() && host == s.tb_host { "tb" } else { "other" })
}

fn route_name(r: &str) -> &'static str {
    if r == "tb" { "Thunderbolt" } else { "LAN or Wi-Fi" }
}

fn host<'a>(s: &'a Settings, r: &str) -> &'a str {
    if r == "tb" { &s.tb_host } else { &s.lan_host }
}

fn port_open(host: &str, port: u16) -> bool {
    (host, port)
        .to_socket_addrs()
        .is_ok_and(|mut a| a.any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(3)).is_ok()))
}

fn sh(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Run a shell command as administrator. macOS shows its own password box, and
/// Uncrate never sees the password.
fn as_admin(command: &str, why: &str) -> Result<(), String> {
    let script = [
        "-e", "on run argv",
        "-e", "do shell script (item 1 of argv) with prompt (item 2 of argv) with administrator privileges",
        "-e", "end run",
        command, why,
    ];
    // Long enough to find and type a password
    let out = run("/usr/bin/osascript", &script, Duration::from_secs(300))?
        .ok_or("That took too long, so Uncrate stopped waiting.")?;
    if out.ok {
        return Ok(());
    }
    if out.err.contains("-128") {
        return Err("Cancelled. Nothing was changed.".into());
    }
    let e = out.err.trim();
    let e = e.split_once("execution error: ").map_or(e, |(_, m)| m);
    Err(match e {
        _ if e.contains("Permission denied") => "The NAS refused the connection. Check NFS export is on for that share, and that its rule allows this Mac.".into(),
        _ if e.contains("Resource busy") => "Something on this Mac is still using the NAS. Close it, or use Repair to force it.".into(),
        _ => format!("That didn't work: {e}"),
    })
}

/// The user ID of the person using the Mac.
fn my_id() -> Option<u32> {
    Some(std::fs::metadata(std::env::var("HOME").ok()?).ok()?.uid())
}

/// The last resort. Making the folder ours lets an ordinary mount work next time.
fn mount_command(s: &Settings, r: &str) -> String {
    format!(
        "/bin/mkdir -p {m} && /usr/sbin/chown {me} {m} && /sbin/mount -t nfs -o {OPTIONS} {src} {m}",
        me = my_id().unwrap_or(0),
        m = sh(&s.mount),
        src = sh(&format!("{}:{}", host(s, r), s.export))
    )
}

fn readable(s: &Settings) -> bool {
    let m = s.mount.clone();
    within(SECS_5, move || std::fs::read_dir(m).is_ok_and(|mut d| d.next().is_some())).unwrap_or(false)
}

fn after_mount(s: &Settings, r: &str, done: &str) -> Result<String, String> {
    if route(s).is_none() {
        return Err(format!("macOS said that worked, but {} still isn't connected. Try Repair.", s.name));
    }
    if !readable(s) {
        return Err(format!("{} is connected, but its folder won't open. If macOS asked for access, allow it, then try Repair.", s.name));
    }
    Ok(format!("{done} over {}", route_name(r)))
}

/// Is the NAS there to connect to over the LAN or Wi-Fi? Quiet: this is asked in the background.
pub fn answering(s: &Settings) -> bool {
    !s.lan_host.is_empty() && !s.export.is_empty() && port_open(&s.lan_host, 2049)
}

/// Check first, so there's no password box for something that can't work.
fn reachable(s: &Settings, r: &str) -> Result<(), String> {
    if host(s, r).is_empty() {
        return Err("Add your NAS's address in Settings first.".into());
    }
    if s.export.is_empty() {
        return Err("Choose a shared folder in Settings first.".into());
    }
    if port_open(host(s, r), 2049) {
        return Ok(());
    }
    Err(format!("{} isn't answering over {}. Nothing was changed. Run a health check to see why.", s.name, route_name(r)))
}

/// Does the NAS's folder in /Volumes exist, and is it ours?
#[derive(Debug, PartialEq)]
enum Folder {
    Missing,
    Mine,
    /// Left behind by an administrator mount, such as one made with sudo
    Other,
}

fn folder(s: &Settings) -> Folder {
    match std::fs::symlink_metadata(&s.mount) {
        Err(_) => Folder::Missing,
        Ok(m) if Some(m.uid()) == my_id() => Folder::Mine,
        Ok(_) => Folder::Other,
    }
}

fn percent(path: &str) -> String {
    path.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// Everywhere this export is mounted.
fn places(source: &str) -> Vec<String> {
    let out = run("/sbin/mount", &[], SECS_5).ok().flatten().map(|o| o.out).unwrap_or_default();
    out.lines()
        .filter_map(|l| l.strip_prefix(source)?.strip_prefix(" on ")?.rsplit_once(" (").map(|(p, _)| p.to_string()))
        .collect()
}

/// Connect as the person using the Mac. True if it worked.
fn mount_as_me(s: &Settings, r: &str) -> bool {
    let source = format!("{}:{}", host(s, r), s.export);
    match folder(s) {
        // The same way Finder's Connect to Server does it. macOS makes the folder.
        Folder::Missing => {
            let before = places(&source);
            let url = format!("nfs://{}{}", host(s, r), percent(&s.export));
            let script = ["-e", "on run argv", "-e", "mount volume (item 1 of argv)", "-e", "end run", &url];
            let _ = run("/usr/bin/osascript", &script, Duration::from_secs(45));
            for _ in 0..10 {
                if route(s).is_some() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            // It may have picked another name, such as "media-1". Take that away again.
            for stray in places(&source).iter().filter(|p| !before.contains(p)) {
                let _ = run("/usr/sbin/diskutil", &["unmount", stray], Duration::from_secs(15));
            }
            false
        }
        Folder::Mine => {
            let _ = run("/sbin/mount", &["-t", "nfs", "-o", "vers=3", &source, &s.mount], Duration::from_secs(30));
            route(s).is_some()
        }
        Folder::Other => false,
    }
}

fn mount(s: &Settings, r: &str) -> Result<(), String> {
    if folder(s) == Folder::Other {
        // Once: clear the old folder away, or make it ours if it isn't empty.
        let m = sh(&s.mount);
        as_admin(&format!("/bin/rmdir {m} 2>/dev/null || /usr/sbin/chown {} {m}", my_id().unwrap_or(0)), "Uncrate needs to do this once, so it won't have to ask again.")?;
    }
    if mount_as_me(s, r) {
        return Ok(());
    }
    as_admin(&mount_command(s, r), "Uncrate wants to connect your NAS.")
}

/// Disconnect whatever is mounted, as the person using the Mac if possible.
fn take_off(s: &Settings, force: bool) -> Result<(), String> {
    let limit = Duration::from_secs(20);
    let m = s.mount.as_str();
    // diskutil also clears the folder away, so it goes first
    let first: &[&str] = if force { &["unmount", "force", m] } else { &["unmount", m] };
    let second: &[&str] = if force { &["-f", m] } else { &[m] };
    for (program, args) in [("/usr/sbin/diskutil", first), ("/sbin/umount", second)] {
        let out = run(program, args, limit).ok().flatten();
        if route(s).is_none() {
            return Ok(());
        }
        if !force && out.is_some_and(|o| o.err.to_lowercase().contains("resource busy")) {
            return Err("Something on this Mac is still using the NAS. Close it, or use Repair to force it.".into());
        }
    }
    // Connected by an administrator, so only an administrator can undo it
    let flag = if force { "-f " } else { "" };
    // Clear the old folder too, so connecting next time doesn't have to ask
    let command = format!("/sbin/umount {flag}{m} && {{ /bin/rmdir {m} 2>/dev/null || true; }}", m = sh(m));
    as_admin(&command, "Uncrate wants to disconnect your NAS.")?;
    if route(s).is_some() { Err(format!("{} is still connected. Something may be using it.", s.name)) } else { Ok(()) }
}

pub fn connect(s: &Settings, r: &str) -> Result<String, String> {
    let now = route(s);
    if now == Some(if r == "tb" { "tb" } else { "lan" }) {
        return Ok(format!("Already connected over {}", route_name(r)));
    }
    reachable(s, r)?;
    if now.is_some() {
        take_off(s, false)?;
    }
    mount(s, r)?;
    after_mount(s, r, "Connected")
}

pub fn disconnect(s: &Settings) -> Result<String, String> {
    if route(s).is_none() {
        return Ok(format!("{} wasn't connected", s.name));
    }
    take_off(s, false)?;
    Ok("Disconnected. Search still works.".into())
}

/// Force off whatever is there, then connect again.
pub fn repair(s: &Settings) -> Result<String, String> {
    let now = route(s);
    let r = if now == Some("tb") && port_open(&s.tb_host, 2049) { "tb" } else { "lan" };
    reachable(s, r)?;
    if now.is_some() {
        take_off(s, true)?;
    }
    mount(s, r)?;
    after_mount(s, r, "Repaired and reconnected")
}

// ---- health check --------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct Check {
    pub name: &'static str,
    /// yes, no or unknown
    pub state: &'static str,
    pub detail: String,
}

pub fn check(s: &Settings) -> Vec<Check> {
    let now = route(s);
    let r = if now == Some("tb") { "tb" } else { "lan" };
    let h = host(s, r);
    let mut list = vec![];
    let mut add = |name, state, detail: String| list.push(Check { name, state, detail });
    let yes = |b| if b { "yes" } else { "no" };

    let nfs = port_open(h, 2049);
    let ping = nfs || run("/sbin/ping", &["-c", "1", "-t", "2", h], SECS_5).ok().flatten().is_some_and(|o| o.ok);
    add("NAS answers", yes(ping), if ping { format!("{h}, over {}", route_name(r)) } else { format!("Nothing at {h}. Check it's on and you're on your home network.") });
    add("File sharing is on", yes(nfs), if nfs { "NFS is listening".into() } else { "NFS isn't listening. Turn it on in Unraid under Settings > NFS.".into() });

    let shares = if nfs { discover::shares(h) } else { None };
    match shares {
        Some(l) if l.iter().any(|x| x.trim_end_matches('/') == s.export.trim_end_matches('/')) => add("Folder is shared", "yes", s.export.clone()),
        Some(l) => add("Folder is shared", "no", format!("{} isn't in the list. Check NFS export is on for that share. Shared now: {}", s.export, if l.is_empty() { "nothing".into() } else { l.join(", ") })),
        None => add("Folder is shared", "unknown", "The NAS didn't give its list".into()),
    }
    match now {
        None => add("Folder opens", "no", format!("{} isn't connected to this Mac", s.name)),
        Some(_) if readable(s) => add("Folder opens", "yes", s.mount.clone()),
        Some(_) => add("Folder opens", "no", "Connected, but it won't open. Try Repair.".into()),
    }
    match nas::count(s) {
        Ok(n) => add("Search index answers", yes(n > 0), if n > 0 { format!("{n} files and folders") } else { "It's empty. Index the NAS with Diskover.".into() }),
        Err(e) => add("Search index answers", "no", e),
    }
    list
}

/// Look from the NAS's side over SSH. Read only, and only with an SSH key.
/// Start a Diskover scan of the shared folder, on the NAS, and leave it running.
/// With an index name it replaces that index. Without, Diskover names a new one.
/// Gives back the name of the Diskover container it used.
/// The key Uncrate makes for itself, so setting it up never touches a key of yours
fn key() -> String {
    format!("{}/.ssh/uncrate_ed25519", std::env::var("HOME").unwrap_or_default().trim_end_matches('/'))
}

/// Run something on the NAS. Never asks for a password: with no key in place it fails at once.
fn ssh(s: &Settings, script: &str, limit: Duration) -> Result<Option<crate::run::Output>, String> {
    let (to, key) = (format!("{}@{}", s.ssh_user, s.lan_host), key());
    let mut args = vec!["-o", "BatchMode=yes", "-o", "ConnectTimeout=5", "-o", "StrictHostKeyChecking=accept-new"];
    if std::path::Path::new(&key).exists() {
        args.extend(["-i", key.as_str()]);
    }
    args.extend([to.as_str(), script]);
    run("/usr/bin/ssh", &args, limit)
}

/// Finds the Diskover container, by name or image, as `$c`
const CONTAINER: &str = "c=$(docker ps --format '{{.Names}} {{.Image}}' 2>/dev/null | grep -i diskover | grep -vi elastic | head -n 1 | cut -d' ' -f1)";

/// What starting and stopping a scan depends on
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Access {
    /// Uncrate can get in to the NAS over SSH
    pub ssh: bool,
    /// Why not, in SSH's words
    pub error: String,
    /// user@address, for saying what the key is for
    pub to: String,
    /// The Diskover container's name. Empty if it isn't running, or can't be seen.
    pub container: String,
    /// Diskover is scanning right now
    pub scanning: bool,
}

/// Can Uncrate get in, is Diskover's container up, and is it scanning?
pub fn access(s: &Settings) -> Access {
    let to = format!("{}@{}", s.ssh_user, s.lan_host);
    let script = format!("echo IN; {CONTAINER}; echo \"C=$c\"; [ -n \"$c\" ] && docker exec \"$c\" sh -c 'pgrep -f diskover[.]py >/dev/null 2>&1' && echo BUSY; true");
    match ssh(s, &script, Duration::from_secs(15)) {
        Ok(Some(out)) if out.out.lines().any(|l| l == "IN") => Access {
            ssh: true,
            error: String::new(),
            to,
            container: out.out.lines().find_map(|l| l.strip_prefix("C=")).unwrap_or("").trim().to_string(),
            scanning: out.out.lines().any(|l| l == "BUSY"),
        },
        Ok(Some(out)) => Access { error: out.err.trim().to_string(), to, ..Default::default() },
        Ok(None) => Access { error: "The NAS took too long to reply.".into(), to, ..Default::default() },
        Err(e) => Access { error: e, to, ..Default::default() },
    }
}

/// Where a scan started from Uncrate writes what Diskover says, inside the container
const LOG: &str = "/tmp/uncrate-scan.log";

/// The last lines Diskover wrote during the scan Uncrate started, oldest first. Empty when there's no log.
pub fn scan_log(s: &Settings) -> Result<String, String> {
    let script = format!("{CONTAINER}; [ -n \"$c\" ] || exit 0; docker exec \"$c\" tail -n 300 {LOG} 2>/dev/null");
    let out = ssh(s, &script, Duration::from_secs(15))?.ok_or("The NAS took too long to reply over SSH.")?;
    if !out.ok && out.out.trim().is_empty() && !out.err.trim().is_empty() {
        return Err(format!("Couldn't read the indexing log. ({})", out.err.trim()));
    }
    Ok(tidy_log(&out.out))
}

/// Without the colour codes and bare carriage returns a terminal would have swallowed
fn tidy_log(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' if chars.peek() == Some(&'[') => {
                chars.next();
                for d in chars.by_ref() {
                    if ('@'..='~').contains(&d) {
                        break;
                    }
                }
            }
            '\r' => {
                if chars.peek() != Some(&'\n') {
                    out.push('\n');
                }
            }
            c if c.is_control() && c != '\n' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out.lines().map(str::trim_end).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

/// Stop the scan that's running. What it had indexed so far stays in the index.
pub fn stop_scan(s: &Settings) -> Result<(), String> {
    let script = format!("{CONTAINER}; [ -n \"$c\" ] || {{ echo NOCONTAINER; exit 0; }}; docker exec \"$c\" sh -c 'pkill -f diskover[.]py; sleep 1; pgrep -f diskover[.]py >/dev/null 2>&1 && pkill -9 -f diskover[.]py; true'; echo STOPPED");
    let out = ssh(s, &script, Duration::from_secs(30))?.ok_or("The NAS took too long to reply over SSH.")?;
    match out.out.trim().lines().last().unwrap_or("") {
        "STOPPED" => Ok(()),
        "NOCONTAINER" => Err("There's no running Diskover container on the NAS, so there's no indexing to stop.".into()),
        _ => Err(format!("Couldn't stop indexing. ({})", if out.err.trim().is_empty() { out.out.trim() } else { out.err.trim() })),
    }
}

/// Give this Mac a key to the NAS, so scans can be started from here. Uncrate makes a key of its own,
/// then opens Terminal to copy it across. The NAS password is typed there, and Uncrate never sees it.
pub fn setup_access(s: &Settings) -> Result<(), String> {
    let plain = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'));
    if !plain(&s.ssh_user) || !plain(&s.lan_host) {
        return Err("Set the NAS address in Settings first.".into());
    }
    let key = key();
    if !std::path::Path::new(&key).exists() {
        let _ = std::fs::create_dir_all(std::path::Path::new(&key).parent().unwrap());
        let made = run("/usr/bin/ssh-keygen", &["-q", "-t", "ed25519", "-N", "", "-C", "Uncrate", "-f", &key], Duration::from_secs(20))?;
        if !made.is_some_and(|o| o.ok) {
            return Err("Couldn't make a key for Uncrate in your .ssh folder.".into());
        }
    }
    let to = format!("{}@{}", s.ssh_user, s.lan_host);
    let script = format!(
        "#!/bin/sh\nclear\necho 'Uncrate: giving this Mac a key to {to}'\necho\necho 'Type the NAS password for {user} when asked. It goes to the NAS, not to Uncrate.'\necho\n\
         if /usr/bin/ssh-copy-id -i {key}.pub -o StrictHostKeyChecking=accept-new {to}; then\n  echo\n  echo 'Done. Close this window and go back to Uncrate.'\nelse\n  echo\n  echo 'That did not work. Check the password and that SSH is turned on for the NAS, then try again from Uncrate.'\nfi\n",
        user = s.ssh_user,
        key = sh(&key),
    );
    let file = std::env::temp_dir().join("Uncrate NAS access.command");
    std::fs::write(&file, script).map_err(|e| format!("Couldn't write the set-up script: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700));
    }
    match run("/usr/bin/open", &[&file.to_string_lossy()], Duration::from_secs(10))? {
        Some(o) if o.ok => Ok(()),
        _ => Err("Couldn't open Terminal for the set-up.".into()),
    }
}

pub fn start_scan(s: &Settings, index: Option<&str>, root: &str) -> Result<String, String> {
    if root.is_empty() || !root.starts_with('/') || root.chars().any(|c| c == '\'' || c.is_control()) {
        return Err("Uncrate doesn't know which folder Diskover indexes. Set the index folder in Settings.".into());
    }
    let into = match index {
        Some(i) if crate::nas::index_name(i) => format!("-f -i '{i}'"),
        Some(_) => return Err("That index name isn't one Diskover would use.".into()),
        None => String::new(),
    };
    // Find the container by name or image, then diskover.py inside it, and run it as the
    // container's own user where it has one. "diskover[.]py" keeps pgrep from finding itself.
    let script = format!(
        "{CONTAINER}; \
         [ -n \"$c\" ] || {{ echo NOCONTAINER; exit 0; }}; \
         p=$(docker exec \"$c\" sh -c 'for f in /app/diskover/diskover.py /app/diskover.py /diskover/diskover.py; do [ -f $f ] && echo $f && break; done'); \
         [ -n \"$p\" ] || {{ echo NOSCRIPT; exit 0; }}; \
         docker exec \"$c\" sh -c 'pgrep -f diskover[.]py >/dev/null 2>&1' && {{ echo BUSY; exit 0; }}; \
         u=; docker exec \"$c\" id abc >/dev/null 2>&1 && u='-u abc'; \
         docker exec -d $u \"$c\" sh -c 'exec python3 \"$0\" \"$@\" >{LOG} 2>&1' \"$p\" {into} '{root}' && echo STARTED \"$c\""
    );
    let to = format!("{}@{}", s.ssh_user, s.lan_host);
    let out = ssh(s, &script, Duration::from_secs(30))?.ok_or("The NAS took too long to reply over SSH.")?;
    let said = out.out.trim();
    match said.lines().last().unwrap_or("") {
        l if l.starts_with("STARTED ") => Ok(l[8..].trim().to_string()),
        "NOCONTAINER" => Err("There's no running Diskover container on the NAS. Start it in Unraid's Docker tab first.".into()),
        "NOSCRIPT" => Err("The Diskover container is running, but diskover.py isn't where Uncrate looked for it.".into()),
        "BUSY" => Err("Diskover is already indexing. Uncrate will show the new results as they arrive.".into()),
        _ if !out.ok && said.is_empty() => Err(format!("Couldn't get in over SSH. This needs an SSH key set up for {to}. ({})", out.err.trim())),
        _ => Err(format!("Indexing didn't start. ({})", if out.err.trim().is_empty() { said } else { out.err.trim() })),
    }
}

pub fn ask_nas(s: &Settings) -> Result<String, String> {
    let to = format!("{}@{}", s.ssh_user, s.lan_host);
    let look = "echo Exports:; exportfs -v 2>/dev/null | sed 's/^/  /'; echo Listening for NFS and SMB:; \
                ss -tln 2>/dev/null | awk '$4 ~ /:(445|2049)$/ {print \"  \" $4}'";
    let out = ssh(s, look, Duration::from_secs(20))?.ok_or("The NAS took too long to reply over SSH.")?;
    if out.ok { Ok(out.out) } else { Err(format!("Couldn't get in over SSH. This needs an SSH key set up for {to}. ({})", out.err.trim())) }
}

// ---- speed test ----------------------------------------------------------

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Skip the Mac's file cache, or reading back would only measure memory.
#[cfg(target_os = "macos")]
fn uncached(f: &File) {
    use std::os::fd::AsRawFd;
    unsafe { libc::fcntl(f.as_raw_fd(), libc::F_NOCACHE, 1) };
}
#[cfg(not(target_os = "macos"))]
fn uncached(_: &File) {}

pub fn speed(s: &Settings) -> Result<String, String> {
    if route(s).is_none() {
        return Err(format!("Connect {} first", s.name));
    }
    speed_in(Path::new(&s.mount), 512)
}

fn speed_in(folder: &Path, mb: usize) -> Result<String, String> {
    let oops = |e: std::io::Error| format!("The speed test couldn't finish: {e}");
    let path = folder.join(format!(".uncrate-speed-{}.tmp", std::process::id()));
    // Noise, so the NAS can't compress it
    let mut x = 0x9E3779B97F4A7C15u64;
    let block: Vec<u8> = (0..1 << 17)
        .flat_map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x.to_le_bytes()
        })
        .collect();
    let mut f = OpenOptions::new().write(true).create_new(true).open(&path).map_err(oops)?;
    let temp = Temp(path);
    uncached(&f);
    let t = Instant::now();
    for _ in 0..mb {
        f.write_all(&block).map_err(oops)?;
    }
    f.sync_all().map_err(oops)?;
    let wrote = t.elapsed();
    drop(f);
    let mut f = File::open(&temp.0).map_err(oops)?;
    uncached(&f);
    let mut buf = vec![0; block.len()];
    let t = Instant::now();
    while f.read(&mut buf).map_err(oops)? > 0 {}
    let read = t.elapsed();
    let rate = |d: Duration| (mb as f64 * 1.048576 / d.as_secs_f64().max(0.001)).round();
    Ok(format!("Write {} MB/s, read {} MB/s", rate(wrote), rate(read)))
}

// ---- comparing copies ----------------------------------------------------

/// Read every copy in full and see whether they're identical.
pub fn identical(paths: &[String]) -> Result<bool, String> {
    let oops = |p: &str, e: std::io::Error| format!("Couldn't read {p}: {e}");
    let (first, rest) = paths.split_first().ok_or("Nothing to compare")?;
    for other in rest {
        let (mut a, mut b) = (File::open(first).map_err(|e| oops(first, e))?, File::open(other).map_err(|e| oops(other, e))?);
        let (mut x, mut y) = (vec![0; 1 << 20], vec![0; 1 << 20]);
        loop {
            let n = fill(&mut a, &mut x).map_err(|e| oops(first, e))?;
            let m = fill(&mut b, &mut y).map_err(|e| oops(other, e))?;
            if x[..n] != y[..m] {
                return Ok(false);
            }
            if n == 0 {
                break;
            }
        }
    }
    Ok(true)
}

fn fill(f: &mut File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tidies_the_log() {
        let raw = "\u{1b}[32mINFO\u{1b}[0m - Crawling /data\r\n\r\n10%\r20%\rdone  \n";
        assert_eq!(tidy_log(raw), "INFO - Crawling /data\n10%\n20%\ndone");
    }

    #[test]
    fn finds_the_mount() {
        let m = "/dev/disk3s1s1 on / (apfs, sealed)\n10.0.0.5:/mnt/user/media on /Volumes/media (nfs, nodev)\nx:/y on /Volumes/My (old) Disk (nfs)\n";
        assert_eq!(source_of(m, "/Volumes/Media").as_deref(), Some("10.0.0.5:/mnt/user/media"));
        assert_eq!(source_of(m, "/Volumes/My (old) Disk").as_deref(), Some("x:/y"));
        assert_eq!(source_of(m, "/Volumes"), None);
    }

    #[test]
    fn commands_are_quoted() {
        let s = Settings { mount: "/Volumes/It's $(x) here".into(), lan_host: "tower.local".into(), tb_host: "10.1.1.1".into(), export: "/mnt/user/media".into(), ..Default::default() };
        let c = mount_command(&s, "lan");
        assert!(c.contains(r"'/Volumes/It'\''s $(x) here'"), "{c}");
        assert!(c.contains("'tower.local:/mnt/user/media'"));
        assert!(mount_command(&s, "tb").contains("10.1.1.1"));
        assert_eq!(percent("/mnt/my files"), "/mnt/my%20files");
    }

    #[test]
    fn speed_test_cleans_up_and_compare_works() {
        let d = std::env::temp_dir().join(format!("uncrate-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert!(speed_in(&d, 4).unwrap().starts_with("Write "));
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
        let f = |n: &str, b: &[u8]| { let p = d.join(n); std::fs::write(&p, b).unwrap(); p.to_string_lossy().into_owned() };
        let big = vec![7u8; (1 << 20) + 5];
        let mut other = big.clone();
        *other.last_mut().unwrap() = 8;
        let (a, b, c) = (f("a", &big), f("b", &big), f("c", &other));
        assert!(identical(&[a.clone(), b.clone()]).unwrap());
        assert!(!identical(&[a, b, c]).unwrap());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
