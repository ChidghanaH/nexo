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
//      quits).
// No Coucou code is used; the ideas come from our own study notes (vault knowledge-base/entries/coucou.md).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{Manager, PhysicalPosition, PhysicalSize, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

/// The fixed window, in CSS px: the largest island (island_web.WINDOW in the vault).
const WINDOW_W: f64 = 680.0;
const WINDOW_H: f64 = 460.0;
/// The closed island, used until the page reports a size.
const CLOSED: (f64, f64) = (150.0, 38.0);
/// Clicks are taken a little before the cursor reaches the island's edge.
const HIT_MARGIN: f64 = 6.0;

struct Brain(Mutex<Option<Child>>);

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default()
}

fn log(msg: &str) {
    let dir = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(home).join("Nexo");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(dir.join("app.log")) {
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
        Ok(_) => log("app window opened"),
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
                Ok("show") => {
                    let _ = win.show();
                }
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
            let win = WebviewWindowBuilder::new(app, "island", WebviewUrl::External(url))
                .on_document_title_changed(move |_win, title| {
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
            if click_through_on {
                let _ = win.set_ignore_cursor_events(true);
            }
            win.show()?;
            if click_through_on {
                click_through(win.clone(), island);
            }
            let app_page: tauri::Url = app_url(port, token).parse()?;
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
    fn title_gives_the_island_size() {
        assert_eq!(island_size("Nexo|680|210"), (680.0, 210.0));
        assert_eq!(island_size("Nexo"), CLOSED);
        assert_eq!(island_size("Nexo|abc|1"), CLOSED);
        assert_eq!(island_size("Other|680|210"), CLOSED);
        assert_eq!(island_size("Nexo|0|0"), CLOSED);
    }
}
