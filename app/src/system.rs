//! The few things only macOS itself can do.

/// Apps that can open a file like this, as (name, path). The usual one is first.
#[cfg(target_os = "macos")]
pub fn apps_for(path: &str, is_dir: bool) -> Vec<(String, String)> {
    use objc2::rc::autoreleasepool;
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSString, NSURL};

    // Ask about an empty stand-in with the same ending, so this works while the
    // NAS isn't connected and never waits for it
    let ext = uncrate_core::extension(path.rsplit('/').next().unwrap_or(""));
    let ext = if ext.chars().all(|c| c.is_ascii_alphanumeric()) { ext } else { String::new() };
    let dir = std::env::temp_dir().join(format!("uncrate-type-{}", std::process::id()));
    let fake = dir.join(if ext.is_empty() { "file".into() } else { format!("file.{ext}") });
    let made = std::fs::create_dir_all(&dir).and_then(|_| if is_dir { std::fs::create_dir_all(&fake) } else { std::fs::write(&fake, "") });
    let mut list: Vec<String> = vec![];
    if made.is_ok() {
        autoreleasepool(|_| {
            let url = NSURL::fileURLWithPath(&NSString::from_str(&fake.to_string_lossy()));
            let space = NSWorkspace::sharedWorkspace();
            let path = |u: &NSURL| u.path().map(|p| p.to_string().trim_end_matches('/').to_string());
            list.extend(space.URLForApplicationToOpenURL(&url).and_then(|u| path(&u)));
            if objc2::available!(macos = 12.0) {
                list.extend(space.URLsForApplicationsToOpenURL(&url).iter().filter_map(|u| path(&u)));
            }
        });
    }
    let _ = std::fs::remove_dir_all(&dir);
    named(list)
}

/// Put the files on the clipboard, as Finder's Copy does.
#[cfg(target_os = "macos")]
pub fn copy_files(paths: &[String]) -> Result<(), String> {
    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::{NSPasteboard, NSPasteboardWriting};
    use objc2_foundation::{NSArray, NSString, NSURL};

    let files: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> =
        paths.iter().map(|p| ProtocolObject::from_retained(NSURL::fileURLWithPath(&NSString::from_str(p)))).collect();
    let board = NSPasteboard::generalPasteboard();
    board.clearContents();
    if board.writeObjects(&NSArray::from_retained_slice(&files)) { Ok(()) } else { Err("macOS wouldn't copy that.".into()) }
}

/// Stand-ins, for testing the window away from a Mac
#[cfg(not(target_os = "macos"))]
pub fn apps_for(_: &str, _: bool) -> Vec<(String, String)> {
    named(["/Applications/VLC.app", "/Applications/Audacity.app", "/Applications/VLC.app"].map(String::from).to_vec())
}
#[cfg(not(target_os = "macos"))]
pub fn copy_files(paths: &[String]) -> Result<(), String> {
    super::pbcopy(&format!("FILES\n{}", paths.join("\n")))
}

/// Name them, keep the first of any repeats, and put all but the first in order.
fn named(paths: Vec<String>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for p in paths {
        let name = p.rsplit('/').next().unwrap_or("").trim_end_matches(".app").to_string();
        if !name.is_empty() && !out.iter().any(|(n, _)| *n == name) {
            out.push((name, p));
        }
    }
    if out.len() > 1 {
        out[1..].sort_by_key(|(n, _)| n.to_lowercase());
    }
    out.truncate(25);
    out
}

/// Give the window a tall title bar with nothing in it but the Mac's own red, yellow and green buttons,
/// which then sit level with the search bar. `on` false takes it away again, for the small menu.
/// In full screen the bar is hidden, and macOS shows the buttons when the pointer reaches the top.
#[cfg(target_os = "macos")]
pub fn title_bar(w: &tauri::WebviewWindow, on: bool, full: bool) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSTitlebarSeparatorStyle, NSToolbar, NSWindow, NSWindowTitleVisibility, NSWindowToolbarStyle};
    let (Ok(ptr), Some(mtm)) = (w.ns_window(), MainThreadMarker::new()) else { return };
    if ptr.is_null() {
        return;
    }
    // The window belongs to Tauri and outlives this call, which runs on the main thread
    let win: &NSWindow = unsafe { &*(ptr as *const NSWindow) };
    if on {
        win.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        win.setTitlebarAppearsTransparent(true);
        if win.toolbar().is_none() {
            let bar = NSToolbar::new(mtm);
            win.setToolbar(Some(&bar));
        }
        win.setToolbarStyle(NSWindowToolbarStyle::UnifiedCompact);
        // In full screen a toolbar is a solid band across the top, over the search bar
        if let Some(bar) = win.toolbar() {
            if bar.isVisible() == full {
                bar.setVisible(!full);
            }
        }
        win.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
    } else if win.toolbar().is_some() {
        win.setToolbar(None);
    }
}
