# Bloom Native

A lightweight, 100% native Rust Dynamic Island notch and desktop widget suite for Windows — built directly on Win32, Direct2D 1.1, DirectWrite, and DirectComposition (**zero Tauri / zero WebView2**).

## Highlights

- **Ultra-lightweight footprint:** ~3.9 MB release binary, ~15–40 MB RAM, and **near-0% idle CPU/GPU** (blocking `GetMessageW` event loop; `DwmFlush()` runs only during spring animations or active audio playback).
- **Low-power GPU selection:** Explicitly selects the integrated / minimum-power DXGI adapter (`DXGI_GPU_PREFERENCE_MINIMUM_POWER`) and shares a single D3D11/D2D/DComp device across the notch, Settings window, edge HUDs, and desktop widgets.
- **Dynamic Island Notch:**
  - Exact concave-flare silhouette with specular rim highlight and damped spring physics.
  - **Smart / Fixed / Peek** visibility modes with dwell delay, top-edge grace timer, and event reveals.
  - **Streamlined menu navigation:** Opens on Calendar by default, seamless left↔right wrap-around cycling, widened `<` / `>` top chevrons with hover pills, clickable bottom panel dots, and keyboard support (`Left` / `Right` / `Esc`).
  - **Panels:** Calendar + Pomodoro timer (with `Today` pill & midnight rollover), Command Center (Wi-Fi & Bluetooth sub-panels with scanning & inline password input, Volume/Brightness sliders, quick actions), System Monitor, Connected Devices, and Media Player (album art, ambient glow, seek bar, idle-safe 5-band WASAPI visualizer).
  - **Hover-expanded status widgets:** Live Weather (Open-Meteo + IP auto-location + city search + Lucide weather icons), Battery (green/red fill + charging bolt), CPU, RAM, Disk, and Net — customizable left/right slots via Settings.
- **Edge Overlays & Desktop Polish:**
  - Concave **Volume** & **Brightness** edge HUD overlays with spring sliders, mute toggle, `%` flash, rotating sun icon, and edge-hover reveal.
  - **Desktop-only Rounded Screen Corners** (`38×38` DIP, 4×4 supersampled anti-aliasing) that sit strictly behind apps and hide on overlap/fullscreen.
  - **Resizable Desktop Calendar Widget:** Notch-styled monthly calendar that stays strictly on the desktop wallpaper, with bottom-right drag-to-resize grip, size presets (`Small` / `Medium` / `Large`), independent opacity slider, lock toggle, and right-click menu.
- **Native Settings window** with live theme sync (Dark / Light / Adaptive / Custom), `%APPDATA%\bloom\settings.json` persistence, and **Run on startup** enabled by default.

## Project Structure

```text
src/
├── main.rs            # Single-instance entry point
├── lib.rs             # Crate module exports
├── core/              # Background workers, settings.json sync, spring math, weather client
├── platform/          # Reusable Windows integrations (WASAPI, WMI, Wi-Fi, BT, USB, Jack, Battery)
├── render/            # Shared low-power Direct2D/DComp renderer & Lucide vector icons
└── ui/                # Island notch, Settings window, Edge HUDs, Rounded Corners, Desktop Widgets
assets/
└── icons/             # Application icons
```

## Build & Run (Windows)

### Prerequisites

- **Windows 10 or Windows 11**
- **Visual Studio Build Tools** with the **"Desktop development with C++"** workload (MSVC toolchain + Windows SDK)
- **Rust** via [rustup](https://rustup.rs/) (`1.95.0` is pinned in `rust-toolchain.toml` and will be installed automatically by `rustup`)

### Clone & Build

```powershell
git clone https://github.com/RohanJha01/bloom-native.git
cd bloom-native
cargo build --release
```

Run the compiled binary:

```powershell
.\target\release\bloom.exe
```

### Verification Checks

```powershell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --lib
```

### Configuration

Settings are stored at `%APPDATA%\bloom\settings.json` as a flat JSON object of `bloom-`-prefixed keys. Changes made in the native Settings window or directly in the JSON file sync live.

## AI Agent Alerts (Antigravity, Claude Code, Codex, OpenCode)

Bloom Native runs a tiny zero-dependency localhost hook server on **`http://127.0.0.1:47832/agent`** (completely idle when unused). It accepts:

- **Antigravity (AGY)** raw lifecycle hooks (`integrations/agy-hooks.json` → place in `~/.gemini/config/hooks.json` or `.agents/hooks.json`)
- **Claude Code** raw hooks (`integrations/claude-hooks.json` → merge into `~/.claude/settings.json`)
- **Custom / Codex / OpenCode** JSON payloads (or `integrations/bloom-agent.ps1`):

```json
{ "agent": "codex", "state": "thinking", "title": "my-repo", "message": "Planning changes…" }
```

Valid states: `thinking`, `working`, `waiting`, `done`, `error`, `idle`. You can preview live animations anytime from **Settings → Notch → Agent Alerts → Test AGY / Test Claude**.

## Credits & License

This project is a **100% native Rust rewrite** inspired by the original **[Bloom](https://github.com/little-systems/bloom)** ([bloom.sehaz.space](https://bloom.sehaz.space)) by **sehaz** (`SehajveerSingh2005`).

- UI/UX design, Dynamic Island aesthetics, settings schema conventions, and core Windows platform modules (`src/platform/*` — battery, Bluetooth, buds, audio jack, system metrics, USB, Wi-Fi, and types) are credited to and adapted from the original **Bloom** repository.
- Weather icons follow the [Lucide](https://lucide.dev/) icon paths.

Licensed under **GPL-3.0-only** — see [LICENSE](LICENSE).
