// Nexo: our desktop island. One see-through, frameless, always-on-top window at the top centre of the screen.
//
// The brain is the vault's Python server (hub-buddy/scripts/nexo_server.py). This app:
//   1. starts it (no console window) and reads {"port", "token"} from its first output line,
//   2. shows the island page it serves (http://127.0.0.1:<port>/island.html#t=<token>) in a transparent window
//      that keeps one size, so the page can morph the island smoothly (no window resizing),
//   3. lets clicks through everywhere except over the island (the page puts the island's size in its document
//      title, "Nexo|<w>|<h>" in CSS px; Tauri does not copy that to the window title, so we listen for it with
//      on_document_title_changed), checking the cursor about 60 times a second,
//   4. obeys "hide" / "show" / "open_app" / "quit" lines from Python ("open_app" opens the full Nexo window, a normal
//      resizable window on /app.html of the same local server), and quits when Python stops (and stops Python when it
//      quits),
//   5. opens the full window at start and keeps the island out of its way, as the owner chose in Settings
//      (<Nexo home>/settings.json "ui"): the island fades out while the window is open and comes back when it is
//      minimised or closed. One island and one full window at most; a newer change cancels one still fading,
//   6. gives the island real glass: Windows blurs the desktop behind the window (Tauri's own window effect, the
//      system blur-behind), and a window region clips the window, and so the blur, to the island's exact capsule.
//      The page reports its live shape in the title ("Nexo|<w>|<h>|<radius>") every frame while it changes size,
//      so the blur follows the morph. The page is told whether real blur is on (<html data-backdrop="blur">); when
//      it is not (the owner's "Reduce transparency", Windows' own transparency effects switched off, NEXO_NO_GLASS
//      set, or a system without blur) it paints a dense fallback material instead. Nothing fakes the desktop.
// No Coucou code is used; the ideas come from our own study notes (vault knowledge-base/entries/coucou.md).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::window::{Effect, EffectsBuilder};
use tauri::{Manager, PhysicalPosition, PhysicalSize, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

/// The fixed window, in CSS px: the largest island (island_web.WINDOW in the vault).
const WINDOW_W: f64 = 680.0;
const WINDOW_H: f64 = 460.0;
/// The closed island, used until the page reports a size.
const CLOSED: (f64, f64) = (150.0, 38.0);
/// Clicks are taken a little before the cursor reaches the island's edge.
const HIT_MARGIN: f64 = 6.0;
/// The island's distance from the top of the window (island_web.GAP / the page's GAP), CSS px.
const GAP: f64 = 10.0;

struct Brain(Mutex<Option<Child>>);

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default()
}

/// The app's log (%LOCALAPPDATA%\Nexo\app.log): events only, never tokens or message text. Kept small: at 512 KB it
/// moves to app.log.1 (replacing the older one) and a new one starts.
const LOG_MAX: u64 = 512 * 1024;

fn log(msg: &str) {
    let dir = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(home).join("Nexo");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("app.log");
    if std::fs::metadata(&path).map(|m| m.len() > LOG_MAX).unwrap_or(false) {
        let _ = std::fs::rename(&path, dir.join("app.log.1"));
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{:?} {msg}", std::time::SystemTime::now());
    }
}

/// The project Nexo opens on: first argument, else NEXO_PROJECT, else the one nexo_setup.py recorded.
/// None is fine: the brain then opens on the project chosen last time, or Nexo's own home. It watches every
/// registered project either way.
fn project() -> Option<String> {
    if let Some(a) = std::env::args().nth(1) {
        return Some(a);
    }
    if let Ok(p) = std::env::var("NEXO_PROJECT") {
        return Some(p);
    }
    let rec = std::fs::read_to_string(home().join(".claude").join("nexo-installed.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&rec).ok()?;
    v.get("nexo_project")?.as_str().map(String::from)
}

fn vault() -> PathBuf {
    std::env::var_os("NEXO_VAULT").map(PathBuf::from).unwrap_or_else(|| home().join(".claude").join("skills"))
}

/// Nexo's own place (the brain's nexo_paths.home()): NEXO_HOME, else ~/.claude/nexo-home.
fn nexo_home() -> PathBuf {
    std::env::var_os("NEXO_HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
        .unwrap_or_else(|| home().join(".claude").join("nexo-home"))
}

/// The owner's window and island choices (Settings in the Nexo window, saved by the brain under "ui").
#[derive(Clone, Copy, Debug, PartialEq)]
struct Prefs {
    island_enabled: bool,
    auto_hide: bool,
    show_when_minimised: bool,
    animations: bool,
    open_main_on_start: bool,
    /// "Reduce transparency": no desktop blur, the page's dense material instead.
    solid: bool,
    /// "Real desktop blur (experimental)": off unless the owner turns it on, because on some Windows machines the
    /// system blur paints the whole window black (CI's Windows Server does, with transparency effects reported on).
    blur: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { island_enabled: true, auto_hide: true, show_when_minimised: true, animations: true, open_main_on_start: true,
                solid: false, blur: false }
    }
}

/// The choices in a settings.json text; anything missing or unreadable keeps its default.
fn prefs_from(text: &str) -> Prefs {
    let d = Prefs::default();
    let v: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    let b = |k: &str, def: bool| v.get("ui").and_then(|u| u.get(k)).and_then(|x| x.as_bool()).unwrap_or(def);
    Prefs {
        island_enabled: b("island_enabled", d.island_enabled),
        auto_hide: b("island_auto_hide", d.auto_hide),
        show_when_minimised: b("island_show_when_minimised", d.show_when_minimised),
        animations: b("island_animations", d.animations),
        open_main_on_start: b("open_main_on_start", d.open_main_on_start),
        solid: b("island_solid", d.solid),
        blur: b("island_blur", d.blur),
    }
}

/// Read at every change, so a new choice applies the next time the window opens, closes or is minimised.
fn prefs() -> Prefs {
    std::fs::read_to_string(nexo_home().join("settings.json")).map(|t| prefs_from(&t)).unwrap_or_default()
}

/// The full Nexo window, as far as the island cares.
#[derive(Clone, Copy, Debug, PartialEq)]
enum AppWin {
    Shown,
    Minimised,
    Closed,
}

impl AppWin {
    fn word(self) -> &'static str {
        match self {
            AppWin::Shown => "open",
            AppWin::Minimised => "minimised",
            AppWin::Closed => "closed",
        }
    }
}

/// Whether the island should be on screen. Closed window: always (if enabled), so Nexo is never invisible.
fn island_wanted(app: AppWin, p: &Prefs) -> bool {
    if !p.island_enabled {
        return false;
    }
    match app {
        AppWin::Shown => !p.auto_hide,
        AppWin::Minimised => p.show_when_minimised || !p.auto_hide,
        AppWin::Closed => true,
    }
}

/// With the island switched off, closing the full window quits Nexo (nothing would be left on screen).
fn quit_on_close(p: &Prefs) -> bool {
    !p.island_enabled
}

const FADE_MS: u64 = 180;
// The fade runs on the island page's body (the page's own transforms are on #island and inside it).
const FADE_OUT: &str = "window.nexoHide?nexoHide():document.body&&(document.body.style.transition='opacity .18s ease, transform .18s ease',\
document.body.style.opacity='0',document.body.style.transform='translateY(-14px)');";
// One script that always ends visible: start state, a forced layout, then the target. Two separate scripts could run in
// the wrong order while the page loads and leave the island fully transparent (seen as an intermittent CI failure).
const FADE_IN: &str = "(()=>{if(window.nexoShow){nexoShow();}const b=document.body;if(!b)return;b.style.transition='none';b.style.opacity='0';\
b.style.transform='translateY(-14px)';void b.offsetWidth;b.style.transition='opacity .18s ease, transform .18s ease';\
b.style.opacity='1';b.style.transform='none';})()";
const NO_FADE: &str = "window.nexoReset&&nexoReset();document.body&&(document.body.style.transition='none',document.body.style.opacity='1',document.body.style.transform='none');";

/// The island window and its show/hide state. A newer request cancels a hide still fading (generation counter).
#[derive(Clone)]
struct Island {
    win: WebviewWindow,
    gen: Arc<AtomicU64>,
    last: Arc<Mutex<Option<AppWin>>>,
    /// The first show at start is never animated: the page may still be loading.
    shown_once: Arc<std::sync::atomic::AtomicBool>,
}

impl Island {
    fn hide(&self, animate: bool) {
        let g = self.gen.fetch_add(1, Ordering::SeqCst) + 1;
        if !self.win.is_visible().unwrap_or(false) {
            return;
        }
        if !animate {
            let _ = self.win.hide();
            let _ = self.win.eval(NO_FADE);
            return;
        }
        let _ = self.win.eval(FADE_OUT);
        let me = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(FADE_MS + 30));
            if me.gen.load(Ordering::SeqCst) == g {
                let _ = me.win.hide();
                let _ = me.win.eval(NO_FADE); // ready for the next show
            }
        });
    }

    fn show(&self, animate: bool) {
        self.gen.fetch_add(1, Ordering::SeqCst);
        let first = !self.shown_once.swap(true, Ordering::SeqCst);
        let _ = self.win.show();
        let _ = self.win.eval(if animate && !first { FADE_IN } else { NO_FADE });
    }
}

fn app_state(app: &tauri::AppHandle) -> AppWin {
    match app.get_webview_window("app") {
        None => AppWin::Closed,
        Some(w) if w.is_minimized().unwrap_or(false) => AppWin::Minimised,
        Some(w) if w.is_visible().unwrap_or(false) => AppWin::Shown,
        Some(_) => AppWin::Closed,
    }
}

/// Put the island where the owner's choices say, for the window's state. Acts only when that state changed
/// (resizing the window sends many events), unless forced.
fn sync_island(app: &tauri::AppHandle, now: AppWin, force: bool) {
    let Some(island) = app.try_state::<Island>().map(|s| s.inner().clone()) else { return };
    {
        let mut last = island.last.lock().unwrap();
        if !force && *last == Some(now) {
            return;
        }
        *last = Some(now);
    }
    let p = prefs();
    let want = island_wanted(now, &p);
    if want {
        apply_glass(&island.win, &p);
        island.show(p.animations);
    } else {
        island.hide(p.animations);
    }
    log(&format!("island {} (app window {})", if want { "shown" } else { "hidden" }, now.word()));
}

/// Start the Python brain without a console window; pythonw first, then the py launcher.
fn start_brain(script: &PathBuf, project: Option<&str>) -> std::io::Result<Child> {
    let attempts: [(&str, &[&str]); 2] = [("pythonw", &[]), ("pyw", &["-3"])];
    let mut last = None;
    for (exe, pre) in attempts {
        let mut cmd = Command::new(exe);
        cmd.args(pre).arg(script).args(project).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        match cmd.spawn() {
            Ok(child) => return Ok(child),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap())
}

// ---- glass ---------------------------------------------------------------------------------------------------

/// The island's shape from the page title "Nexo|<w>|<h incl. gap>|<radius>" (CSS px). Old pages send no radius: a
/// capsule (half the island's height) is assumed.
fn island_shape(title: &str) -> (f64, f64, f64) {
    let (w, h) = island_size(title);
    let r = title.split('|').nth(3).and_then(|r| r.parse::<f64>().ok()).filter(|r| *r >= 0.0);
    let body = (h - GAP).max(0.0);
    (w, h, r.unwrap_or(body / 2.0).min(body / 2.0).min(w / 2.0))
}

/// The window region for that shape, in the window's physical pixels: (left, top, right, bottom, corner diameter).
/// The island is centred in the fixed window, GAP below its top edge.
fn region_rect(shape: (f64, f64, f64), k: f64) -> (i32, i32, i32, i32, i32) {
    let (w, h, r) = shape;
    let left = ((WINDOW_W - w) / 2.0 * k).floor();
    let right = ((WINDOW_W + w) / 2.0 * k).ceil();
    let top = (GAP * k).floor();
    let bottom = (h * k).ceil().max(top + 1.0);
    (left as i32, top as i32, right as i32, bottom as i32, (2.0 * r * k).round() as i32)
}

/// Should the desktop be blurred behind the island? Only when the owner turned the experimental blur on (or a test
/// does, with NEXO_GLASS), and never when they asked for less transparency, when Windows' own "Transparency effects"
/// are off, or when a test switches it off.
fn glass_wanted(p: &Prefs) -> bool {
    (p.blur || std::env::var_os("NEXO_GLASS").is_some())
        && !p.solid
        && std::env::var_os("NEXO_NO_GLASS").is_none()
        && native::transparency_effects_on()
}

/// Turn the system blur on or off behind the island and tell the page which material to paint.
fn apply_glass(win: &WebviewWindow, p: &Prefs) {
    let on = glass_wanted(p);
    log(&format!("glass: blur {} (asked for {}, reduce transparency {}, Windows transparency effects {}, NEXO_NO_GLASS {})",
                 if on { "on" } else { "off" }, p.blur || std::env::var_os("NEXO_GLASS").is_some(), p.solid, native::transparency_effects_on(),
                 std::env::var_os("NEXO_NO_GLASS").is_some()));
    let r = if on { win.set_effects(EffectsBuilder::new().effect(Effect::Blur).build()) } else { win.set_effects(None) };
    if let Err(e) = r {
        log(&format!("glass: could not {} the blur: {e}", if on { "turn on" } else { "turn off" }));
    }
    let _ = win.eval(backdrop_script(on));
}

fn backdrop_script(on: bool) -> &'static str {
    if on {
        "document.documentElement.dataset.backdrop='blur'"
    } else {
        "document.documentElement.dataset.backdrop='none'"
    }
}

/// Clip the window (its drawing, its clicks and the blur behind it) to the island's shape.
fn clip_to(win: &WebviewWindow, shape: (f64, f64, f64)) {
    let k = win.scale_factor().unwrap_or(1.0);
    native::set_region(win, region_rect(shape, k));
}

#[cfg(windows)]
mod native {
    use std::ffi::c_void;
    use tauri::WebviewWindow;

    #[link(name = "user32")]
    extern "system" {
        fn SetWindowRgn(hwnd: *mut c_void, hrgn: *mut c_void, redraw: i32) -> i32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn CreateRoundRectRgn(x1: i32, y1: i32, x2: i32, y2: i32, w: i32, h: i32) -> *mut c_void;
        fn DeleteObject(h: *mut c_void) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(key: *mut c_void, sub: *const u16, value: *const u16, flags: u32, kind: *mut u32,
                        data: *mut c_void, len: *mut u32) -> i32;
    }

    pub fn set_region(win: &WebviewWindow, (l, t, r, b, d): (i32, i32, i32, i32, i32)) {
        let Ok(hwnd) = win.hwnd() else { return };
        unsafe {
            // +1: a region's right and bottom edges are exclusive
            let rgn = CreateRoundRectRgn(l, t, r + 1, b + 1, d, d);
            if rgn.is_null() {
                return;
            }
            let ok = SetWindowRgn(hwnd.0, rgn, 1) != 0;
            if !ok {
                DeleteObject(rgn); // on success Windows owns the region; on failure it is ours to free
            }
            // the first few, so the log says whether Windows took the shape (a failure is always logged)
            static SEEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if !ok || SEEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 3 {
                super::log(&format!("glass: window region {l},{t}-{r},{b} round {d}: {}", if ok { "set" } else { "REFUSED" }));
            }
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Windows' Settings > Personalization > Colors > "Transparency effects". Unreadable: on (Windows' default).
    pub fn transparency_effects_on() -> bool {
        const HKCU: usize = 0x8000_0001;
        const RRF_RT_REG_DWORD: u32 = 0x10;
        let sub = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        let name = wide("EnableTransparency");
        let (mut v, mut len) = (1u32, 4u32);
        let rc = unsafe {
            RegGetValueW(HKCU as *mut c_void, sub.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(),
                         &mut v as *mut u32 as *mut c_void, &mut len)
        };
        rc != 0 || v != 0
    }
}

#[cfg(not(windows))]
mod native {
    pub fn set_region(_win: &tauri::WebviewWindow, _r: (i32, i32, i32, i32, i32)) {}
    pub fn transparency_effects_on() -> bool {
        true
    }
}

/// "Nexo|680|210" -> (680, 210); anything else -> the closed island.
fn island_size(title: &str) -> (f64, f64) {
    let mut parts = title.split('|');
    if parts.next() != Some("Nexo") {
        return CLOSED;
    }
    match (parts.next().and_then(|w| w.parse().ok()), parts.next().and_then(|h| h.parse().ok())) {
        (Some(w), Some(h)) if w > 0.0 && h > 0.0 => (w, h),
        _ => CLOSED,
    }
}

/// Fix the window at its one size, centred at the top of the main display (real pixels, the display's scale).
fn place(win: &WebviewWindow) {
    let Ok(Some(m)) = win.primary_monitor() else { return };
    let k = m.scale_factor();
    let (w, h) = ((WINDOW_W * k).round() as u32, (WINDOW_H * k).round() as u32);
    let x = m.position().x + (m.size().width as i32 - w as i32) / 2;
    let _ = win.set_size(PhysicalSize::new(w, h));
    let _ = win.set_position(PhysicalPosition::new(x, m.position().y));
}

/// The island's size as the page last reported it (CSS px), shared with the click-through thread.
type IslandSize = Arc<Mutex<(f64, f64)>>;

/// Clicks pass through the window except over the island (+ a small margin).
fn click_through(win: WebviewWindow, island: IslandSize) {
    std::thread::spawn(move || {
        let mut ignoring: Option<bool> = None;
        loop {
            std::thread::sleep(Duration::from_millis(16));
            let (Ok(cur), Ok(pos), Ok(size), Ok(k)) =
                (win.cursor_position(), win.outer_position(), win.outer_size(), win.scale_factor())
            else {
                continue;
            };
            let (iw, ih) = *island.lock().unwrap();
            let (iw, ih, m) = (iw * k, ih * k, HIT_MARGIN * k);
            let left = pos.x as f64 + (size.width as f64 - iw) / 2.0;
            let top = pos.y as f64;
            let inside = cur.x >= left - m && cur.x <= left + iw + m && cur.y >= top - m && cur.y <= top + ih + m;
            if ignoring != Some(!inside) {
                let _ = win.set_ignore_cursor_events(!inside);
                ignoring = Some(!inside);
            }
        }
    });
}

/// The full Nexo window's address: the same local server and token as the island, page /app.html.
fn app_url(port: u64, token: &str) -> String {
    format!("http://127.0.0.1:{port}/app.html#t={token}")
}

/// Show the full Nexo window, opening it the first time (and again after the owner closed it). The island stays.
fn open_app(app: &tauri::AppHandle, url: &tauri::Url) {
    if let Some(w) = app.get_webview_window("app") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        log("app window shown");
        sync_island(app, AppWin::Shown, false);
        return;
    }
    match WebviewWindowBuilder::new(app, "app", WebviewUrl::External(url.clone()))
        .title("Nexo")
        .inner_size(1180.0, 760.0)
        .min_inner_size(900.0, 600.0)
        .resizable(true)
        .decorations(true)
        .center()
        .build()
    {
        Ok(w) => {
            log("app window opened");
            let handle = app.clone();
            let me = w.clone();
            w.on_window_event(move |event| match event {
                // Minimising, restoring and resizing all arrive as Resized; the state decides.
                WindowEvent::Resized(_) | WindowEvent::Focused(true) => {
                    let now = if me.is_minimized().unwrap_or(false) { AppWin::Minimised } else { AppWin::Shown };
                    sync_island(&handle, now, false);
                }
                WindowEvent::CloseRequested { .. } if quit_on_close(&prefs()) => {
                    log("app window closed with the island switched off; Nexo closes");
                    handle.exit(0);
                }
                WindowEvent::Destroyed => sync_island(&handle, AppWin::Closed, false),
                _ => {}
            });
            sync_island(app, AppWin::Shown, false);
        }
        Err(e) => log(&format!("could not open the app window: {e}")),
    }
}

/// Requests from Python, one per line; Python ending means Nexo stops.
fn listen(app: tauri::AppHandle, win: WebviewWindow, lines: std::io::Lines<BufReader<ChildStdout>>, app_page: tauri::Url) {
    std::thread::spawn(move || {
        for line in lines {
            match line.as_deref().map(str::trim) {
                Ok("hide") => {
                    let _ = win.hide();
                }
                Ok("show") => sync_island(&app, app_state(&app), true), // the owner's choices still apply
                Ok("open_app") => open_app(&app, &app_page),
                Ok("quit") => break,
                Ok(_) => {}
                Err(_) => break,
            }
        }
        log("the brain stopped or asked to quit; Nexo closes");
        app.exit(0);
    });
}

fn main() {
    let app = tauri::Builder::default()
        .manage(Brain(Mutex::new(None)))
        .setup(|app| {
            let project = project();
            let script = vault().join("hub-buddy").join("scripts").join("nexo_server.py");
            let mut child = match start_brain(&script, project.as_deref()) {
                Ok(c) => c,
                Err(e) => {
                    log(&format!("could not start Python (pythonw / pyw): {e}"));
                    std::process::exit(3);
                }
            };
            let mut lines = BufReader::new(child.stdout.take().expect("piped")).lines();
            let first = lines.next().and_then(Result::ok).unwrap_or_default();
            let v: serde_json::Value = serde_json::from_str(&first).unwrap_or_default();
            let (Some(port), Some(token)) = (v.get("port").and_then(|p| p.as_u64()), v.get("token").and_then(|t| t.as_str()))
            else {
                log(&format!("the brain did not start: {first}"));
                let _ = child.kill();
                std::process::exit(4);
            };
            // Test switches for the build's visual test (ci/visual-test.ps1); off in normal use.
            let show_early = std::env::var_os("NEXO_SHOW_EARLY").is_some();
            let click_through_on = std::env::var_os("NEXO_NO_CLICK_THROUGH").is_none();
            let url: tauri::Url = format!("http://127.0.0.1:{port}/island.html#t={token}").parse()?;
            let island: IslandSize = Arc::new(Mutex::new(CLOSED));
            let size_from_page = island.clone();
            let told = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let win = WebviewWindowBuilder::new(app, "island", WebviewUrl::External(url))
                .on_document_title_changed(move |win, title| {
                    clip_to(&win, island_shape(&title));
                    if !told.swap(true, Ordering::SeqCst) {
                        let _ = win.eval(backdrop_script(glass_wanted(&prefs()))); // the page has loaded: say which material
                    }
                    let new = island_size(&title);
                    let mut cur = size_from_page.lock().unwrap();
                    if *cur != new {
                        *cur = new;
                        log(&format!("island size {}x{}", new.0, new.1)); // only on a change (open, close, peek)
                    }
                })
                .title("Nexo")
                .inner_size(WINDOW_W, WINDOW_H)
                .resizable(false)
                .decorations(false)
                .transparent(true)
                .shadow(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .focused(false)
                .visible(show_early)
                .build()?;
            place(&win);
            clip_to(&win, island_shape("")); // never a full-window blur, even before the page loads
            apply_glass(&win, &prefs());
            if click_through_on {
                let _ = win.set_ignore_cursor_events(true);
            }
            if click_through_on {
                click_through(win.clone(), island);
            }
            app.manage(Island { win: win.clone(), gen: Arc::new(AtomicU64::new(0)), last: Arc::new(Mutex::new(None)),
                                shown_once: Arc::new(std::sync::atomic::AtomicBool::new(false)) });
            let app_page: tauri::Url = app_url(port, token).parse()?;
            let p = prefs();
            // Nexo is never invisible: with the island off, the full window opens whatever the other choice says.
            if p.open_main_on_start || !p.island_enabled {
                open_app(app.handle(), &app_page);
            } else {
                sync_island(app.handle(), AppWin::Closed, true);
            }
            listen(app.handle().clone(), win, lines, app_page);
            *app.state::<Brain>().0.lock().unwrap() = Some(child);
            log(&format!("Nexo started ({}) on port {port}", project.as_deref().unwrap_or("all projects, last choice")));
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Nexo could not start");
    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            if let Some(mut child) = handle.state::<Brain>().0.lock().unwrap().take() {
                let _ = child.kill(); // closing our end of its input would stop it too; this is quicker
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_window_uses_the_same_server_and_token() {
        assert_eq!(app_url(51234, "abc"), "http://127.0.0.1:51234/app.html#t=abc");
        assert!(app_url(1, "t").parse::<tauri::Url>().is_ok());
    }

    #[test]
    fn choices_are_read_with_safe_defaults() {
        assert_eq!(prefs_from(""), Prefs::default());
        assert_eq!(prefs_from("not json"), Prefs::default());
        assert_eq!(prefs_from(r#"{"ui": {"island_auto_hide": "yes"}}"#), Prefs::default()); // wrong type: default
        let p = prefs_from(r#"{"local": {}, "ui": {"island_enabled": false, "island_animations": false, "open_main_on_start": false}}"#);
        assert!(!p.island_enabled && !p.animations && !p.open_main_on_start && p.auto_hide && p.show_when_minimised);
    }

    #[test]
    fn island_follows_the_window() {
        let d = Prefs::default();
        assert!(!island_wanted(AppWin::Shown, &d)); // default: out of the way while the window is open
        assert!(island_wanted(AppWin::Minimised, &d));
        assert!(island_wanted(AppWin::Closed, &d));
        let stay = Prefs { auto_hide: false, ..d };
        assert!(island_wanted(AppWin::Shown, &stay));
        let not_on_minimise = Prefs { show_when_minimised: false, ..d };
        assert!(!island_wanted(AppWin::Minimised, &not_on_minimise));
        assert!(island_wanted(AppWin::Closed, &not_on_minimise)); // closed: always back, Nexo is never invisible
        let off = Prefs { island_enabled: false, ..d };
        for s in [AppWin::Shown, AppWin::Minimised, AppWin::Closed] {
            assert!(!island_wanted(s, &off));
        }
        assert!(quit_on_close(&off) && !quit_on_close(&d));
    }

    #[test]
    fn fade_scripts_always_end_visible() {
        // Whatever order they run in, the last script that shows the island leaves it fully visible.
        for js in [FADE_IN, NO_FADE] {
            let last_opacity = js.rfind("opacity='").map(|i| &js[i + 9..i + 10]);
            assert_eq!(last_opacity, Some("1"), "{js}");
        }
        assert!(FADE_IN.starts_with("(()=>") && FADE_IN.contains("void b.offsetWidth")); // one script, forced layout
    }

    #[test]
    fn title_gives_the_glass_shape() {
        assert_eq!(island_shape("Nexo|280|74|32"), (280.0, 74.0, 32.0));
        assert_eq!(island_shape("Nexo|380|74"), (380.0, 74.0, 32.0)); // older page: a capsule
        assert_eq!(island_shape("Nexo|620|400|300"), (620.0, 400.0, 195.0)); // never rounder than a capsule
        assert_eq!(island_shape("Nexo|280|74|-3"), (280.0, 74.0, 32.0));
        assert_eq!(island_shape("junk"), (CLOSED.0, CLOSED.1, (CLOSED.1 - GAP) / 2.0));
    }

    #[test]
    fn region_is_centred_below_the_gap_in_real_pixels() {
        assert_eq!(region_rect((280.0, 74.0, 32.0), 1.0), (200, 10, 480, 74, 64));
        assert_eq!(region_rect((280.0, 74.0, 32.0), 1.5), (300, 15, 720, 111, 96));
        let (l, _, r, _, _) = region_rect((281.0, 74.0, 32.0), 1.25); // fractions round outwards: nothing is cut off
        assert!(l as f64 <= (680.0 - 281.0) / 2.0 * 1.25 && r as f64 >= (680.0 + 281.0) / 2.0 * 1.25);
        assert!(region_rect((1.0, 1.0, 0.0), 1.0).3 > region_rect((1.0, 1.0, 0.0), 1.0).1); // never an empty region
    }

    #[test]
    fn reduce_transparency_is_read() {
        assert!(prefs_from(r#"{"ui": {"island_solid": true}}"#).solid);
        assert!(!Prefs::default().solid);
        assert!(!glass_wanted(&Prefs { solid: true, ..Prefs::default() }));
    }

    #[test]
    fn real_blur_is_opt_in() {
        assert!(!Prefs::default().blur);
        assert!(prefs_from(r#"{"ui": {"island_blur": true}}"#).blur);
        assert!(!glass_wanted(&Prefs { blur: true, solid: true, ..Prefs::default() }));
        if std::env::var_os("NEXO_GLASS").is_none() {
            assert!(!glass_wanted(&Prefs::default()));
        }
    }

    #[test]
    fn fades_use_the_page_glass_hooks_when_present() {
        assert!(FADE_OUT.starts_with("window.nexoHide?nexoHide():"));
        assert!(FADE_IN.contains("if(window.nexoShow){nexoShow();}"));
        assert!(NO_FADE.starts_with("window.nexoReset&&nexoReset();"));
    }

    #[test]
    fn title_gives_the_island_size() {
        assert_eq!(island_size("Nexo|680|210"), (680.0, 210.0));
        assert_eq!(island_size("Nexo"), CLOSED);
        assert_eq!(island_size("Nexo|abc|1"), CLOSED);
        assert_eq!(island_size("Other|680|210"), CLOSED);
        assert_eq!(island_size("Nexo|0|0"), CLOSED);
    }
}
