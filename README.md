# Nexo

Our desktop island for Windows: a small black island at the top centre of the screen that watches Claude Code,
answers permission requests and chats, with smooth iOS-like motion in a truly see-through window.

- **This repo:** only the window (Tauri: Rust + Microsoft WebView2). It starts Nexo's brain from the skills vault
  (`%USERPROFILE%\.claude\skills\hub-buddy\scripts\nexo_server.py <project>`) and shows the island page it serves.
  Updating the vault (`git pull`) updates the island page without a new app build.
- **Two windows:** the island (always on top, see-through) and the full Nexo window (a normal resizable window): the
  island's expand button asks the brain for `open_app`, and the app opens `/app.html` of the same local server.
- **Builds:** package checks on Linux, the app build and a see-through screenshot test on Windows; pull requests
  build only with the label `build` (or Actions -> build -> Run workflow).
- **Built on GitHub Actions only**, after `cargo audit`, the licence check and tests. Every build of `main` is a
  release with the installer: `gh release download --repo ChidghanaH/nexo --pattern "*.exe"`.
  No admin rights needed to install.
- **Security:** every package pinned in `src-tauri/Cargo.lock`; owner-approved exception and conditions in the
  vault, `security-audits/tauri-decision-2026-11-26.md`. No code from Coucou; only our own study notes.
- **Logs:** `%LOCALAPPDATA%\Nexo\app.log` (this app) and `<project>\.hub\nexo-edge.log` (the brain).

Project folder (optional): the first argument, else `NEXO_PROJECT`, else the one `nexo_setup.py install` recorded.
Without one, Nexo opens on the project chosen last time, or its own home; it watches every registered project.
