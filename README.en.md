# ChronoShot · Scheduled Screenshots (Native Rust Edition)

[简体中文](README.md) | **English**

> Automatically capture the full screen and save it as PNG at a fixed interval in seconds or minutes. **Pure Rust + Win32 native implementation, no runtime dependencies**: a single EXE of about **443 KB** opens with a double-click and uses about 45 MB of memory. Only this edition is maintained in this repository.

**Current version: v1.1** (2026-12-27) · See [CHANGELOG.md](CHANGELOG.md) for changes

## Download

Get the latest version from [GitHub Releases](https://github.com/Sanye223/ChronoShot/releases/latest): download `ChronoShot-v1.1-win64.zip` (contains the EXE and documentation) or the standalone `ChronoShot-v1.1-win64.exe`.

![Interface preview](ChronoShot-rs/assets/preview.png)

## Features

- **Timed screenshots in seconds / minutes**: seconds 1–86400 (24 hours), minutes 1–10080 (7 days); supports `− / +` stepper, direct input and presets of 10 s / 30 s / 1 min / 5 min / 15 min.
- **Auto-stop timer**: a new toggle; when enabled, set 1–720 hours or 1–43200 minutes (up to 30 days), with `− / +` stepper, direct input and an hours / minutes unit switch. Stops automatically at the set time and reports how many screenshots were saved; while running, the card shows a live time-left countdown in `HH:MM:SS`.
- **Capture immediately on start**: clicking “Start scheduled capture” saves the first screenshot right away, then repeats at the interval. The window is automatically moved to the system tray by default and hidden momentarily during a capture so it never captures itself.
- **Capture now**: take an extra screenshot at any time; `Ctrl + Shift + S` works while the window is active. A manual capture also hides and restores the window briefly without interrupting a running schedule.
- **Game-friendly**: screen capture, PNG encoding and thumbnails all run on a background thread below normal priority (BELOW_NORMAL); the UI thread never blocks, and PNG uses a fast compression setting. Measured single-capture CPU dropped from about 0.2 s to about 0.05 s of single-core time; average single-core usage at a 30-second interval is about 0.14%.
- **Input and validation**: interval controls (input / stepper / presets / unit / toggle / browse) and the auto-stop toggle and duration controls are locked while running. Invalid input (empty / 0) disables the primary button and shows a hint; choosing a preset or `+` recovers. An empty / 0 auto-stop duration also disables the primary button and shows the valid range in the top-right of the card.
- **Recent screenshot card**: shows a thumbnail, filename, time, resolution and size; click to open the original image.
- **Hover tooltips**: after resting on a control for about 0.55 seconds, a dark tooltip appears below it (it flips above if there is not enough room and stays inside the window):
  - Primary button: “Captures the first screenshot immediately after start, then repeats at the interval”
  - “Capture now”: “Takes a screenshot of the whole screen right now (Ctrl+Shift+S)”
  - Close / minimize: “Close” / “Minimize to tray”
  - Save-location path: shows the full path
  - Recent screenshot card (when a screenshot exists): “Click to view this screenshot”
  - Hides immediately on mouse leave, click, key press, window focus loss, or while the window is hidden for a capture.
- **System tray**:
  - Dynamic icon (grey dot when idle / green dot when running); re-adds the icon after TaskbarCreated and shows balloon notifications;
  - **Custom-drawn dark right-click menu** (no native light system menu): background `#161C27`, thin border, rounded corners, hover row highlighted with `#232C3B`, separators; items are “Show main window / Capture now / Start·stop scheduled capture / Open screenshot folder / Quit”;
  - Opens at the cursor; flips toward the top-left and is clamped to the work area when the bottom-right corner has no room; supports hover-click, `↑ ↓` navigation, `Enter` to confirm, `Esc` or clicking outside / focus loss to close.
- **Window appearance**: borderless card as the whole window, with **true 24 DIP antialiased rounded corners** (layered window with per-pixel alpha, desktop shows through outside the corners); drag the title bar to move. When idle, `×` quits and `—` minimizes to tray; while running, `× / —` only minimize to tray and explain that the task is still running in the background.
- **Single instance**: launching the program again while it is running brings the background window to the front and exits.
- **Output and protection**: PNG naming `截屏_YYYYMMDD_HHMMSS.png` (Screenshot_YYYYMMDD_HHMMSS.png), with `_2` etc. added for repeats within the same second; multiple monitors are stitched into one virtual-desktop image at physical pixels; all-black frames from a locked / asleep screen are skipped and retried next interval; save failures show a hint and are retried continuously.
- **Config persistence**: interval, unit, save location, tray option, and auto-stop toggle / value / unit (`auto_stop_enabled`, `auto_stop_value`, `auto_stop_unit`) are debounced and saved to `%APPDATA%\SnapTimer\SnapTimer.ini` (the internal config directory keeps its old name so upgrades keep settings; values follow QSettings escaping for `\` and quotes and stay compatible with older config files).

## Usage

1. Double-click `ChronoShot.exe`.
2. Set the screenshot interval (number + seconds/minutes, or click a preset).
3. Confirm the save location (default `图片\定时截屏`, i.e. `Pictures\定时截屏`; click “Change” to choose any folder).
4. Click “Start scheduled capture” → the first screenshot is taken immediately and the window goes to the bottom-right tray (on Windows 11 the icon may be under `^`; double-click the EXE again or click the tray icon to bring the window back).
5. Optional: turn on “Auto-stop timer”, set a duration and pick “hours” or “minutes”; it stops at the configured time and reports how many screenshots were saved.
6. Stop: reopen the window and click “Stop scheduled capture”, or use the tray right-click menu.

## Tech Stack

| Layer | Implementation |
| --- | --- |
| Language | Rust 1.99 (edition 2021; release: `opt-level="s"` + LTO + strip) |
| UI rendering | **Direct2D + DirectWrite** custom-drawn controls (`ID2D1DCRenderTarget` + DirectWrite text), no third-party UI framework |
| Window rounded corners | `WS_EX_LAYERED` layered window + `UpdateLayeredWindow`: draw to 32bpp DIB, apply a 24 DIP rounded alpha mask with per-pixel antialiasing |
| Capture engine | Win32 GDI: `BitBlt(SRCCOPY\|CAPTUREBLT)` captures the virtual desktop (multi-monitor merged), BGRA at physical pixels |
| Capture thread | Dedicated background thread (`THREAD_PRIORITY_BELOW_NORMAL`), `mpsc` channel + `PostMessage(WM_CAPTURE_DONE)` back to the UI thread |
| PNG encoding | `png` crate (pure Rust): `DeflateCompression::Level(1)` + `Filter::Up` fast setting |
| Scheduling | `SetTimer` + monotonic `Instant`, aligned to planned times to avoid drift |
| Tray | `Shell_NotifyIconW` + custom-drawn `WS_POPUP` dark menu window (Direct2D) |
| Dialogs | `IFileOpenDialog` (`FOS_PICKFOLDERS` modern folder picker), `ShellExecuteW` to open folders/images |
| Single instance | Named mutex + `FindWindowW` + `PostMessageW(WM_APP_SHOW)` to bring the window back |
| Icon | Runtime 4× supersampled software-rasterized logo → `CreateIconIndirect` produces window / tray `HICON` |
| Resources | `build.rs` invokes Windows SDK `rc.exe` to embed icon, manifest and version info |

## Source layout

```
ChronoShot.exe               # final build (~443 KB)
ChronoShot-rs/
├── Cargo.toml / Cargo.lock  # only two direct deps: windows 0.57, png 0.18
├── build.rs                 # invokes rc.exe to embed icon, DPI manifest and version info
├── assets/
│   ├── app.rc               # icon (ID 1), manifest (24/1), version info (16/1)
│   ├── app.manifest         # PerMonitorV2 DPI awareness, Win10/11 compatibility
│   ├── icon.ico             # multi-size icon
│   └── preview.png          # preview at the top of this file
└── src/
    ├── main.rs              # entry: COM, single-instance mutex, layered window creation, message loop, preview mode
    ├── app.rs               # app state machine: input editing, scheduling (incl. auto-stop countdown), capture flow, hover tooltip, rounded fallback canvas, tray
    ├── ui.rs                # logical layout (hit testing) and all UI drawing (incl. tooltip bubble, auto-stop card)
    ├── menu.rs              # custom dark tray context-menu window (hover / keyboard / focus-loss close / edge flipping)
    ├── gfx.rs               # Direct2D DC render target + DirectWrite text wrappers, rounded-corner clipped bitmap
    ├── capture.rs           # GDI BitBlt full-screen capture, thumbnails, duplicate-safe names and PNG saving
    ├── icons.rs             # software-rasterized logo; builds tray / window HICONs
    ├── platform.rs          # tray icon and notifications, folder dialog, clipboard, Shell open, time
    └── config.rs            # QSettings-compatible INI read/write (incl. auto-stop duration/unit) + unit tests
```

## Implementation notes

- **Auto-stop timer**: `start_timer` computes `auto_stop_at = Instant::now() + duration` from `auto_stop_value` / `auto_stop_unit`. `on_tick` checks the deadline first; when it has passed and no capture is in flight it calls `stop_timer_auto` (tray notification if the window is quiet, Toast with the count if visible), then checks the next `next_due`, so no new capture is scheduled after the deadline. The running card uses the same deadline for its time-left countdown.
- **Low-priority background capture**: `request_capture` first hides this window on the UI thread and waits 210 ms for desktop composition to settle, then `start_capture_worker` spawns a thread named `chronoshot-capture` that does `capture_screen` → `save_screenshot` → `make_thumbnail`. The first thing the thread does is `SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL)`; when done it sends the result over `mpsc` and `PostMessageW(WM_CAPTURE_DONE)`, and the UI thread handles `on_capture_done` to update the latest screenshot, Toast/tray notification and restore the window. If a capture competes with a foreground game for the same core, the below-normal priority lets the scheduler prefer the game thread.
- **Faster PNG encoding**: the default `Balanced + Adaptive` filtering evaluates 5 filters per row and then runs 6 deflate levels — the bulk of capture CPU. Switching to fixed `Filter::Up` + `flate2 Level(1)` cut encoding time to about 1/10 (synthetic 1440p: 576 ms → 51 ms), at the cost of about 2× PNG size (0.67 MB → 1.36 MB for this machine's desktop) and a CPU peak window shrunk from ~0.4 s to under ~0.2 s.
- **Layered-window rounded corners**: the window is created with `WS_EX_LAYERED`. Each repaint draws Direct2D output onto an in-memory DIB (32bpp top-down), computes per-pixel coverage for the four corners with `radius = 24 DIP × scale` as a premultiplied alpha mask, then submits via `UpdateLayeredWindow`. The rounded corners therefore exactly match the 24px stroked arcs in the UI, with antialiased edges and the desktop visible outside. Layered windows don't receive `WM_PAINT`, so `invalidate()` triggers off-screen rendering directly; rendering is skipped while hidden in the tray and caught up when shown again.
- **Custom tray menu**: `menu.rs` maintains an independent `WS_POPUP` top-level window (`WS_EX_TOOLWINDOW | WS_EX_TOPMOST`, DWM rounded corners + shadow) whose own window procedure handles drawing, mouse hover, keyboard and focus-loss close. Choosing an item posts the command asynchronously back to the main window via `PostMessageW(WM_MENU_CMD)` without blocking the message loop. Its position is computed from the cursor and flipped/clamped within the work area.
- **Hover tooltips**: `App.tip` records text, the anchor control rect, show time and visibility; `WM_MOUSEMOVE` switches the target (resetting the 550ms timer), `TIMER_TICK` makes it visible when due, and `ui::draw_tooltip` draws last, above all controls and Toast.
- **DC render target**: `ID2D1DCRenderTarget` is bound to a target DC instead of a DXGI swap chain, so it stays reliably visible over Remote Desktop, VMs and GDI screen capture.
- **Tray icon**: no external resource file needed; at runtime a 4× supersampled distance-field rasterizer draws a 64-grid logo, and `CreateDIBSection + CreateIconIndirect` turn it into an `HICON`.
- **Config compatibility**: a written `folder=` value escapes `\` as `\\` and quotes paths containing `; , #` or leading/trailing spaces, matching QSettings rules.

## Build

Environment: Rust stable (MSVC toolchain, 1.99.1 on this machine) + Windows SDK `rc.exe` (`build.rs` automatically finds it under `Windows Kits\10\bin\*\x64\`, or set the `RC_EXE` environment variable).

```powershell
cd ChronoShot-rs
cargo test --offline
cargo build --release --offline
# output: target\release\chronoshot-rs.exe (can be renamed)
```

## Verification notes (local 2560×1440 @125%, single monitor)

- `cargo test --offline`: all 4 tests pass (INI escape round-trip, QSettings encoding read, time/interval/size formatting, auto-stop config round-trip); release build has 0 warnings.
- Resource usage measured (local 2560×1440, i5-13490F 16 threads, captures on a low-priority background thread):
  - startup to window ready 23–33 ms; idle working set 49.2 MB / private commit 32.8 MB / CPU 0.00%;
  - one shot every 2 s (9 shots in 16 s): per-shot CPU ≈ 50–57 ms single-core time, average single-core 2.83% (≈0.18% across 16 threads); working set 61.7 MB ↔ peak 88.8 MB during capture, private commit 33.2 MB ↔ 60.4 MB; thread priority sampled at -1 (BELOW_NORMAL);
  - one shot every 30 s (2 shots in 33 s): 47 ms total CPU, average single-core 0.14% (≈0.01% machine-wide); peak working set 82 MB;
  - versus before the speed-up: single-shot CPU 188–215 ms → ~50 ms (~4×), 2-second-interval average single-core 12.1% → 2.83% (~4.3×); average PNG size 667 KB → 1359 KB.
- Smoke regression after the async capture rework: after starting, the window hides to tray and produces 3 valid, decodable 2560×1440 PNGs within 5 s; a second instance exits and brings the window back; stopping stops further captures; manual “Capture now” adds one valid PNG; idle `×` exits cleanly.
- Tooltips (real mouse movement + sampled pixels):
  - hovering “Start scheduled capture”: no bubble at 0.25 s (pixels match the background); a `#1D2532` bubble appears at 0.55 s and disappears immediately on mouse leave;
  - “Capture now”, close, minimize, save path (full path) and the recent screenshot card all show the right text when a screenshot exists; the empty recent card shows no tooltip;
  - clicking a button, pressing a key, or window focus loss hides the tooltip immediately.
- Custom tray menu (real `WM_TRAY` right-click message + screenshot + click):
  - menu opens at the cursor, physical size 188×223 (logical 150×178 = 6+4×31+11+31+6), dark background, hover highlight `#232C3B`;
  - flips toward the top-left and clamps to the work area when top-right / bottom-right space is insufficient;
  - clicking “Capture now” closes the menu and creates a new screenshot; “Start / Stop scheduled capture” toggles and controls capture correctly; “Quit” destroys the window and exits the process;
  - `↓ + Enter` on “Show main window” brings a hidden window back; `Esc` and clicking outside close the menu.
- Layered window and basic regression:
  - magnified corner check: all four corners are smooth 24 DIP antialiased arcs matching the stroke, with the desktop visible outside the rounded area;
  - dragging the title bar moves the window in sync with the mouse (+60,+30), and content stays fully drawn;
  - after clicking start, the window hides to tray and produces continuous 2560×1440 PNGs every 2 s (~0.8–1.1 MB each); a second instance exits and restores the hidden window with normal (non-black) content;
  - stopping stops capture; typing `15` in the input shows 00:15; idle `×` cleanly exits the process.
- Auto-stop timer (new): all 4 `cargo test --offline` tests pass; UI-tested toggle, hours ↔ minutes unit switching, `− / +` stepper, direct input, and invalid `0` disabling the primary button with a red hint; an actual “1 minute + 10 s interval” run stopped at the deadline after 6 screenshots and produced no more; a 3-second scaled run verified that the deadline notice “3 screenshots in total” matched the number saved.
- **Not covered on real hardware**: multi-monitor / mixed-DPI capture stitching and cross-monitor window scaling are implemented using virtual-desktop physical pixels / `WM_DPICHANGED`, but the test machine has only one monitor; tray balloon visuals depend on system notification settings and were not included in automatic screenshot comparisons.

## License

[MIT](LICENSE) © 2026 Sanye223
