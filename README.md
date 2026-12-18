<div align="center">
  <img src="assets/icon.png" alt="WindowsDSPA icon" width="128" height="128" />
  <h1>WindowsDSPA</h1>
  <p>
    <strong>Seamless, proportional cursor crossing across mixed-resolution Windows monitors.</strong><br />
    A lightweight, native Rust utility — no runtime dependencies, no tray clutter, ~400 KB single executable.
  </p>

  <p>
    <a href="https://github.com/GUHPY/WindowsDSPA/releases/latest">
      <img src="https://img.shields.io/github/v/release/GUHPY/WindowsDSPA?style=flat-square&color=22c55e&label=Download" alt="Latest Release" />
    </a>
    <img src="https://img.shields.io/badge/platform-Windows%2010%20%2F%2011-0078D4?style=flat-square" alt="Windows 10 / 11" />
    <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20Direct2D-18181b?style=flat-square" alt="Built with Rust and Direct2D" />
    <a href="LICENSE">
      <img src="https://img.shields.io/badge/license-MIT-52525b?style=flat-square" alt="MIT License" />
    </a>
  </p>
</div>

---

## Why WindowsDSPA?

When you place two monitors of the **same physical size** (or different sizes) with **different resolutions** side by side — for example, a **27" 1080p** next to a **27" 1440p** — Windows treats the 1080p display as 25% physically smaller than the 1440p display:

```text
  Physical desk (both 27")          What Windows sees (pixels)
  ┌──────────┐┌──────────┐                     ┌──────────────┐
  │          ││          │          ┌─────────┐│  Dead wall ↑ │
  │  27" FHD ││  27" 2K  │   ===>   │ 1080p   ││   1440p      │
  │          ││          │          └─────────┘│  Dead wall ↓ │
  └──────────┘└──────────┘                     └──────────────┘
```

That mismatch causes two constant annoyances:
1. **Invisible walls at the top and bottom edges** of the higher-resolution monitor (especially near the taskbar), trapping the cursor when you try to cross.
2. **Vertical cursor jumps** everywhere along the seam because pixel coordinates don't match physical height.

**WindowsDSPA** solves both with either a **one-click full-edge match (`0–100%`)** or a **two-point visual crosshair calibration**, mapping cursor crossings proportionally across the physical edge in real time.

---

## Features

- **Match full edge (`0–100%`)** — Instant one-click fix for physically matched monitors sitting flush side by side (e.g., 27" 1080p + 27" 1440p).
- **Visual two-point calibration** — Fullscreen Per-Monitor DPI v2 overlays on both screens let you align any two physical heights or vertical offsets in seconds without measuring millimeters.
- **Multi-monitor support (2, 3+ displays)** — Switch between any monitor pair (`Next pair`) or swap direction (`⇄`), calibrating as many seams simultaneously as your desk needs.
- **Gaming-safe cursor hook** — Uses an allocation-free `WH_MOUSE_LL` hook that checks `GetClipCursor` before warping, so fullscreen games and cursor-locked apps are never interrupted.
- **Zero tray clutter & single-instance** — Closing the window while active keeps proportional crossing running silently in the background. Launch `WindowsDSPA.exe` again anytime to bring the window back, or click **Quit** to exit completely.
- **Start with Windows** — Optional clean HKCU Run entry (`--minimized`) to resume silently on login.
- **Native frameless UI** — Built directly with Win32, Direct2D, DirectWrite, and DWM rounded borders — automatically adapts to Windows light and dark themes.

---

## Download & Usage

### Prebuilt Binary

1. Download **`WindowsDSPA.exe`** from the [Latest Release](https://github.com/GUHPY/WindowsDSPA/releases/latest).
2. Run `WindowsDSPA.exe` — no installer or runtime required.
3. Select your monitor pair:
   - Click **Match full edge** if both screens are physically the same height and aligned flush.
   - Or click **Calibrate two points** to visually mark two matching points along the shared border using the fullscreen crosshairs (**Arrow keys / Scroll** to adjust, **Space** to center, **Esc** to cancel).
4. Toggle **Start with Windows** if you want it active automatically on reboot.

### Build from Source

Requires the [Rust toolchain](https://rustup.rs/) (MSVC target on Windows 10/11):

```powershell
git clone https://github.com/GUHPY/WindowsDSPA.git
cd WindowsDSPA
cargo test
cargo build --release
.\target\release\WindowsDSPA.exe
```

You can also inspect active monitors detected via Windows CCD from a terminal (debug build):

```powershell
cargo run -- --list
```

---

## How It Works

| Layer | Implementation |
| --- | --- |
| **Display discovery** | Windows CCD API (`QueryDisplayConfig` + `DisplayConfigGetDeviceInfo`) for friendly monitor names, EDID/device-path hardware keys, mirror detection, and exact physical desktop coordinates |
| **Seam geometry** | Pure affine edge mapping (`t_target = slope * t_ref + intercept`) stored per hardware pair in `%APPDATA%\WindowsDSPA\crossing.json` |
| **Cursor crossing** | Ultra-lightweight `WH_MOUSE_LL` hook with Per-Monitor DPI retry, overshoot preservation, and `GetClipCursor` game protection |
| **UI & Overlays** | Frameless Win32 (`WS_POPUP` + `DWMWCP_ROUND`) rendered with Direct2D & DirectWrite (`DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2`) |

---

## Inspiration & Credits

WindowsDSPA grew out of combining the best ideas from two great open-source tools and a modern desktop design language:

- **[Dispa](https://github.com/MichaelYuhe/Dispa)** by [MichaelYuhe](https://github.com/MichaelYuhe) — The original macOS display alignment app whose visual edge-band and crosshair calibration UX directly inspired this project (and its name).
- **[LittleBigMouse](https://github.com/mgth/LittleBigMouse)** by [mgth](https://github.com/mgth) — Pioneered DPI-aware, physically proportional cursor crossing across mixed-resolution Windows monitors.
- **Parallel Design System** — Inspired the calm, frameless native card layout, typography scale, and light/dark color tokens.

---

## License

Released under the [MIT License](LICENSE).
