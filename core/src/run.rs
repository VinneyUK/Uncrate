//! Running macOS command line tools without ever hanging the app.

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Full path on a Mac. Elsewhere (for testing) whatever is on PATH.
pub fn tool(path: &str) -> &str {
    if cfg!(target_os = "macos") { path } else { path.rsplit('/').next().unwrap_or(path) }
}

pub struct Output {
    pub ok: bool,
    pub out: String,
    pub err: String,
}

/// Run a command. `None` means it didn't finish in time and was stopped.
pub fn run(program: &str, args: &[&str], limit: Duration) -> Result<Option<Output>, String> {
    let mut child = Command::new(tool(program))
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Couldn't run {program}: {e}"))?;
    fn collect(mut r: impl Read + Send + 'static) -> mpsc::Receiver<String> {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut b = vec![];
            let _ = r.read_to_end(&mut b);
            let _ = tx.send(String::from_utf8_lossy(&b).into_owned());
        });
        rx
    }
    let out = collect(child.stdout.take().expect("piped"));
    let err = collect(child.stderr.take().expect("piped"));
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            // A process stuck on a dead mount may not die, so don't wait for it here
            std::thread::spawn(move || child.wait());
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let grace = Duration::from_secs(1);
    Ok(Some(Output {
        ok: status.success(),
        out: out.recv_timeout(grace).unwrap_or_default(),
        err: err.recv_timeout(grace).unwrap_or_default(),
    }))
}

/// Run a command that never finishes by itself, and return what it said in that time.
pub fn listen(program: &str, args: &[&str], time: Duration) -> String {
    let Ok(mut child) = Command::new(tool(program)).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else {
        return String::new();
    };
    let mut out = child.stdout.take().expect("piped");
    let reader = std::thread::spawn(move || {
        let mut b = vec![];
        let _ = out.read_to_end(&mut b);
        String::from_utf8_lossy(&b).into_owned()
    });
    std::thread::sleep(time);
    let _ = child.kill();
    let _ = child.wait();
    reader.join().unwrap_or_default()
}

/// Do something that might block forever on a dead network mount.
pub fn within<T: Send + 'static>(limit: Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(limit).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_commands_are_stopped() {
        let t = Instant::now();
        assert!(run("/bin/sleep", &["5"], Duration::from_millis(100)).unwrap().is_none());
        assert!(t.elapsed() < Duration::from_secs(2));
        assert_eq!(run("/bin/echo", &["hi"], Duration::from_secs(5)).unwrap().unwrap().out, "hi\n");
    }
}
