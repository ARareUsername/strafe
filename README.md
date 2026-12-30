<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="assets/logo-light.svg" />
  <img alt="STRAFE" src="assets/logo-dark.svg" width="320" />
</picture>

**Hardware-style SOCD & key remapping for any keyboard on Windows.**

Zero Electron. Sub-millisecond native hook. **~2.8 MB** background RAM in a single **~906 KB** executable.

[![Latest Release](https://img.shields.io/github/v/release/ARareUsername/strafe?style=flat-square&color=E5B82E)](https://github.com/ARareUsername/strafe/releases/latest)
[![Binary Size](https://img.shields.io/badge/binary-~906%20KB-2b2a29?style=flat-square)](#footprint)
[![Background RAM](https://img.shields.io/badge/RAM-~2.8%20MB-2b2a29?style=flat-square)](#footprint)
[![Windows 10/11](https://img.shields.io/badge/Windows-10%20%2F%2011-2b2a29?style=flat-square)](#download)
[![License: MIT](https://img.shields.io/badge/license-MIT-2b2a29?style=flat-square)](LICENSE)

<br />

[Download](#download) · [What is SOCD?](#what-is-socd) · [Features](#highlights) · [Safety](#competitive-game-safety) · [Build](#building-from-source)

<br />

<img src="assets/hero-wallpaper.png" alt="Strafe main window with live keycap stage and mappings" width="820" />

</div>

---

## What is SOCD?

**SOCD** (*Simultaneous Opposite Cardinal Directions*, often marketed as **Snap Tap** or **Rapid Trigger SOCD**) defines what happens when you press two opposing movement keys at the same time — for example, holding `A` to strafe left and pressing `D` to strafe right before your finger fully lifts off `A`.

On a standard keyboard, both inputs briefly overlap and your character stops or stutters. With **SOCD cleaning** (such as *Opposite / Last-Win*), pressing `D` immediately releases `A` so direction changes are instant — and releasing `D` cleanly resumes `A` if it is still held.

### Why Strafe Exists

Hardware SOCD is usually locked behind expensive Hall-Effect keyboards. **Strafe brings all 6 SOCD modes to any mechanical, membrane, or laptop keyboard** in software — without the ~185 MB RAM footprint of Electron/WebView2 utilities.

Where it helps:
- **Movement & arena games** *(e.g. Overwatch, Quake, platformers)*: crisp direction switches and counter-strafing with no overlap dead-zone on `A↔D` or `W↔S`.
- **Fighting games** *(leverless / hitbox keyboard play)*: clean **Neutral** (`A + D = neutral`) or **Priority** resolution without buying a dedicated leverless controller.
- **Arrow keys & custom binds**: map any two keys, including inverted-T arrow clusters and direct 1:1 remaps.

---

## Footprint

Measured on Windows 11 with the release build (`target/release/strafe.exe`):

| Metric | Strafe (`v0.1.0`) | Typical Electron / WebView2 SOCD App |
| :--- | :--- | :--- |
| **Executable size** | **906 KB** (portable single `.exe`) | ~80–150 MB |
| **Background RAM (tray)** | **2.77 MB** private (`11.75 MB` WS) | ~183–190 MB |
| **Open UI RAM (idle)** | **17.55 MB** private (`33.39 MB` WS) | ~200+ MB |
| **Idle CPU** | **0.000s (0%)** | Low continuous overhead |
| **Runtime dependencies** | None (native Win32 + Direct2D) | Electron / WebView2 / .NET |

---

## Highlights

- **6 SOCD & Remap Modes:** `Opposite` (last-win + repress), `Neutral` (both cancel), `No Repress` (last-win without repress), `First Win`, `Priority A`, and `Remap`.
- **Smart Typing Guard:** Pauses SOCD on Backspace, chat keys (`Enter` / `T` / `Y`), typing bursts, or right-hand keys so overlapping letters never double-trigger while chatting. Resumes on `Enter`, `Esc`, or holding a movement key for `200ms`.
- **Per-Game Profiles:** Automatic foreground `.exe` detection, filtered `+ Add game` picker, `.exe` browser, and manual profile reset.
- **Live Keycap Stage:** Real-time feedback for `W/A/S/D`, inverted-T `↑/←/↓/→` arrows, and custom key pairs showing active vs SOCD-cancelled outputs.
- **Native Glass UI & 4 Themes:** Pure Win32 + Direct2D + DirectWrite with critically-damped 144Hz/240Hz springs, **Wallpaper** dynamic color match, **Dark**, **Light**, and true-black **OLED** themes, Acrylic Glass toggle, `85%–130%` live scale slider, and selectable UI fonts.
- **Zero-Overhead Hook:** Lock-free atomic fast path for unmapped/paused keys, stack-allocated `SendInput` buffers (zero heap allocations per keystroke), `THREAD_PRIORITY_HIGHEST` hook thread, non-blocking background wallpaper decoding, and working-set trim on close to tray.

<br />

<div align="center">
  <img src="assets/settings.png" alt="Strafe Settings with Wallpaper, Dark, Light, and OLED themes" width="760" />
</div>

---

## Competitive Game Safety

Some competitive games restrict or ban SOCD automation. Strafe includes built-in warnings and **auto-pauses SOCD** in restricted titles by default (unless you explicitly enable a dedicated profile for that game).

| Status | Games | Strafe Default |
| :--- | :--- | :--- |
| **Restricted** | Counter-Strike 2, Call of Duty, Escape from Tarkov | Auto-paused with warning badge |
| **Caution** | Valorant, Apex Legends, Fortnite, Overwatch 2 | Warning badge shown; check current rules |
| **Safe** | Single-player, fighting games (check tournament rules), rhythm games | Active |

> Always verify the latest tournament or publisher policy before using input automation in online multiplayer games.

---

## Download

### Option 1: Portable Binary
1. Download `strafe.exe` from the [Latest Release](https://github.com/ARareUsername/strafe/releases/latest).
2. Run it — no installer required.
3. Closing the window (`×`) hides Strafe to the system tray at **~2.8 MB RAM**. Right-click the tray icon to pause/resume or quit.
4. Pass `--minimized` (or enable **Start with Windows** in Settings) to launch straight to tray.

### Option 2: Building from Source

Requires the [Rust toolchain](https://rustup.rs/) on Windows 10/11:

```powershell
git clone https://github.com/ARareUsername/strafe.git
cd strafe
cargo test
cargo build --release
# Output: target\release\strafe.exe
```

---

## Configuration & Stack

- **Config file:** Stored next to the executable as `config.toml` (accessible via **Settings → Open folder**).
- **Global toggle hotkey:** Optional (disabled by default); configure in Settings with an optional quiet audio cue.
- **Tech stack:** Rust · `windows-rs` (`0.58`) · Win32 `WH_KEYBOARD_LL` & `SendInput` · Direct2D / DirectWrite · DWM Acrylic · WIC.

---

## License

[MIT](LICENSE)
