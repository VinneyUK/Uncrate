#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod system;

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::image::Image;
use tauri::http::{Request, Response};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, PhysicalPosition, State, UriSchemeResponder, WebviewWindow, WindowEvent};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_global_shortcut::{GlobalShortcutExt as _, ShortcutState};
use uncrate_core::run::{tool, within};
use uncrate_core::{discover, find, link, nas, preview as look, Settings};

struct App {
    settings: Mutex<Settings>,
    /// lan, tb or other, when the NAS is connected
    route: Mutex<Option<&'static str>>,
    /// The larger view is open
    large: AtomicBool,
    /// The larger view is in full screen
    full: AtomicBool,
    /// The Dock icon is showing, and when it last came or went
    docked: AtomicBool,
    docked_at: Mutex<Option<Instant>>,
    /// The larger view has been asked for and the page hasn't opened it yet
    open_large: AtomicBool,
    /// A file is being dragged out or the right-click menu is open, so losing focus must not hide the menu
    dragging: AtomicBool,
    /// A connect, check or test is running. One at a time.
    working: AtomicBool,
    blurred_at: Mutex<Option<Instant>>,
    /// Why the shortcut isn't working, if it isn't
    shortcut_error: Mutex<Option<String>>,
    /// The larger view's size and place, and what was last written to disk
    frame: Mutex<Option<Frame>>,
    saved_frame: Mutex<Option<Frame>>,
    /// The right-click or connection menu on screen
    menu: Mutex<Option<Menu<tauri::Wry>>>,
    /// macOS is frosting the window, so the page should be see-through
    glass: AtomicBool,
    /// Files Quick Look has shown lately, by number
    previews: Mutex<Vec<(u64, look::Shown)>>,
    /// Connecting failed, or the NAS couldn't be searched. Cleared when either next works.
    trouble: AtomicBool,
    /// Which menu bar icon is showing
    tray: Mutex<String>,
    /// Don't connect automatically for now: you disconnected by hand
    auto_paused: AtomicBool,
    /// When connecting automatically last failed. It waits a while before trying again.
    auto_failed: Mutex<Option<Instant>>,
    /// Why it isn't connecting automatically just now, for the connection menu
    auto_note: Mutex<String>,
}

/// What macOS passes when it opens Uncrate at login
const AT_LOGIN: &str = "--login";

fn main() {
    tauri::Builder::default()
        // Opened by macOS at login, Uncrate is told so, and stays in the menu bar
        .plugin(tauri_plugin_autostart::Builder::new().args([AT_LOGIN]).build())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _, event| {
                    if event.state() == ShortcutState::Pressed {
                        toggle(app);
                    }
                })
                .build(),
        )
        .register_asynchronous_uri_scheme_protocol("preview", |ctx, request, reply| serve(ctx.app_handle(), request, reply))
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            if let Some(pick) = id.strip_prefix("file:") {
                let _ = app.emit("menu", pick);
            } else if let Some(pick) = id.strip_prefix("conn:") {
                let _ = app.emit("conn", pick);
            } else if let Some(pick) = id.strip_prefix("cols:") {
                let _ = app.emit("cols", pick);
            }
        })
        .invoke_handler(tauri::generate_handler![
            search, reveal, copy_text, copy_files, file_menu, cols_menu, conn_menu, blocked, privacy, index_info, scan_access, scan_setup, scan_stop, scan_log, wants_large, show_window, folder_hints, theme, scan_plan, scan_start, scan_status, preview, scans, set_ignore, drag_out, compare, job, status, resize, hide_window, get_settings, save_settings, find_servers, find_shares
        ])
        .setup(|app| {
            // In the menu bar only, until the larger view is open: see `dock`
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let settings = load_settings(app.handle());
            // Opened by hand, from the Dock, Finder or Spotlight, it starts in the larger view.
            // Opened by macOS at login, it waits in the menu bar.
            let at_login = std::env::args().any(|a| a == AT_LOGIN);
            // A login item made by an older version doesn't say it's one. Writing it again does.
            if settings.open_at_login && !at_login {
                let _ = app.autolaunch().enable();
            }
            let shortcut_error = app
                .global_shortcut()
                .register(settings.shortcut.as_str())
                .err()
                .map(|e| shortcut_message(&settings.shortcut, &e.to_string()));
            let frame = frame_file(app.handle())
                .and_then(|f| std::fs::read_to_string(f).ok())
                .and_then(|t| serde_json::from_str::<Frame>(&t).ok())
                .filter(|f| [f.x, f.y, f.w, f.h].iter().all(|n| n.abs() < 50_000.0) && f.w >= LEAST.0 - 1.0 && f.h >= LEAST.1 - 1.0);
            app.manage(App {
                settings: Mutex::new(settings),
                route: Mutex::new(None),
                trouble: AtomicBool::new(false),
                tray: Mutex::new(String::new()),
                auto_paused: AtomicBool::new(false),
                auto_failed: Mutex::new(None),
                auto_note: Mutex::new(String::new()),
                large: AtomicBool::new(false),
                full: AtomicBool::new(false),
                docked: AtomicBool::new(false),
                docked_at: Mutex::new(None),
                open_large: AtomicBool::new(!at_login),
                dragging: AtomicBool::new(false),
                working: AtomicBool::new(false),
                blurred_at: Mutex::new(None),
                shortcut_error: Mutex::new(shortcut_error),
                frame: Mutex::new(frame),
                saved_frame: Mutex::new(frame),
                menu: Mutex::new(None),
                glass: AtomicBool::new(false),
                previews: Mutex::new(vec![]),
            });
            // Frosted glass behind the window. The page only tints it.
            #[cfg(target_os = "macos")]
            {
                let done = frost(&main_window(app.handle()), 14.0);
                app.state::<App>().glass.store(done, Ordering::SeqCst);
            }
            build_tray(app.handle())?;
            watch_route(app.handle().clone());
            watch_auto(app.handle().clone());
            if !settings_file(app.handle())?.exists() {
                store_settings(app.handle(), &Settings::default())?;
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::Focused(false) => {
                let app = window.app_handle();
                let s = app.state::<App>();
                *s.blurred_at.lock().unwrap() = Some(Instant::now());
                // The small menu closes when you click away. The larger view stays,
                // and so does the menu while a password box or a drag has the focus.
                let stay = [&s.large, &s.dragging, &s.working].iter().any(|b| b.load(Ordering::SeqCst));
                // The Dock icon going takes the focus for a moment. That isn't a click away.
                let dock_moved = s.docked_at.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_millis(700));
                if !stay && !dock_moved {
                    hide(app);
                }
            }
            WindowEvent::Moved(_) => note_frame(window.app_handle()),
            WindowEvent::Resized(_) => {
                let app = window.app_handle();
                note_frame(app);
                full_screen(app);
                // Leaving full screen, the last resize can come before macOS says it has left
                let again = app.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(1200));
                    full_screen(&again);
                });
            }
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                hide(window.app_handle());
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("Uncrate could not start")
        .run(|_app, _event| {
            // A click on the Dock icon opens the larger view
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                open_large(_app);
            }
        });
}

// ---- window --------------------------------------------------------------

fn main_window(app: &AppHandle) -> WebviewWindow {
    app.get_webview_window("main").expect("main window exists")
}

fn show(app: &AppHandle) {
    let w = main_window(app);
    // A larger view you've moved stays where you put it
    let keep = app.state::<App>().large.load(Ordering::SeqCst);
    if !keep {
        place(app, &w);
    }
    let _ = w.unminimize();
    let _ = w.show();
    if !keep {
        // Again now it's on screen, in case its size wasn't known before
        place(app, &w);
    }
    let _ = w.set_focus();
    // The page inside needs the keyboard too
    let page: &tauri::Webview = w.as_ref();
    let _ = page.set_focus();
    let _ = app.emit("shown", ());
    dock(app, app.state::<App>().large.load(Ordering::SeqCst));
}

/// Frosted glass behind the window. The small menu rounds its own corners; a real Mac window has its own.
#[cfg(target_os = "macos")]
fn frost(w: &WebviewWindow, radius: f64) -> bool {
    use tauri::window::{Effect, EffectState, EffectsBuilder};
    w.set_effects(EffectsBuilder::new().effect(Effect::Popover).state(EffectState::Active).radius(radius).build()).is_ok()
}

/// The larger view is a real Mac window: macOS draws and runs its red, yellow and green buttons, over the
/// search bar. The small menu is a bare panel under the menu bar icon.
fn chrome(app: &AppHandle, w: &WebviewWindow, large: bool) {
    let _ = w.set_visible_on_all_workspaces(!large);
    let _ = w.set_decorations(large);
    #[cfg(target_os = "macos")]
    {
        if large {
            let _ = w.set_title_bar_style(tauri::TitleBarStyle::Overlay);
        }
        if app.state::<App>().glass.load(Ordering::SeqCst) {
            frost(w, if large { 0.0 } else { 14.0 });
        }
        let win = w.clone();
        let full = app.state::<App>().full.load(Ordering::SeqCst);
        let _ = w.run_on_main_thread(move || system::title_bar(&win, large, large && full));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

/// Notice the larger view going into or out of full screen, and fit the top bar to it.
fn full_screen(app: &AppHandle) {
    let s = app.state::<App>();
    let w = main_window(app);
    let full = s.large.load(Ordering::SeqCst) && w.is_fullscreen().unwrap_or(false);
    if s.full.swap(full, Ordering::SeqCst) == full {
        return;
    }
    let _ = app.emit("full", full);
    #[cfg(target_os = "macos")]
    {
        let large = s.large.load(Ordering::SeqCst);
        let win = w.clone();
        let _ = w.run_on_main_thread(move || system::title_bar(&win, large, full));
    }
}

/// The Dock icon shows only while the larger view is open. The small menu and a closed window leave
/// Uncrate in the menu bar alone.
fn dock(app: &AppHandle, on: bool) {
    let s = app.state::<App>();
    if s.docked.swap(on, Ordering::SeqCst) == on {
        return;
    }
    *s.docked_at.lock().unwrap() = Some(Instant::now());
    #[cfg(target_os = "macos")]
    {
        let _ = app.set_activation_policy(if on { tauri::ActivationPolicy::Regular } else { tauri::ActivationPolicy::Accessory });
        // Changing it can drop the focus, so a window that's showing takes it back
        let again = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            let w = main_window(&again);
            if w.is_visible().unwrap_or(false) {
                let _ = w.set_focus();
                let page: &tauri::Webview = w.as_ref();
                let _ = page.set_focus();
            }
        });
    }
}

/// The larger view, in front. The page makes itself large first, then asks to be shown.
#[cfg(target_os = "macos")]
fn open_large(app: &AppHandle) {
    let s = app.state::<App>();
    if s.large.load(Ordering::SeqCst) {
        show(app);
    } else {
        s.open_large.store(true, Ordering::SeqCst);
        let _ = app.emit("open-large", ());
    }
}

fn hide(app: &AppHandle) {
    let _ = main_window(app).hide();
    dock(app, false);
    let _ = app.emit("hidden", ());
    save_frame(app);
}

// The larger view's size and place, remembered for next time

/// In points, as macOS counts them
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Frame {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// How wide the small menu is, with its side rail
const SMALL_WIDE: f64 = 384.0;

/// The smallest the larger view can be
const LEAST: (f64, f64) = (620.0, 460.0);

fn note_frame(app: &AppHandle) {
    let state = app.state::<App>();
    if !state.large.load(Ordering::SeqCst) {
        return;
    }
    let w = main_window(app);
    // Full screen and minimised aren't sizes to come back to
    if w.is_fullscreen().unwrap_or(false) || w.is_minimized().unwrap_or(false) {
        return;
    }
    let scale = w.scale_factor().unwrap_or(1.0);
    let (Ok(p), Ok(s)) = (w.outer_position(), w.outer_size()) else { return };
    let (p, s) = (p.to_logical::<f64>(scale), s.to_logical::<f64>(scale));
    // Not while it's still growing from the small menu
    if s.width >= LEAST.0 - 1.0 && s.height >= LEAST.1 - 1.0 {
        *state.frame.lock().unwrap() = Some(Frame { x: p.x, y: p.y, w: s.width, h: s.height });
    }
}

/// Is enough of its top on a screen to grab? A monitor may have been unplugged.
fn on_screen(app: &AppHandle, f: &Frame) -> bool {
    app.available_monitors().unwrap_or_default().iter().any(|m| {
        let (o, s) = (m.position().to_logical::<f64>(m.scale_factor()), m.size().to_logical::<f64>(m.scale_factor()));
        f.x + f.w > o.x + 150.0 && f.x < o.x + s.width - 150.0 && f.y > o.y - 5.0 && f.y < o.y + s.height - 60.0
    })
}

fn frame_file(app: &AppHandle) -> Option<PathBuf> {
    Some(settings_file(app).ok()?.with_file_name("window.json"))
}

/// Write it down if it has changed.
fn save_frame(app: &AppHandle) {
    let state = app.state::<App>();
    let now = *state.frame.lock().unwrap();
    let mut saved = state.saved_frame.lock().unwrap();
    if let (Some(f), Some(file)) = (now.filter(|_| now != *saved), frame_file(app)) {
        if std::fs::write(file, serde_json::to_string(&f).expect("plain numbers")).is_ok() {
            *saved = now;
        }
    }
}

/// Hide, and hand the keyboard back to the app you were using.
fn dismiss(app: &AppHandle) {
    hide(app);
    #[cfg(target_os = "macos")]
    let _ = app.hide();
}

fn toggle(app: &AppHandle) {
    let s = app.state::<App>();
    // Clicking the menu bar takes the focus away just before this runs
    let just_left = s.blurred_at.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_millis(400));
    let w = main_window(app);
    let visible = w.is_visible().unwrap_or(false);
    let in_use = w.is_focused().unwrap_or(false) || just_left;
    if visible && (in_use || !s.large.load(Ordering::SeqCst)) {
        dismiss(app);
    } else if visible || !just_left {
        show(app);
    }
}

/// Under the menu bar icon, kept on the screen.
fn place(app: &AppHandle, w: &WebviewWindow) {
    let Ok(size) = w.outer_size() else { return };
    let (width, height) = (size.width as i32, size.height as i32);
    let icon = app.tray_by_id("main").and_then(|t| t.rect().ok().flatten()).map(|r| {
        let scale = w.scale_factor().unwrap_or(1.0);
        let (p, s) = (r.position.to_physical::<i32>(scale), r.size.to_physical::<i32>(scale));
        (p.x + s.width / 2, p.y + s.height)
    });
    let monitors = app.available_monitors().unwrap_or_default();
    let spot = icon.or_else(|| {
        let p = app.cursor_position().ok()?;
        Some((p.x as i32, p.y as i32))
    });
    let on = |x: i32, y: i32| {
        monitors.iter().find(|m| {
            let (o, s) = (m.position(), m.size());
            (o.x..o.x + s.width as i32).contains(&x) && (o.y..o.y + s.height as i32).contains(&y)
        })
    };
    let Some(m) = spot.and_then(|(x, y)| on(x, y)).or(monitors.first()) else { return };
    let (o, s) = (m.position(), m.size());
    let gap = (6.0 * m.scale_factor()) as i32;
    let (x, y) = match icon {
        Some((x, y)) => (x - width / 2, y + gap),
        None => (o.x + (s.width as i32 - width) / 2, o.y + (s.height as i32 - height) / 5),
    };
    let x = x.min(o.x + s.width as i32 - width - gap).max(o.x + gap);
    let y = y.min(o.y + s.height as i32 - height - gap).max(o.y);
    let _ = w.set_position(PhysicalPosition::new(x, y));
}

const ICON_ON: Image<'_> = tauri::include_image!("icons/tray-on.png");
const ICON_OFF: Image<'_> = tauri::include_image!("icons/tray-off.png");

/// The menu bar icon: its diamond is filled in while the NAS is connected. macOS colours it to suit the menu bar.
fn paint_tray(app: &AppHandle) {
    let state = app.state::<App>();
    let on = state.route.lock().unwrap().is_some();
    let bad = state.trouble.load(Ordering::SeqCst);
    let key = format!("{on}{bad}");
    if std::mem::replace(&mut *state.tray.lock().unwrap(), key.clone()) == key {
        return;
    }
    if let Some(tray) = app.tray_by_id("main") {
        let _ = tray.set_icon(Some(if on { ICON_ON } else { ICON_OFF }));
        let _ = tray.set_icon_as_template(true);
        let _ = tray.set_tooltip(Some(if bad { "Uncrate: there's a problem" } else if on { "Uncrate: connected" } else { "Uncrate" }));
    }
}

/// Note that something went wrong, or has come right, and show it.
fn set_trouble(app: &AppHandle, bad: bool) {
    if app.state::<App>().trouble.swap(bad, Ordering::SeqCst) != bad {
        let _ = app.emit("trouble", bad);
    }
    paint_tray(app);
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Uncrate", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "Settings…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Uncrate", true, None::<&str>)?;
    let line = PredefinedMenuItem::separator(app)?;
    TrayIconBuilder::with_id("main")
        .icon(ICON_OFF)
        .icon_as_template(true)
        .tooltip("Uncrate")
        .menu(&Menu::with_items(app, &[&open, &settings, &line, &quit])?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show(app),
            // The page opens the larger view on Settings, then shows the window
            "settings" => {
                let _ = app.emit("open-settings", ());
            }
            "quit" => {
                save_frame(app);
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                toggle(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

/// Keep the icon right, even if the NAS is connected or lost some other way,
/// and look up its name now and then until it answers.
fn watch_route(app: AppHandle) {
    std::thread::spawn(move || {
        for tick in 0u32.. {
            refresh_route(&app);
            save_frame(&app);
            let known = !app.state::<App>().settings.lock().unwrap().found_name.is_empty();
            if tick == 0 || (!known && tick % 12 == 0) {
                find_name(&app);
            }

            std::thread::sleep(Duration::from_secs(5));
        }
    });
}

/// Keep trying to connect by itself, where that's been asked for. Every two seconds for the first minute
/// and a half, as at login the app is often running before the Wi-Fi is, and every twenty seconds after that.
/// On its own thread, so nothing slower holds it up.
fn watch_auto(app: AppHandle) {
    std::thread::spawn(move || {
        let started = Instant::now();
        loop {
            auto_connect(&app);
            let eager = started.elapsed() < Duration::from_secs(90);
            std::thread::sleep(Duration::from_secs(if eager { 2 } else { 20 }));
        }
    });
}

/// Connect over the LAN or Wi-Fi if that's been asked for in Settings, the NAS is answering and
/// nothing is connected. Quiet when the NAS isn't there. Doesn't try once you've disconnected by hand,
/// until you next connect yourself. After a try that fails it says why, and waits five minutes.
fn auto_connect(app: &AppHandle) {
    let state = app.state::<App>();
    let s = current(&state);
    let note = |text: String| *state.auto_note.lock().unwrap() = text;
    if !s.auto_connect || state.route.lock().unwrap().is_some() {
        note(String::new());
        return;
    }
    if state.auto_paused.load(Ordering::SeqCst) {
        note("Not connecting automatically: you disconnected".into());
        return;
    }
    if state.auto_failed.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_secs(300)) {
        return;
    }
    if !link::answering(&s) {
        note(format!("Waiting for {} to answer", s.name));
        return;
    }
    if state.working.swap(true, Ordering::SeqCst) {
        return;
    }
    let result = link::connect(&s, "lan");
    state.working.store(false, Ordering::SeqCst);
    refresh_route(app);
    match &result {
        Ok(_) => {
            *state.auto_failed.lock().unwrap() = None;
            note(String::new());
        }
        Err(e) => {
            // It answered but wouldn't connect. Say why, and leave it a while before trying again.
            *state.auto_failed.lock().unwrap() = Some(Instant::now());
            note("Connecting automatically failed. Trying again in 5 minutes".into());
            let _ = app.emit("auto-failed", format!("Couldn't connect automatically. {e}"));
        }
    }
    set_trouble(app, result.is_err());
}

/// Ask the NAS its name, and remember it.
fn find_name(app: &AppHandle) {
    let state = app.state::<App>();
    let asked = state.settings.lock().unwrap().clone();
    let Some(name) = discover::name(&asked) else { return };
    let changed = {
        let mut s = state.settings.lock().unwrap();
        // The address may have been changed while we were asking
        if s.lan_host != asked.lan_host || s.found_name == name {
            return;
        }
        s.found_name = name;
        s.clone()
    };
    let _ = store_settings(app, &changed);
    let _ = app.emit("name", changed.filled().name);
}

fn refresh_route(app: &AppHandle) -> Option<&'static str> {
    let state = app.state::<App>();
    let now = link::route(&current(&state));
    let before = std::mem::replace(&mut *state.route.lock().unwrap(), now);
    if before != now {
        let _ = app.emit("route", now);
    }
    paint_tray(app);
    now
}

// ---- commands ------------------------------------------------------------

/// Run slow work away from the interface.
async fn background<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

/// The settings with the blanks worked out.
fn current(state: &State<'_, App>) -> Settings {
    state.settings.lock().unwrap().filled()
}

#[tauri::command]
async fn search(app: AppHandle, state: State<'_, App>, query: find::Query) -> Result<find::Results, String> {
    let s = current(&state);
    // Any older search still running can give up
    find::LATEST.store(query.turn, Ordering::SeqCst);
    // Whichever place answers first is shown straight away, as a "partial" event
    let (handle, turn) = (app.clone(), query.turn);
    let found = background(move || {
        Ok(find::search_with(&s, &query, &|part| {
            let _ = app.emit("partial", serde_json::json!([query.turn, part]));
        }))
    })
    .await?;
    // A search the NAS couldn't answer is a problem worth showing. One that it did answer clears it.
    if !find::stale(turn) && (found.nas.searched || found.nas.error.is_some()) {
        set_trouble(&handle, found.nas.error.is_some());
    }
    Ok(found)
}

/// Change between the small menu and the larger view. `height` fits the small one to its contents.
#[tauri::command]
fn resize(app: AppHandle, state: State<'_, App>, large: bool, height: f64) {
    let w = main_window(&app);
    let was = state.large.swap(large, Ordering::SeqCst);
    if was != large {
        // Out of full screen before it becomes the small menu
        if !large && w.is_fullscreen().unwrap_or(false) {
            let _ = w.set_fullscreen(false);
        }
        chrome(&app, &w, large);
    }
    let _ = w.set_resizable(large);
    let _ = w.set_always_on_top(!large);
    if large {
        if !was {
            let kept = state.frame.lock().unwrap().filter(|f| on_screen(&app, f));
            let (mut width, mut tall) = kept.map_or((1020.0, 700.0), |f| (f.w, f.h));
            if let Ok(Some(m)) = w.current_monitor() {
                let s = m.size().to_logical::<f64>(m.scale_factor());
                // One you've sized yourself can use the whole screen
                let (side, end) = if kept.is_some() { (0.0, 0.0) } else { (24.0, 90.0) };
                width = f64::min(width, s.width - side);
                tall = f64::min(tall, s.height - end);
            }
            let put = move |w: &WebviewWindow| {
                let _ = w.set_size(LogicalSize::new(width, tall));
                match kept {
                    Some(f) => { let _ = w.set_position(LogicalPosition::new(f.x, f.y)); }
                    None => place(w.app_handle(), w),
                }
            };
            put(&w);
            let _ = w.set_min_size(Some(LogicalSize::new(LEAST.0, LEAST.1)));
            // Asked for again a moment later, as a window that has only just
            // become resizable can ignore the first request
            let again = w.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(120));
                let small = again.outer_size().is_ok_and(|s| f64::from(s.width) < (width - 20.0) * again.scale_factor().unwrap_or(1.0));
                if small && again.state::<App>().large.load(Ordering::SeqCst) {
                    put(&again);
                }
            });
        }
    } else {
        let _ = w.set_min_size(None::<LogicalSize<f64>>);
        let _ = w.set_size(LogicalSize::new(SMALL_WIDE, height.clamp(200.0, 900.0)));
        if was {
            place(&app, &w);
        }
    }
    dock(&app, large && w.is_visible().unwrap_or(false));
}

/// Files on the NAS need it to be connected. Files on the Mac don't.
fn can_reach(s: &Settings, paths: &[String]) -> Result<(), String> {
    if paths.iter().any(|p| s.on_nas(p)) && link::route(s).is_none() { Err(format!("Connect {} first", s.name)) } else { Ok(()) }
}

/// Opening hundreds of files by accident would swamp the Mac
const MOST: usize = 25;

fn ready(s: &Settings, paths: &[String], most: usize) -> Result<(), String> {
    if paths.len() > most {
        return Err(format!("That's {} files. Select {most} or fewer to do that.", paths.len()));
    }
    can_reach(s, paths)?;
    paths.iter().try_for_each(|p| exists(p))
}

fn exists(path: &str) -> Result<(), String> {
    let p = PathBuf::from(path);
    match within(Duration::from_secs(5), move || p.symlink_metadata()) {
        Some(Ok(_)) => Ok(()),
        Some(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            Err("That file isn't there any more. It was moved or deleted since it was last indexed.".into())
        }
        Some(Err(e)) if e.kind() == std::io::ErrorKind::PermissionDenied => Err(
            "macOS wouldn't let Uncrate read that. Allow it in System Settings > Privacy & Security > Files and Folders.".into(),
        ),
        Some(Err(e)) => Err(e.to_string()),
        None => Err("The NAS is connected but not responding. Try Repair.".into()),
    }
}

/// The folders macOS is keeping from Uncrate, out of Desktop, Documents and Downloads. Spotlight leaves
/// their files out of its answers without saying so. Looking also makes macOS ask, if it hasn't yet.
#[tauri::command]
async fn blocked() -> Result<Vec<&'static str>, String> {
    background(|| {
        let home = std::env::var("HOME").unwrap_or_default();
        Ok(["Desktop", "Documents", "Downloads"]
            .into_iter()
            .filter(|name| cfg!(target_os = "macos") && matches!(std::fs::read_dir(format!("{home}/{name}")), Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied))
            .collect())
    })
    .await
}

/// Open the part of System Settings where those folders are allowed.
#[tauri::command]
fn privacy() {
    let _ = Command::new(tool("/usr/bin/open")).arg("x-apple.systempreferences:com.apple.preference.security?Privacy_FilesAndFolders").spawn();
}

/// Show in Finder, or open in the default app or the one given.
#[tauri::command]
async fn reveal(app: AppHandle, state: State<'_, App>, paths: Vec<String>, open: bool, with: Option<String>) -> Result<(), String> {
    let s = current(&state);
    background(move || {
        ready(&s, &paths, MOST)?;
        let mut cmd = Command::new(tool("/usr/bin/open"));
        match with {
            _ if !open => { cmd.arg("-R"); }
            Some(a) => { cmd.args(["-a", &a]); }
            None => {}
        }
        let out = cmd.args(&paths).output().map_err(|e| e.to_string())?;
        if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
    })
    .await?;
    if !state.large.load(Ordering::SeqCst) {
        hide(&app);
    }
    Ok(())
}

/// Copy names, paths on this Mac, or paths on Unraid, one to a line.
#[tauri::command]
async fn copy_text(state: State<'_, App>, paths: Vec<String>, what: String) -> Result<(), String> {
    let s = current(&state);
    let lines: Vec<String> = paths
        .into_iter()
        .filter_map(|p| match what.as_str() {
            "name" => p.rsplit('/').next().map(String::from),
            "unraid" => s.unraid_path(&p),
            _ => Some(p),
        })
        .collect();
    background(move || pbcopy(&lines.join("\n"))).await
}

fn pbcopy(text: &str) -> Result<(), String> {
    let mut child = Command::new(tool("/usr/bin/pbcopy"))
        .env("LC_CTYPE", "UTF-8")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Couldn't copy: {e}"))?;
    child.stdin.take().expect("stdin is piped").write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    child.wait().map_err(|e| e.to_string())?;
    Ok(())
}

/// Copy the files themselves, to paste in Finder.
#[tauri::command]
async fn copy_files(app: AppHandle, state: State<'_, App>, paths: Vec<String>) -> Result<(), String> {
    let s = current(&state);
    let paths = background(move || ready(&s, &paths, 1000).map(|_| paths)).await?;
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(system::copy_files(&paths));
    })
    .map_err(|e| e.to_string())?;
    background(move || rx.recv().map_err(|e| e.to_string())?).await
}

/// The menu for choosing columns, from a right-click on the column headings.
/// Each column comes as its id, its name and whether it's showing. The window hears the pick as a "cols" event.
#[tauri::command]
async fn cols_menu(app: AppHandle, state: State<'_, App>, columns: Vec<(String, String, bool)>) -> Result<(), String> {
    let build = || -> tauri::Result<Menu<tauri::Wry>> {
        let menu = Menu::new(&app)?;
        menu.append(&MenuItem::with_id(&app, "cols:auto", "Auto-Size Columns", true, None::<&str>)?)?;
        menu.append(&PredefinedMenuItem::separator(&app)?)?;
        // The name always shows
        menu.append(&CheckMenuItem::with_id(&app, "cols:name", "Name", false, true, None::<&str>)?)?;
        for (id, text, shown) in &columns {
            menu.append(&CheckMenuItem::with_id(&app, format!("cols:{id}"), text, true, *shown, None::<&str>)?)?;
        }
        Ok(menu)
    };
    let menu = build().map_err(|e| e.to_string())?;
    *state.menu.lock().unwrap() = Some(menu.clone());
    state.dragging.store(true, Ordering::SeqCst);
    let shown = main_window(&app).popup_menu(&menu);
    state.dragging.store(false, Ordering::SeqCst);
    shown.map_err(|e| e.to_string())
}

/// The right-click menu. The window hears what was picked as a "menu" event.
#[tauri::command]
async fn file_menu(app: AppHandle, state: State<'_, App>, paths: Vec<String>, is_dir: bool, same: bool, fav: bool) -> Result<(), String> {
    let s = current(&state);
    let Some(first) = paths.first().cloned() else { return Ok(()) };
    let apps = background(move || Ok(system::apps_for(&first, is_dir))).await?;
    let one = paths.len() == 1;
    let nas = paths.iter().all(|p| s.on_nas(p));
    let build = || -> tauri::Result<Menu<tauri::Wry>> {
        let item = |id: &str, text: &str, key: Option<&str>| MenuItem::with_id(&app, format!("file:{id}"), text, true, key);
        let line = || PredefinedMenuItem::separator(&app);
        let many = |a: &str, b: String| if one { a.to_string() } else { b };
        let n = paths.len();
        let with = Submenu::new(&app, "Open With", !apps.is_empty())?;
        for (i, (name, path)) in apps.iter().enumerate() {
            let text = if i == 0 { format!("{name} (default)") } else { name.clone() };
            with.append(&item(&format!("with:{path}"), &text, None)?)?;
            if i == 0 && apps.len() > 1 {
                with.append(&line()?)?;
            }
        }
        let menu = Menu::new(&app)?;
        menu.append(&item("open", &many("Open", format!("Open {n} files")), Some("CmdOrCtrl+Enter"))?)?;
        menu.append(&with)?;
        menu.append(&item("look", "Quick Look", Some("Space"))?)?;
        menu.append(&item("finder", "Show in Finder", Some("Enter"))?)?;
        menu.append(&item("fav", if fav { "Remove from Favourites" } else { "Add to Favourites" }, Some("CmdOrCtrl+D"))?)?;
        menu.append(&line()?)?;
        menu.append(&item("copy", &many(if is_dir { "Copy folder" } else { "Copy file" }, format!("Copy {n} files")), Some("CmdOrCtrl+C"))?)?;
        menu.append(&item("name", if one { "Copy name" } else { "Copy names" }, None)?)?;
        menu.append(&item("path", if one { "Copy Mac path" } else { "Copy Mac paths" }, Some("Alt+CmdOrCtrl+C"))?)?;
        if nas {
            menu.append(&item("unraid", if one { "Copy Unraid path" } else { "Copy Unraid paths" }, None)?)?;
        }
        if one {
            menu.append(&line()?)?;
            menu.append(&item("within", if is_dir { "Browse this folder" } else { "Browse its folder" }, None)?)?;
            menu.append(&item("copies", "Find other copies", None)?)?;
            if same {
                menu.append(&item("compare", "Compare copies", None)?)?;
            }
        }
        Ok(menu)
    };
    let menu = build().map_err(|e| e.to_string())?;
    // Kept, as it has to outlive this command
    *state.menu.lock().unwrap() = Some(menu.clone());
    state.dragging.store(true, Ordering::SeqCst);
    let shown = main_window(&app).popup_menu(&menu);
    state.dragging.store(false, Ordering::SeqCst);
    shown.map_err(|e| e.to_string())
}

/// The menu behind the connection light. The window hears what was picked as a "conn" event.
#[tauri::command]
async fn conn_menu(app: AppHandle, state: State<'_, App>) -> Result<(), String> {
    let s = current(&state);
    let route = *state.route.lock().unwrap();
    let build = || -> tauri::Result<Menu<tauri::Wry>> {
        let item = |id: &str, text: &str| MenuItem::with_id(&app, format!("conn:{id}"), text, true, None::<&str>);
        let how = match route {
            Some("lan") => "LAN or Wi-Fi",
            Some("tb") => "Thunderbolt",
            Some(_) => "another address",
            None => "not connected",
        };
        let menu = Menu::new(&app)?;
        menu.append(&MenuItem::new(&app, format!("{}: {how}", s.name), false, None::<&str>)?)?;
        // Why it hasn't connected by itself, when it's been asked to
        let note = state.auto_note.lock().unwrap().clone();
        if s.auto_connect && route.is_none() && !note.is_empty() {
            menu.append(&MenuItem::new(&app, note, false, None::<&str>)?)?;
        }
        menu.append(&PredefinedMenuItem::separator(&app)?)?;
        menu.append(&if route.is_some() { item("disconnect", "Disconnect")? } else { item("connect", "Connect")? })?;
        if !s.tb_host.is_empty() {
            menu.append(&if route == Some("tb") { item("connect", "Switch to LAN or Wi-Fi")? } else { item("connect-tb", "Switch to Thunderbolt")? })?;
        }
        menu.append(&PredefinedMenuItem::separator(&app)?)?;
        menu.append(&item("check", "Health check")?)?;
        menu.append(&item("speed", "Speed test")?)?;
        menu.append(&item("repair", "Repair connection")?)?;
        menu.append(&PredefinedMenuItem::separator(&app)?)?;
        Ok(menu)
    };
    let menu = build().map_err(|e| e.to_string())?;
    *state.menu.lock().unwrap() = Some(menu.clone());
    state.dragging.store(true, Ordering::SeqCst);
    let shown = main_window(&app).popup_menu(&menu);
    state.dragging.store(false, Ordering::SeqCst);
    shown.map_err(|e| e.to_string())
}

/// Match the frosted window, and macOS's own menus, to the chosen look.
/// Says whether the window is frosted.
#[tauri::command]
fn theme(app: AppHandle, state: State<'_, App>, look: String) -> bool {
    let theme = match look.as_str() {
        "light" => Some(tauri::Theme::Light),
        "dark" | "unraid" => Some(tauri::Theme::Dark),
        _ => None,
    };
    let _ = main_window(&app).set_theme(theme);
    state.glass.load(Ordering::SeqCst)
}

// ---- Quick Look ----------------------------------------------------------

/// How many previews to keep, for when you move through files quickly
const PREVIEWS: usize = 6;

/// What to show for a file. Its bytes come from the preview: address.
#[tauri::command]
async fn preview(state: State<'_, App>, path: String, still: bool) -> Result<serde_json::Value, String> {
    let s = current(&state);
    let (kind, shown, list) = background(move || {
        ready(&s, std::slice::from_ref(&path), 1)?;
        let file = PathBuf::from(&path);
        let probe = file.clone();
        let limit = Duration::from_secs(5);
        let slow = || "That's taking too long to read.".to_string();
        let (is_dir, size) = within(limit, move || std::fs::metadata(probe).map(|m| (m.is_dir(), m.len()))).ok_or_else(slow)?.map_err(|e| e.to_string())?;
        if is_dir {
            let list = within(limit, move || look::inside(&file)).ok_or_else(slow)?.map_err(|e| e.to_string())?;
            return Ok(("folder", None, Some(list)));
        }
        Ok(match look::direct(&path) {
            Some((kind, mime)) if !still && (kind != "image" || size < 40_000_000) => (kind, Some(look::Shown { source: look::Source::File(file), mime }), None),
            _ => match look::picture(&path) {
                Some(p) => ("image", Some(p), None),
                None => ("none", None, None),
            },
        })
    })
    .await?;
    let url = shown.map(|shown| {
        let mut all = state.previews.lock().unwrap();
        let id = all.last().map_or(1, |(id, _)| id + 1);
        all.push((id, shown));
        if all.len() > PREVIEWS {
            all.remove(0);
        }
        format!("preview://localhost/{id}")
    });
    let (items, count) = list.unwrap_or_default();
    Ok(serde_json::json!({ "kind": kind, "url": url, "items": items, "count": count }))
}

/// Answer the window's requests for a preview's bytes.
fn serve(app: &AppHandle, request: Request<Vec<u8>>, reply: UriSchemeResponder) {
    let id = request.uri().path().trim_start_matches('/').parse::<u64>().ok();
    let shown = app.try_state::<App>().and_then(|s| s.previews.lock().unwrap().iter().find(|(i, _)| Some(*i) == id).map(|(_, p)| p.clone()));
    let range = request.headers().get("range").and_then(|r| r.to_str().ok()).map(String::from);
    // Away from the interface, as the NAS can be slow
    std::thread::spawn(move || {
        let part = shown.as_ref().and_then(|p| look::part(p, range.as_deref()).ok());
        let (Some(shown), Some(part)) = (shown, part) else {
            reply.respond(Response::builder().status(404).body(vec![]).expect("plain reply"));
            return;
        };
        let mut r = Response::builder()
            .status(part.status)
            .header("Content-Type", shown.mime)
            .header("Accept-Ranges", "bytes")
            .header("Content-Length", part.body.len());
        if let Some(range) = part.range {
            r = r.header("Content-Range", range);
        }
        reply.respond(r.body(part.body).expect("plain reply"));
    });
}

// ---- scanning the NAS with Diskover ----------------------------------------

/// What a scan would do: which index it would replace, and how much that holds now.
#[tauri::command]
async fn scan_plan(state: State<'_, App>) -> Result<serde_json::Value, String> {
    let s = current(&state);
    background(move || {
        Ok(match nas::newest_index(&s)? {
            Some((index, root)) => serde_json::json!({ "count": nas::count_in(&s, &index)?, "index": index, "root": root }),
            None => serde_json::json!({ "index": null, "count": 0, "root": s.index_root }),
        })
    })
    .await
}

/// The Index page: how big the index is and when it was last brought up to date.
#[tauri::command]
async fn index_info(state: State<'_, App>) -> Result<nas::IndexInfo, String> {
    let s = current(&state);
    background(move || nas::index_info(&s)).await
}

/// Whether Uncrate can get in to the NAS to start and stop scans, and what Diskover is doing.
#[tauri::command]
async fn scan_access(state: State<'_, App>) -> Result<link::Access, String> {
    let s = current(&state);
    background(move || Ok(link::access(&s))).await
}

/// Make Uncrate a key and open Terminal to copy it to the NAS.
#[tauri::command]
async fn scan_setup(state: State<'_, App>) -> Result<(), String> {
    let s = current(&state);
    background(move || link::setup_access(&s)).await
}

#[tauri::command]
async fn scan_stop(state: State<'_, App>) -> Result<(), String> {
    let s = current(&state);
    background(move || link::stop_scan(&s)).await
}

/// Start it. Gives back the name of the Diskover container.
#[tauri::command]
async fn scan_start(state: State<'_, App>, index: Option<String>, root: String) -> Result<String, String> {
    let s = current(&state);
    background(move || link::start_scan(&s, index.as_deref(), &root)).await
}

/// How far it has got: how many files are in so far, and whether Diskover has finished.
#[tauri::command]
async fn scan_status(state: State<'_, App>, index: Option<String>) -> Result<serde_json::Value, String> {
    let s = current(&state);
    background(move || {
        let count = nas::count_in(&s, index.as_deref().unwrap_or(""))?;
        let scans = match nas::scans(&s) {
            Err(e) if e == nas::NO_INDEX => vec![],
            other => other?,
        };
        Ok(serde_json::json!({
            "count": count,
            "running": scans.iter().any(|x| x.running),
            "finished": scans.iter().filter_map(|x| x.finished).max(),
        }))
    })
    .await
}

/// How old the NAS's results are.
#[tauri::command]
async fn scans(state: State<'_, App>) -> Result<Vec<nas::Scan>, String> {
    let s = current(&state);
    if s.es_url.is_empty() {
        return Ok(vec![]);
    }
    background(move || nas::scans(&s)).await
}

/// Folders to leave out of every search. Gives back the tidied list.
#[tauri::command]
fn set_ignore(app: AppHandle, state: State<'_, App>, folders: Vec<String>) -> Result<Vec<String>, String> {
    let mut s = state.settings.lock().unwrap();
    let new = Settings { ignore: folders, ..s.clone() }.cleaned()?;
    store_settings(&app, &new)?;
    *s = new;
    Ok(s.ignore.clone())
}

#[tauri::command]
async fn drag_out(app: AppHandle, state: State<'_, App>, paths: Vec<String>) -> Result<(), String> {
    let (s, p) = (current(&state), paths.clone());
    background(move || can_reach(&s, &p)).await?;
    state.dragging.store(true, Ordering::SeqCst);
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let window = main_window(&handle);
        #[cfg(target_os = "linux")]
        let window = window.gtk_window().expect("gtk window");
        let done = handle.clone();
        let started = drag::start_drag(
            &window,
            drag::DragItem::Files(paths.into_iter().map(PathBuf::from).collect()),
            drag::Image::Raw(include_bytes!("../icons/drag.png").to_vec()),
            move |_, _| finish_drag(&done),
            drag::Options::default(),
        );
        if started.is_err() {
            finish_drag(&handle);
        }
    })
    .map_err(|e| e.to_string())
}

fn finish_drag(app: &AppHandle) {
    let s = app.state::<App>();
    s.dragging.store(false, Ordering::SeqCst);
    if !s.large.load(Ordering::SeqCst) && !main_window(app).is_focused().unwrap_or(true) {
        hide(app);
    }
}

/// Read every copy in full. True if they're all identical.
#[tauri::command]
async fn compare(state: State<'_, App>, paths: Vec<String>) -> Result<bool, String> {
    let s = current(&state);
    background(move || {
        can_reach(&s, &paths)?;
        link::identical(&paths)
    })
    .await
}

#[tauri::command]
fn status(state: State<'_, App>) -> Option<&'static str> {
    *state.route.lock().unwrap()
}

/// Longer jobs: connect, connect-tb, disconnect, repair, speed, check, ssh.
#[tauri::command]
async fn job(app: AppHandle, state: State<'_, App>, name: String) -> Result<serde_json::Value, String> {
    if state.working.swap(true, Ordering::SeqCst) {
        return Err("Still busy with the last job".into());
    }
    let mut s = current(&state);
    // With one shared folder there's nothing to choose
    if s.export.is_empty() && !s.lan_host.is_empty() && matches!(name.as_str(), "connect" | "repair" | "check") {
        let host = s.lan_host.clone();
        let shares = background(move || Ok(discover::shares(&host))).await.ok().flatten().unwrap_or_default();
        if let [only] = shares.as_slice() {
            let mut raw = state.settings.lock().unwrap().clone();
            raw.export = only.clone();
            if let Ok(raw) = raw.cleaned() {
                let _ = store_settings(&app, &raw);
                *state.settings.lock().unwrap() = raw;
                s = current(&state);
            }
        }
    }
    let quiet = matches!(name.as_str(), "check" | "speed" | "ssh");
    let job_name = name.clone();
    let result = background(move || {
        let text = |r: Result<String, String>| r.map(serde_json::Value::from);
        match name.as_str() {
            "connect" => text(link::connect(&s, "lan")),
            "connect-tb" => text(link::connect(&s, "tb")),
            "disconnect" => text(link::disconnect(&s)),
            "repair" => text(link::repair(&s)),
            "speed" => text(link::speed(&s)),
            "ssh" => text(link::ask_nas(&s)),
            "check" => serde_json::to_value(link::check(&s)).map_err(|e| e.to_string()),
            _ => Err("Unknown job".into()),
        }
    })
    .await;
    let handle = app.clone();
    let _ = background(move || Ok(refresh_route(&handle))).await;
    if matches!(job_name.as_str(), "connect" | "connect-tb" | "repair" | "disconnect") {
        set_trouble(&app, result.is_err());
        // Disconnecting by hand means stay disconnected. Connecting by hand lifts that.
        state.auto_paused.store(job_name == "disconnect" && result.is_ok(), Ordering::SeqCst);
        *state.auto_failed.lock().unwrap() = None;
        *state.auto_note.lock().unwrap() = if job_name == "disconnect" && result.is_ok() { "Not connecting automatically: you disconnected".into() } else { String::new() };
    }
    state.working.store(false, Ordering::SeqCst);
    // The password box took the focus, so take it back to show how it went
    if !quiet && main_window(&app).is_visible().unwrap_or(false) {
        let _ = main_window(&app).set_focus();
    }
    result
}

/// Whether the larger view has been asked for, by opening the app or clicking its Dock icon. Asked once.
#[tauri::command]
fn wants_large(state: State<'_, App>) -> bool {
    state.open_large.swap(false, Ordering::SeqCst)
}

/// Folders to offer while a location is being typed in Refine
#[tauri::command]
async fn folder_hints(state: State<'_, App>, text: String, exclude: bool) -> Result<Vec<find::Hint>, String> {
    let s = current(&state);
    background(move || Ok(find::hints(&s, &text, exclude))).await
}

#[tauri::command]
fn show_window(app: AppHandle) {
    show(&app);
}

#[tauri::command]
async fn scan_log(state: State<'_, App>) -> Result<String, String> {
    let s = current(&state);
    background(move || link::scan_log(&s)).await
}

#[tauri::command]
fn hide_window(app: AppHandle) {
    dismiss(&app);
}

#[tauri::command]
fn get_settings(state: State<'_, App>) -> serde_json::Value {
    serde_json::json!({
        "settings": *state.settings.lock().unwrap(),
        "filled": current(&state),
        "shortcut_error": *state.shortcut_error.lock().unwrap(),
        "home": std::env::var("HOME").unwrap_or_default().trim_end_matches('/'),
    })
}

#[tauri::command]
fn save_settings(app: AppHandle, state: State<'_, App>, settings: Settings) -> Result<Settings, String> {
    let mut new = settings.cleaned()?;
    let old = state.settings.lock().unwrap().clone();
    new.found_name = if new.lan_host == old.lan_host { old.found_name.clone() } else { String::new() };
    // Changed in the larger view, not in Settings
    new.ignore = old.ignore.clone();
    let had_error = state.shortcut_error.lock().unwrap().is_some();
    if new.shortcut != old.shortcut || had_error {
        let keys = app.global_shortcut();
        let _ = keys.unregister(old.shortcut.as_str());
        if let Err(e) = keys.register(new.shortcut.as_str()) {
            // Keep the old one working
            let _ = keys.register(old.shortcut.as_str());
            return Err(shortcut_message(&new.shortcut, &e.to_string()));
        }
        *state.shortcut_error.lock().unwrap() = None;
    }
    if new.open_at_login != old.open_at_login {
        let login = app.autolaunch();
        if new.open_at_login { login.enable() } else { login.disable() }
            .map_err(|e| format!("Couldn't change the login setting: {e}"))?;
    }
    store_settings(&app, &new)?;
    let moved = new.lan_host != old.lan_host;
    let turned_on = new.auto_connect && !old.auto_connect;
    *state.settings.lock().unwrap() = new.clone();
    if turned_on {
        state.auto_paused.store(false, Ordering::SeqCst);
        *state.auto_failed.lock().unwrap() = None;
    }
    if moved || turned_on {
        std::thread::spawn(move || {
            if moved {
                find_name(&app);
            }
            if turned_on {
                auto_connect(&app);
            }
        });
    }
    Ok(new)
}

/// Servers on the network, to pick from in Settings.
#[tauri::command]
async fn find_servers() -> Result<Vec<String>, String> {
    background(|| Ok(discover::servers())).await
}

/// Folders a NAS shares, to pick from in Settings.
#[tauri::command]
async fn find_shares(host: String) -> Result<Vec<String>, String> {
    let host = Settings { lan_host: host, ..Default::default() }.cleaned()?.lan_host;
    if host.is_empty() {
        return Err("Fill in the NAS address first.".into());
    }
    background(move || discover::shares(&host).ok_or("The NAS didn't give a list. Check NFS is on in Unraid under Settings > NFS.".into())).await
}

// ---- helpers -------------------------------------------------------------

fn shortcut_message(keys: &str, why: &str) -> String {
    format!("Couldn't use {keys} as the shortcut. Another app may have it, so pick a different one in Settings. ({why})")
}

fn settings_file(app: &AppHandle) -> tauri::Result<PathBuf> {
    Ok(app.path().app_config_dir()?.join("settings.json"))
}

fn load_settings(app: &AppHandle) -> Settings {
    settings_file(app)
        .ok()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str::<Settings>(&t).ok())
        .and_then(|s| s.cleaned().ok())
        .unwrap_or_default()
}

fn store_settings(app: &AppHandle, s: &Settings) -> Result<(), String> {
    let file = settings_file(app).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(file.parent().expect("file has a folder")).map_err(|e| e.to_string())?;
    std::fs::write(&file, serde_json::to_string_pretty(s).expect("settings are plain data"))
        .map_err(|e| format!("Couldn't save settings: {e}"))
}
