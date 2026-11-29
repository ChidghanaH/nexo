# Nexo architecture

Status words: **BUILT** (code exists and its tests pass), **VERIFIED** (run on the owner's Windows laptop),
**PLANNED**. Nothing is called done without tests; nothing is called verified without a Windows run.

## Three parts

```
┌──────────────────────────── nexo (this repo) ───────────────────────────┐
│ Tauri (Rust) window: one see-through, frameless, always-on-top       │
│ window at the top centre; clicks pass through except over the island │
│ (size read from the page title "Nexo|w|h"); hide/show/quit from the  │
│ brain; quits when the brain stops and stops the brain when it quits. │
└───────────────┬───────────────────────────────▲──────────────────────┘
   starts, reads│ {"port","token"} + commands    │ island page over HTTP
                ▼                               │ (127.0.0.1, secret token)
┌──────────── skills vault: hub-buddy/scripts/nexo_server.py ───────────┐
│ The brain: local server (random port, token, Host check) and the     │
│ island API (snapshot, chat, jobs, projects, privacy, permissions,    │
│ helpers, connections, gaming). Serves hub-buddy/web/island.html.      │
└───────────────┬──────────────────────────────────────────────────────┘
                │ files only (.hub/ per project, never in Git)
                ▼
┌──────────── skills vault: ai-hub/ (hub, router, manager, memory) ────┐
│ Modes, usage budgets, privacy, routing to Claude / Gemini / by hand, │
│ jobs, memory. Claude Code hooks write activity and permission        │
│ requests into .hub/.                                                  │
└──────────────────────────────────────────────────────────────────────┘
```

Why this split: the window is the only part that needs Rust (a transparent web view; Edge app mode could not do it,
see the vault's lessons of 2026-11-26). Everything else stays in Python, where it is tested, and updates with
`git pull` in the vault, without rebuilding the app.

## Security boundaries
- The server listens on 127.0.0.1 only; every API call needs the token; the Host header is checked.
- The app adds no network access of its own; the brain reaches only the services the owner configured.
- Permission requests: one click, one request; nothing is approved without a click; no "always allow" rules.
- Dependencies: every Rust package pinned in `src-tauri/Cargo.lock`; `cargo audit` before every build; builds only
  on GitHub Actions (owner-approved exception: vault `security-audits/tauri-decision-2026-11-26.md`).

## Files
| Path | Role |
|---|---|
| `src-tauri/src/main.rs` | the window, click-through, brain lifetime |
| `src-tauri/tauri.conf.json` | app id, installer (NSIS, current user) |
| `.github/workflows/build.yml` | audit, test, build, upload the installer |
| vault `hub-buddy/scripts/nexo_server.py` | the brain for this app |
| vault `hub-buddy/web/island.html`, `mascot.js` | the island page and the Nexo mascot |

## Logs
`%LOCALAPPDATA%\Nexo\app.log` (window) and `<project>\.hub\nexo-edge.log` (brain).
