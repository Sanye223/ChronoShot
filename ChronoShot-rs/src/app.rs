//! 应用状态、消息处理、定时调度、托盘与截图流程。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::DirectWrite::IDWriteFactory;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EndPaint, GetDC, ReleaseDC,
    ScreenToClient, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, PAINTSTRUCT,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GetClientRect, GetCursorPos, GetWindowRect, IsIconic, IsWindowVisible, KillTimer,
    LoadCursorW, PostMessageW, PostQuitMessage, SendMessageW, SetCursor, SetForegroundWindow, SetTimer,
    SetWindowPos, ShowWindow, UpdateLayeredWindow, HTCAPTION, IDC_ARROW, IDC_HAND, IDC_IBEAM, SWP_NOACTIVATE,
    SWP_NOZORDER, SW_HIDE, SW_SHOW, SW_SHOWMINIMIZED, ULW_ALPHA, WM_ACTIVATE, WM_CHAR, WM_CLOSE, WM_DESTROY,
    WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_NCLBUTTONDOWN, WM_PAINT, WM_SETCURSOR, WM_SIZE, WM_TIMER,
};

const WM_MOUSELEAVE: u32 = 0x02A3;

use crate::capture::{self, Thumb};
use crate::config::{
    self, auto_stop_to_seconds, format_interval, format_size, max_auto_stop_value, max_value_for_unit,
    Config, AUTO_STOP_UNIT_HOURS, PRESETS, UNIT_MINUTES,
};
use crate::gfx::{Gfx, Rect};
use crate::menu::{self, WM_MENU_CMD};
use crate::platform::{self, LocalTime, Tray, TrayCommand, WM_APP_SHOW, WM_TRAY};
use crate::ui::{self, Hit, Layout};

pub const TIMER_TICK: usize = 1;
pub const TIMER_CAPTURE: usize = 2;
pub const TIMER_PREVIEW: usize = 3;
/// 后台截屏线程完成后投递给主窗口的消息。
pub const WM_CAPTURE_DONE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CaptureKind {
    Auto,
    Manual,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToastKind {
    Ok,
    Info,
    Error,
}

pub struct ToastState {
    pub text: String,
    pub kind: ToastKind,
    pub until: Instant,
}

pub struct LatestMeta {
    pub filename: String,
    pub meta: String,
    pub path: PathBuf,
}

/// 后台截屏线程的产物：抓屏、PNG 编码、缩略图都在工作线程完成。
struct CaptureDone {
    path: PathBuf,
    size: u64,
    width: u32,
    height: u32,
    moment: LocalTime,
    thumb: Thumb,
}

struct CaptureOutcome {
    kind: CaptureKind,
    result: Result<CaptureDone, String>,
}

/// 悬停提示状态：鼠标在带提示的控件上停留约 0.55 秒后显示气泡。
#[derive(Clone)]
pub struct TipState {
    pub text: String,
    pub anchor: Rect,
    pub show_at: Instant,
    pub visible: bool,
}

/// 正在编辑的数值输入框（截图间隔 / 限时自动停止小时数）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EditField {
    Interval,
    AutoStop,
}

/// 数值输入框的编辑状态：文本、光标、全选与光标闪烁计时。
pub struct EditBuffer {
    pub focused: bool,
    pub text: String,
    pub caret: usize,
    pub select_all: bool,
    pub caret_reset: Instant,
}

impl EditBuffer {
    pub fn new(text: String) -> Self {
        let caret = text.chars().count();
        Self { focused: false, text, caret, select_all: false, caret_reset: Instant::now() }
    }

    pub fn blur(&mut self) {
        self.focused = false;
        self.select_all = false;
    }
}

/// 分层窗口的后备画布：32bpp 自上而下 DIB，Direct2D 画到它上面，
/// 再手动套圆角 alpha 蒙版后提交给 UpdateLayeredWindow，得到真正抗锯齿的 24 DIP 圆角。
struct BackBuffer {
    mem_dc: HDC,
    dib: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    w: i32,
    h: i32,
}

impl BackBuffer {
    fn new(w: i32, h: i32) -> Option<Self> {
        if w <= 0 || h <= 0 {
            return None;
        }
        unsafe {
            let screen = GetDC(None);
            if screen.0 == 0 {
                return None;
            }
            let mem_dc = CreateCompatibleDC(screen);
            let _ = ReleaseDC(None, screen);
            if mem_dc.0 == 0 {
                return None;
            }
            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // 负数 = 自顶向下
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let dib = match CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) => b,
                Err(_) => {
                    let _ = DeleteDC(mem_dc);
                    return None;
                }
            };
            if dib.0 == 0 || bits.is_null() {
                let _ = DeleteDC(mem_dc);
                return None;
            }
            let old = SelectObject(mem_dc, HGDIOBJ(dib.0));
            Some(Self { mem_dc, dib, old, bits: bits as *mut u8, w, h })
        }
    }

    /// 给整张不透明画布套上圆角蒙版：内部 alpha=255，圆角外四角透明，弧形边缘按像素覆盖率预乘。
    fn apply_round_corners(&mut self, radius_px: f32) {
        let w = self.w.max(1);
        let h = self.h.max(1);
        let r = radius_px.clamp(1.0, (w.min(h) as f32) * 0.5);
        let stride = (w * 4) as usize;
        let bytes = unsafe { std::slice::from_raw_parts_mut(self.bits, stride * h as usize) };
        for y in 0..h {
            let py = y as f32 + 0.5;
            let row = y as usize * stride;
            let top_d = r - py;
            let bottom_d = r - (h as f32 - py);
            let dy = if top_d > 0.0 { top_d } else if bottom_d > 0.0 { bottom_d } else { 0.0 };
            if dy <= 0.0 {
                // 中间整行：完全在圆角带之外，只需保证 alpha=255
                for x in 0..w {
                    bytes[row + x as usize * 4 + 3] = 255;
                }
                continue;
            }
            for x in 0..w {
                let px = x as f32 + 0.5;
                let left_d = r - px;
                let right_d = r - (w as f32 - px);
                let dx = if left_d > 0.0 { left_d } else if right_d > 0.0 { right_d } else { 0.0 };
                let idx = row + x as usize * 4;
                if dx <= 0.0 {
                    bytes[idx + 3] = 255;
                    continue;
                }
                let dist = (dx * dx + dy * dy).sqrt();
                let cov = (r - dist + 0.5).clamp(0.0, 1.0);
                if cov >= 1.0 {
                    bytes[idx + 3] = 255;
                } else if cov <= 0.0 {
                    bytes[idx] = 0;
                    bytes[idx + 1] = 0;
                    bytes[idx + 2] = 0;
                    bytes[idx + 3] = 0;
                } else {
                    for k in 0..3 {
                        bytes[idx + k] = ((bytes[idx + k] as f32) * cov).round() as u8;
                    }
                    bytes[idx + 3] = (cov * 255.0).round() as u8;
                }
            }
        }
    }

    /// 通过 UpdateLayeredWindow 把带 per-pixel alpha 的画布提交给 DWM 合成。
    fn present(&self, hwnd: HWND) -> Result<(), windows::core::Error> {
        unsafe {
            let mut rc = RECT::default();
            let _ = GetWindowRect(hwnd, &mut rc);
            let dst = POINT { x: rc.left, y: rc.top };
            let size = SIZE { cx: self.w, cy: self.h };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                hwnd,
                HDC::default(),
                Some(&dst),
                Some(&size),
                self.mem_dc,
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }
}

impl Drop for BackBuffer {
    fn drop(&mut self) {
        unsafe {
            let _ = SelectObject(self.mem_dc, self.old);
            let _ = DeleteObject(HGDIOBJ(self.dib.0));
            let _ = DeleteDC(self.mem_dc);
        }
    }
}

pub struct App {
    pub hwnd: HWND,
    pub factory: windows::Win32::Graphics::Direct2D::ID2D1Factory,
    pub dwrite: IDWriteFactory,
    pub gfx: Option<Gfx>,
    backbuf: Option<BackBuffer>,
    pub dpi: f32,
    pub scale: f32,
    pub layout: Layout,
    pub preview_mode: bool,
    pub preview_shot: Option<String>,

    // 配置 / 输入
    pub cfg: Config,
    pub value: Option<i32>,
    pub unit: u8,
    pub folder: String,
    pub minimize_on_start: bool,
    pub interval_edit: EditBuffer,
    pub auto_stop_enabled: bool,
    pub auto_stop_value: Option<i32>,
    pub auto_stop_unit: u8,
    pub auto_stop_edit: EditBuffer,

    // 运行状态
    pub running: bool,
    pub active_interval: u32,
    pub next_due: Option<Instant>,
    pub auto_stop_at: Option<Instant>,
    pub session_count: u32,
    pub last_error: Option<String>,
    pub consecutive_errors: u32,
    pub first_capture: bool,
    pub capture_pending: bool,
    pub restore_after_capture: bool,
    pub pending_kind: CaptureKind,
    capture_rx: Option<Receiver<CaptureOutcome>>,
    pub pulse_phase: f32,

    // 最近截图
    pub last_meta: Option<LatestMeta>,
    pub thumb: Option<ID2D1Bitmap>,
    pub pending_thumb: Option<Thumb>,

    // 交互状态
    pub hover: Hit,
    pub pressed: Option<Hit>,
    pub tracking_mouse: bool,
    pub tip: Option<TipState>,
    pub toast: Option<ToastState>,
    pub save_due: Option<Instant>,

    // 托盘
    pub tray: Tray,
    pub taskbar_created: u32,
}

impl App {
    pub fn new(
        hwnd: HWND,
        factory: windows::Win32::Graphics::Direct2D::ID2D1Factory,
        dwrite: IDWriteFactory,
        enable_tray: bool,
    ) -> Self {
        let cfg = Config::load();
        let value = Some(cfg.interval_value);
        let unit = cfg.interval_unit;
        let folder = cfg.folder.clone();
        let minimize_on_start = cfg.minimize_on_start;
        let auto_stop_enabled = cfg.auto_stop_enabled;
        let auto_stop_value = Some(cfg.auto_stop_value);
        let auto_stop_unit = cfg.auto_stop_unit;
        let auto_stop_text = cfg.auto_stop_value.to_string();
        let active_interval = cfg.interval_seconds();
        let edit_text = cfg.interval_value.to_string();
        let dpi = unsafe { GetDpiForWindow(hwnd) } as f32;
        let dpi = if dpi < 72.0 { 96.0 } else { dpi };
        let layout = Layout::compute(&dwrite);
        let mut tray = Tray::new(hwnd);
        let taskbar_created =
            unsafe { windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW(windows::core::w!("TaskbarCreated")) };
        if enable_tray {
            tray.add(&tooltip_text(false, 0), false);
        } else {
            tray.added = false;
        }
        Self {
            hwnd,
            factory,
            dwrite,
            gfx: None,
            backbuf: None,
            dpi,
            scale: dpi / 96.0,
            layout,
            preview_mode: !enable_tray,
            preview_shot: None,
            cfg,
            value,
            unit,
            folder,
            minimize_on_start,
            interval_edit: EditBuffer::new(edit_text),
            auto_stop_enabled,
            auto_stop_value,
            auto_stop_unit,
            auto_stop_edit: EditBuffer::new(auto_stop_text),
            running: false,
            active_interval,
            next_due: None,
            auto_stop_at: None,
            session_count: 0,
            last_error: None,
            consecutive_errors: 0,
            first_capture: false,
            capture_pending: false,
            restore_after_capture: false,
            pending_kind: CaptureKind::Auto,
            capture_rx: None,
            pulse_phase: 0.0,
            last_meta: None,
            thumb: None,
            pending_thumb: None,
            hover: Hit::None,
            pressed: None,
            tracking_mouse: false,
            tip: None,
            toast: None,
            save_due: None,
            tray,
            taskbar_created,
        }
    }

    // ------------------------------------------------------------------
    // 消息入口
    // ------------------------------------------------------------------

    pub fn handle_message(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if msg == self.taskbar_created && self.taskbar_created != 0 {
            if !self.preview_mode {
                let tip = if self.running {
                    format!("ChronoShot · 运行中（每 {}）", format_interval(self.active_interval))
                } else {
                    "ChronoShot · 待机中".to_string()
                };
                self.tray.added = false;
                self.tray.add(&tip, self.running);
            }
            return LRESULT(0);
        }
        if msg == WM_MENU_CMD {
            if let Some(cmd) = menu::command_from_id(wparam.0 as u32) {
                self.on_tray_command(hwnd, cmd);
            }
            return LRESULT(0);
        }
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let _hdc = unsafe { BeginPaint(hwnd, &mut ps) };
                self.paint(hwnd);
                let _ = unsafe { EndPaint(hwnd, &ps) };
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_SIZE => {
                self.gfx = None;
                self.backbuf = None;
                LRESULT(0)
            }
            WM_DPICHANGED => {
                let new_dpi = (wparam.0 & 0xFFFF) as f32;
                if new_dpi >= 72.0 {
                    self.dpi = new_dpi;
                    self.scale = new_dpi / 96.0;
                }
                let rect = unsafe { *(lparam.0 as *const RECT) };
                let _ = unsafe {
                    SetWindowPos(
                        hwnd,
                        HWND(0),
                        rect.left,
                        rect.top,
                        rect.right - rect.left,
                        rect.bottom - rect.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    )
                };
                self.gfx = None;
                self.backbuf = None;
                self.invalidate();
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (lx, ly) = self.logical_from_lparam(lparam);
                let hit = self.hit_test(lx, ly);
                if hit != self.hover {
                    self.hover = hit;
                    self.invalidate();
                }
                self.update_hover_tip(hit, lx, ly);
                if !self.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                    self.tracking_mouse = true;
                }
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                self.tracking_mouse = false;
                self.clear_tip();
                if self.hover != Hit::None {
                    self.hover = Hit::None;
                    self.invalidate();
                }
                LRESULT(0)
            }
            WM_SETCURSOR => {
                if (lparam.0 as u32 & 0xFFFF) == 1 {
                    // HTCLIENT
                    let hit = self.hit_from_cursor(hwnd);
                    let cursor = match hit {
                        Hit::Edit => unsafe { LoadCursorW(None, IDC_IBEAM) },
                        Hit::None => unsafe { LoadCursorW(None, IDC_ARROW) },
                        _ => unsafe { LoadCursorW(None, IDC_HAND) },
                    };
                    if let Ok(c) = cursor {
                        unsafe {
                            SetCursor(c);
                        }
                    }
                    return LRESULT(1);
                }
                unsafe { windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_LBUTTONDOWN => {
                self.clear_tip();
                let (lx, ly) = self.logical_from_lparam(lparam);
                let hit = self.hit_test(lx, ly);
                unsafe {
                    SetFocus(hwnd);
                }
                if hit == Hit::None {
                    unsafe {
                        let _ = ReleaseCapture();
                        SendMessageW(hwnd, WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(0));
                    }
                    return LRESULT(0);
                }
                if hit == Hit::Edit || hit == Hit::AutoStopEdit {
                    if self.running {
                        return LRESULT(0);
                    }
                    self.blur_edit();
                    let buf = if hit == Hit::Edit { &mut self.interval_edit } else { &mut self.auto_stop_edit };
                    buf.focused = true;
                    buf.caret = buf.text.chars().count();
                    buf.select_all = true;
                    buf.caret_reset = Instant::now();
                    self.pressed = None;
                    self.invalidate();
                    return LRESULT(0);
                }
                self.blur_edit();
                self.pressed = Some(hit);
                unsafe {
                    SetCapture(hwnd);
                }
                self.invalidate();
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                if let Some(pressed) = self.pressed.take() {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    let (lx, ly) = self.logical_from_lparam(lparam);
                    let hit = self.hit_test(lx, ly);
                    if hit == pressed {
                        self.activate(hwnd, pressed);
                    }
                    self.invalidate();
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                self.clear_tip();
                // 窗口激活时：Ctrl + Shift + S 立即截一张（与 Python 版一致）
                if (wparam.0 as u32) == 0x53 {
                    let ctrl = unsafe { GetKeyState(0x11) } < 0;
                    let shift = unsafe { GetKeyState(0x10) } < 0;
                    if ctrl && shift {
                        self.manual_capture(hwnd);
                        return LRESULT(0);
                    }
                }
                self.on_key_down(wparam.0 as u32);
                LRESULT(0)
            }
            WM_CHAR => {
                self.on_char(wparam.0 as u32);
                LRESULT(0)
            }
            WM_KILLFOCUS => {
                self.blur_edit();
                self.invalidate();
                LRESULT(0)
            }
            WM_ACTIVATE => {
                if (wparam.0 as u32 & 0xFFFF) == 0 {
                    // WA_INACTIVE
                    self.clear_tip();
                    if self.editing() {
                        self.blur_edit();
                        self.invalidate();
                    }
                }
                LRESULT(0)
            }
            WM_TIMER => {
                match wparam.0 {
                    TIMER_TICK => self.on_tick(hwnd),
                    TIMER_CAPTURE => {
                        let _ = unsafe { KillTimer(hwnd, TIMER_CAPTURE) };
                        let kind = self.pending_kind;
                        self.start_capture_worker(hwnd, kind);
                    }
                    TIMER_PREVIEW => {
                        let _ = unsafe { KillTimer(hwnd, TIMER_PREVIEW) };
                        self.save_preview_shot(hwnd);
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_CAPTURE_DONE => {
                self.on_capture_done(hwnd);
                LRESULT(0)
            }
            WM_TRAY => {
                let event = (lparam.0 as u32) & 0xFFFF;
                match event {
                    0x0202 | 0x0203 => self.show_window(hwnd), // WM_LBUTTONUP / WM_LBUTTONDBLCLK
                    0x0205 | 0x007B => {
                        // 自绘深色托盘菜单（替代系统原生菜单）
                        self.clear_tip();
                        menu::show(hwnd, &self.factory, &self.dwrite, self.running);
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_APP_SHOW => {
                self.show_window(hwnd);
                LRESULT(0)
            }
            WM_CLOSE => {
                self.on_close_request(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                self.save_config_now();
                self.tray.remove();
                self.tray.destroy_icons();
                unsafe {
                    PostQuitMessage(0);
                }
                LRESULT(0)
            }
            _ => unsafe {
                windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam)
            },
        }
    }

    /// 分层窗口不会收到 WM_PAINT（系统不会因 InvalidateRect 自动重绘），
    /// 所以这里直接离屏渲染并 UpdateLayeredWindow；窗口隐藏时延后到下次显示再画。
    pub fn invalidate(&mut self) {
        self.paint(self.hwnd);
    }

    fn logical_from_lparam(&self, lparam: LPARAM) -> (f32, f32) {
        let x = (lparam.0 & 0xFFFF) as u16 as i16 as f32 / self.scale;
        let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32 / self.scale;
        (x, y)
    }

    fn hit_from_cursor(&self, hwnd: HWND) -> Hit {
        unsafe {
            let mut pt = windows::Win32::Foundation::POINT::default();
            if GetCursorPos(&mut pt).is_err() {
                return Hit::None;
            }
            let _ = ScreenToClient(hwnd, &mut pt);
            self.hit_test(pt.x as f32 / self.scale, pt.y as f32 / self.scale)
        }
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Hit {
        self.layout.hit(x, y)
    }

    // ------------------------------------------------------------------
    // 悬停提示
    // ------------------------------------------------------------------

    fn folder_path_rect(&self) -> Rect {
        let f = self.layout.field;
        let avail = (self.layout.browse.x - 8.0) - (f.x + 33.0);
        Rect::new(f.x + 33.0, f.y, avail.max(40.0), f.h)
    }

    /// 当前鼠标位置对应的悬停提示（文案 + 锚定控件矩形），与 Python 版 ToolTip 文案保持一致。
    fn tip_for(&self, hit: Hit, lx: f32, ly: f32) -> Option<(String, Rect)> {
        let l = &self.layout;
        match hit {
            Hit::Close => Some(("关闭".to_string(), l.close)),
            Hit::Minimize => Some(("最小化到托盘".to_string(), l.minimize)),
            Hit::Primary => Some(("开始后立即截取第一张，之后按设定间隔循环".to_string(), l.primary)),
            Hit::Secondary => Some(("马上截取当前整个屏幕并保存（Ctrl+Shift+S）".to_string(), l.secondary)),
            Hit::AutoStopToggle => {
                if self.running {
                    None
                } else {
                    Some(("开启后，到达设定的小时数会自动停止定时截图".to_string(), l.auto_stop_toggle))
                }
            }
            Hit::AutoStopMinus | Hit::AutoStopPlus | Hit::AutoStopEdit | Hit::AutoStopSegment(_) => {
                if self.running {
                    None
                } else {
                    Some(("设置自动停止的小时数（1–720）".to_string(), l.auto_stop_stepper))
                }
            }
            Hit::Latest => {
                if self.last_meta.is_some() {
                    Some(("点击查看这张截图".to_string(), l.latest))
                } else {
                    None
                }
            }
            Hit::None => {
                // 保存位置输入框里的路径文本：悬停显示完整路径（Python 版 ElidedLabel 的行为）
                let path_rect = self.folder_path_rect();
                if !self.folder.is_empty() && path_rect.contains(lx, ly) {
                    Some((self.folder.clone(), path_rect))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn update_hover_tip(&mut self, hit: Hit, lx: f32, ly: f32) {
        if self.preview_mode {
            // 预览模式下由 --preview <state> 固定提示内容，不被真实鼠标/焦点事件清掉
            return;
        }
        let new_tip = self.tip_for(hit, lx, ly);
        let same = match (&self.tip, &new_tip) {
            (None, None) => true,
            (Some(old), Some((text, anchor))) => {
                old.text == *text && old.anchor.x == anchor.x && old.anchor.y == anchor.y
            }
            _ => false,
        };
        if same {
            return;
        }
        let had_visible = self.tip.as_ref().map(|t| t.visible).unwrap_or(false);
        self.tip = new_tip.map(|(text, anchor)| TipState {
            text,
            anchor,
            show_at: Instant::now() + Duration::from_millis(550),
            visible: false,
        });
        if had_visible {
            self.invalidate();
        }
    }

    pub fn clear_tip(&mut self) {
        if self.preview_mode {
            return;
        }
        if let Some(t) = self.tip.take() {
            if t.visible {
                self.invalidate();
            }
        }
    }

    // ------------------------------------------------------------------
    // 绘制
    // ------------------------------------------------------------------

    fn paint(&mut self, hwnd: HWND) {
        if !self.preview_mode && !self.is_visible(hwnd) {
            // 隐藏到托盘期间不渲染，等重新显示时（show_window / 截屏恢复）再补画
            return;
        }
        let mut rect = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut rect);
        }
        if rect.right <= 0 || rect.bottom <= 0 {
            return;
        }
        let need_new = match &self.backbuf {
            Some(b) => b.w != rect.right || b.h != rect.bottom,
            None => true,
        };
        if need_new {
            self.backbuf = BackBuffer::new(rect.right, rect.bottom);
            self.gfx = None;
            self.thumb = None;
        }
        let Some(bb) = self.backbuf.as_ref() else { return };
        let (mem_dc, w, h) = (bb.mem_dc, bb.w, bb.h);
        if self.gfx.is_none() {
            self.gfx = Gfx::create(&self.factory, &self.dwrite, self.dpi);
        }
        let Some(mut gfx) = self.gfx.take() else { return };
        if !gfx.bind(mem_dc, w, h) {
            self.gfx = Some(gfx);
            return;
        }
        if let Some(thumb) = self.pending_thumb.take() {
            // 264 x 168 的缩略图，圆角对应 8 DIP（4px/DIP）
            self.thumb = gfx.create_thumb_bitmap(thumb.width, thumb.height, &thumb.bgra, 32.0);
        }
        ui::render(self, &mut gfx);
        let end_ok = gfx.end();
        if end_ok {
            self.gfx = Some(gfx);
        } else {
            self.gfx = None;
            self.thumb = None;
        }
        // 套上 24 DIP 圆角透明蒙版，并把画布提交给分层窗口
        if let Some(bb) = self.backbuf.as_mut() {
            bb.apply_round_corners(24.0 * self.scale);
            let _ = bb.present(hwnd);
        }
    }

    // ------------------------------------------------------------------
    // 输入编辑
    // ------------------------------------------------------------------

    pub fn editing(&self) -> bool {
        self.interval_edit.focused || self.auto_stop_edit.focused
    }

    fn active_edit_field(&self) -> Option<EditField> {
        if self.interval_edit.focused {
            Some(EditField::Interval)
        } else if self.auto_stop_edit.focused {
            Some(EditField::AutoStop)
        } else {
            None
        }
    }

    fn edit_buffer(&self, field: EditField) -> &EditBuffer {
        match field {
            EditField::Interval => &self.interval_edit,
            EditField::AutoStop => &self.auto_stop_edit,
        }
    }

    fn edit_buffer_mut(&mut self, field: EditField) -> &mut EditBuffer {
        match field {
            EditField::Interval => &mut self.interval_edit,
            EditField::AutoStop => &mut self.auto_stop_edit,
        }
    }

    fn blur_edit(&mut self) {
        self.interval_edit.blur();
        self.auto_stop_edit.blur();
    }

    pub fn parsed_edit_value(text: &str, unit: u8) -> Option<i32> {
        if text.is_empty() || text.len() > 5 {
            return None;
        }
        let v: i32 = text.parse().ok()?;
        if (1..=max_value_for_unit(unit)).contains(&v) {
            Some(v)
        } else {
            None
        }
    }

    pub fn parsed_auto_stop_value(text: &str, unit: u8) -> Option<i32> {
        if text.is_empty() || text.len() > 6 {
            return None;
        }
        let v: i32 = text.parse().ok()?;
        if (1..=max_auto_stop_value(unit)).contains(&v) {
            Some(v)
        } else {
            None
        }
    }

    fn after_edit_changed(&mut self, field: EditField) {
        let now = Instant::now();
        {
            let buf = self.edit_buffer_mut(field);
            buf.select_all = false;
            buf.caret = buf.caret.min(buf.text.chars().count());
            buf.caret_reset = now;
        }
        let text = self.edit_buffer(field).text.clone();
        match field {
            EditField::Interval => {
                self.value = Self::parsed_edit_value(&text, self.unit);
                if self.value.is_some() {
                    self.schedule_save();
                }
            }
            EditField::AutoStop => {
                self.auto_stop_value = Self::parsed_auto_stop_value(&text, self.auto_stop_unit);
                if self.auto_stop_value.is_some() {
                    self.schedule_save();
                }
            }
        }
        self.invalidate();
    }

    fn on_char(&mut self, code: u32) {
        let Some(field) = self.active_edit_field() else {
            return;
        };
        match code {
            0x08 => {
                // Backspace
                {
                    let buf = self.edit_buffer_mut(field);
                    if buf.select_all {
                        buf.text.clear();
                        buf.caret = 0;
                    } else if buf.caret > 0 {
                        let chars: Vec<char> = buf.text.chars().collect();
                        let mut new_chars = chars.clone();
                        new_chars.remove(buf.caret - 1);
                        buf.text = new_chars.into_iter().collect();
                        buf.caret -= 1;
                    }
                }
                self.after_edit_changed(field);
            }
            0x01 => {
                // Ctrl+A
                let buf = self.edit_buffer_mut(field);
                buf.select_all = !buf.text.is_empty();
                buf.caret_reset = Instant::now();
                self.invalidate();
            }
            0x03 => {}
            0x16 => {
                // Ctrl+V: 仅保留数字
                if let Some(text) = platform::clipboard_text(self.hwnd) {
                    let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
                    if !digits.is_empty() {
                        self.insert_digits(field, &digits);
                    }
                }
            }
            0x1B => {
                self.blur_edit();
                self.invalidate();
            }
            0x30..=0x39 => {
                let ch = (code as u8) as char;
                self.insert_digits(field, &ch.to_string());
            }
            _ => {}
        }
    }

    fn insert_digits(&mut self, field: EditField, digits: &str) {
        let maxv = match field {
            EditField::Interval => max_value_for_unit(self.unit),
            EditField::AutoStop => max_auto_stop_value(self.auto_stop_unit),
        };
        let max_len: usize = match field {
            EditField::Interval => 5,
            EditField::AutoStop => 5,
        };
        let (result, mut caret) = {
            let buf = self.edit_buffer(field);
            let result = if buf.select_all || buf.text == "0" {
                String::new()
            } else {
                buf.text.clone()
            };
            let caret = if buf.select_all || buf.text == "0" {
                0usize
            } else {
                buf.caret.min(result.chars().count())
            };
            (result, caret)
        };
        let mut chars: Vec<char> = result.chars().collect();
        for d in digits.chars() {
            if !d.is_ascii_digit() {
                continue;
            }
            // 前导 0 不占位（单独的 0 允许，用来触发无效校验）
            if chars.is_empty() && d == '0' && digits.chars().count() == 1 {
                chars.insert(0, '0');
                caret = 1;
                continue;
            }
            let mut trial = chars.clone();
            trial.insert(caret, d);
            let trial_str: String = trial.iter().collect();
            if trial_str.len() <= max_len {
                if let Ok(v) = trial_str.parse::<i32>() {
                    if v <= maxv {
                        chars = trial;
                        caret += 1;
                    }
                }
            }
        }
        {
            let buf = self.edit_buffer_mut(field);
            buf.text = chars.into_iter().collect();
            buf.caret = caret.min(buf.text.chars().count());
        }
        self.after_edit_changed(field);
    }

    fn on_key_down(&mut self, vk: u32) {
        let Some(field) = self.active_edit_field() else {
            return;
        };
        let len = self.edit_buffer(field).text.chars().count();
        match vk {
            0x25 => {
                // Left
                let buf = self.edit_buffer_mut(field);
                if buf.select_all {
                    buf.select_all = false;
                    buf.caret = 0;
                } else {
                    buf.caret = buf.caret.saturating_sub(1);
                }
                buf.caret_reset = Instant::now();
                self.invalidate();
            }
            0x27 => {
                // Right
                let buf = self.edit_buffer_mut(field);
                if buf.select_all {
                    buf.select_all = false;
                    buf.caret = len;
                } else {
                    buf.caret = (buf.caret + 1).min(len);
                }
                buf.caret_reset = Instant::now();
                self.invalidate();
            }
            0x24 => {
                // Home
                let buf = self.edit_buffer_mut(field);
                buf.select_all = false;
                buf.caret = 0;
                buf.caret_reset = Instant::now();
                self.invalidate();
            }
            0x23 => {
                // End
                let buf = self.edit_buffer_mut(field);
                buf.select_all = false;
                buf.caret = len;
                buf.caret_reset = Instant::now();
                self.invalidate();
            }
            0x2E => {
                // Delete
                {
                    let buf = self.edit_buffer_mut(field);
                    if buf.select_all {
                        buf.text.clear();
                        buf.caret = 0;
                    } else if buf.caret < len {
                        let mut chars: Vec<char> = buf.text.chars().collect();
                        chars.remove(buf.caret);
                        buf.text = chars.into_iter().collect();
                    }
                }
                self.after_edit_changed(field);
            }
            0x1B => {
                self.blur_edit();
                self.invalidate();
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------
    // 点击动作
    // ------------------------------------------------------------------

    fn activate(&mut self, hwnd: HWND, hit: Hit) {
        match hit {
            Hit::Close => self.on_close_clicked(hwnd),
            Hit::Minimize => self.minimize_to_tray(hwnd),
            Hit::Primary => {
                if self.running {
                    self.stop_timer(hwnd, false);
                } else {
                    self.start_timer(hwnd);
                }
            }
            Hit::Secondary => self.manual_capture(hwnd),
            Hit::Minus => {
                if !self.running {
                    self.step_value(-1);
                }
            }
            Hit::Plus => {
                if !self.running {
                    self.step_value(1);
                }
            }
            Hit::Segment(idx) => {
                if !self.running && idx != self.unit as usize && idx <= 1 {
                    self.set_unit(idx as u8);
                }
            }
            Hit::Preset(i) => {
                if !self.running {
                    if let Some(&(v, u)) = PRESETS.get(i) {
                        self.value = Some(v);
                        self.unit = u;
                        self.interval_edit.text = v.to_string();
                        self.interval_edit.caret = self.interval_edit.text.chars().count();
                        self.interval_edit.select_all = false;
                        self.after_interval_control_changed(true);
                    }
                }
            }
            Hit::Toggle => {
                if !self.running {
                    self.minimize_on_start = !self.minimize_on_start;
                    self.schedule_save();
                    self.invalidate();
                }
            }
            Hit::AutoStopToggle => {
                if !self.running {
                    self.auto_stop_enabled = !self.auto_stop_enabled;
                    self.schedule_save();
                    self.invalidate();
                }
            }
            Hit::AutoStopMinus => {
                if !self.running {
                    self.step_auto_stop_value(-1);
                }
            }
            Hit::AutoStopPlus => {
                if !self.running {
                    self.step_auto_stop_value(1);
                }
            }
            Hit::AutoStopSegment(idx) => {
                if !self.running && idx != self.auto_stop_unit as usize && idx <= 1 {
                    self.set_auto_stop_unit(idx as u8);
                }
            }
            Hit::Browse => {
                if !self.running {
                    self.browse_folder(hwnd);
                }
            }
            Hit::OpenFolder => self.open_folder(hwnd),
            Hit::Latest => self.open_latest(hwnd),
            Hit::Edit | Hit::AutoStopEdit | Hit::None => {}
        }
    }

    fn step_value(&mut self, delta: i32) {
        let limit = max_value_for_unit(self.unit);
        let new_value = match self.value {
            Some(v) => (v + delta).clamp(1, limit),
            None => 1,
        };
        self.value = Some(new_value);
        {
            let buf = &mut self.interval_edit;
            buf.text = new_value.to_string();
            buf.caret = buf.text.chars().count();
            buf.select_all = false;
        }
        self.after_interval_control_changed(true);
    }

    fn step_auto_stop_value(&mut self, delta: i32) {
        let limit = max_auto_stop_value(self.auto_stop_unit);
        let new_value = match self.auto_stop_value {
            Some(v) => (v + delta).clamp(1, limit),
            None => 1,
        };
        self.auto_stop_value = Some(new_value);
        {
            let buf = &mut self.auto_stop_edit;
            buf.text = new_value.to_string();
            buf.caret = buf.text.chars().count();
            buf.select_all = false;
        }
        self.after_auto_stop_control_changed(true);
    }

    fn set_auto_stop_unit(&mut self, unit: u8) {
        self.auto_stop_unit = unit;
        if let Some(v) = self.auto_stop_value {
            self.auto_stop_value = Some(v.clamp(1, max_auto_stop_value(unit)));
        }
        self.auto_stop_edit.select_all = false;
        self.after_auto_stop_control_changed(true);
    }

    fn set_unit(&mut self, unit: u8) {
        self.unit = unit;
        if let Some(v) = self.value {
            self.value = Some(v.clamp(1, max_value_for_unit(unit)));
        }
        self.interval_edit.select_all = false;
        self.after_interval_control_changed(true);
    }

    fn after_interval_control_changed(&mut self, sync_save: bool) {
        let mut changed = false;
        if let Some(v) = self.value {
            let buf = &mut self.interval_edit;
            buf.text = v.to_string();
            buf.caret = buf.text.chars().count();
            changed = true;
        }
        if changed && sync_save {
            self.schedule_save();
        }
        self.invalidate();
    }

    fn after_auto_stop_control_changed(&mut self, sync_save: bool) {
        let mut changed = false;
        if let Some(v) = self.auto_stop_value {
            let buf = &mut self.auto_stop_edit;
            buf.text = v.to_string();
            buf.caret = buf.text.chars().count();
            changed = true;
        }
        if changed && sync_save {
            self.schedule_save();
        }
        self.invalidate();
    }

    fn schedule_save(&mut self) {
        self.save_due = Some(Instant::now() + Duration::from_millis(450));
    }

    pub fn save_config_now(&mut self) {
        if self.preview_mode {
            self.save_due = None;
            return;
        }
        if let Some(v) = self.value {
            let cfg = Config {
                interval_value: v,
                interval_unit: self.unit,
                folder: self.folder.clone(),
                minimize_on_start: self.minimize_on_start,
                auto_stop_enabled: self.auto_stop_enabled,
                auto_stop_value: self.auto_stop_value.unwrap_or(self.cfg.auto_stop_value),
                auto_stop_unit: self.auto_stop_unit,
            }
            .normalized();
            cfg.save();
            self.cfg = cfg;
        }
        self.save_due = None;
    }

    pub fn current_interval_seconds(&self) -> Option<u32> {
        self.value.map(|v| config::to_seconds(v, self.unit))
    }

    /// 主按钮是否可用：截图间隔有效，且开启限时自动停止时时长也有效。
    pub fn can_start(&self) -> bool {
        self.value.is_some() && (!self.auto_stop_enabled || self.auto_stop_value.is_some())
    }

    /// 当前设置的自动停止时长（秒）。
    pub fn current_auto_stop_seconds(&self) -> Option<u32> {
        self.auto_stop_value.map(|v| auto_stop_to_seconds(v, self.auto_stop_unit))
    }

    /// 距离自动停止还剩多少秒（未在运行或未开启限时自动停止时为 None）。
    pub fn auto_stop_remaining_seconds(&self, now: Instant) -> Option<f64> {
        self.auto_stop_at.map(|d| d.saturating_duration_since(now).as_secs_f64())
    }

    // ------------------------------------------------------------------
    // 定时与截图
    // ------------------------------------------------------------------

    pub fn tray_tooltip(&self, running: bool, active_interval: u32) -> String {
        tooltip_text(running, active_interval)
    }

    fn start_timer(&mut self, hwnd: HWND) {
        if self.running {
            return;
        }
        let Some(value) = self.value else { return };
        if self.auto_stop_enabled && self.auto_stop_value.is_none() {
            return;
        }
        if let Err(err) = fs::create_dir_all(&self.folder) {
            self.feedback(hwnd, &format!("无法使用保存文件夹：{}", err), ToastKind::Error, 4200);
            return;
        }
        self.save_config_now();
        self.blur_edit();
        self.clear_tip();
        self.active_interval = config::to_seconds(value, self.unit).max(1);
        self.running = true;
        self.session_count = 0;
        self.last_error = None;
        self.consecutive_errors = 0;
        let now = Instant::now();
        self.next_due = Some(now + Duration::from_secs(self.active_interval as u64));
        self.auto_stop_at = if self.auto_stop_enabled {
            self.current_auto_stop_seconds().map(|s| now + Duration::from_secs(s as u64))
        } else {
            None
        };
        self.first_capture = true;
        if self.minimize_on_start && self.tray.added {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
        self.request_capture(hwnd, CaptureKind::Auto, Some(220));
        self.invalidate();
    }

    fn stop_timer(&mut self, hwnd: HWND, by_tray: bool) {
        self.stop_timer_with_reason(hwnd, by_tray, false);
    }

    fn stop_timer_auto(&mut self, hwnd: HWND) {
        self.stop_timer_with_reason(hwnd, false, true);
    }

    fn stop_timer_with_reason(&mut self, hwnd: HWND, by_tray: bool, auto: bool) {
        if !self.running {
            return;
        }
        self.running = false;
        self.next_due = None;
        self.auto_stop_at = None;
        self.first_capture = false;
        let count = self.session_count;
        let tip = self.tray_tooltip(false, 0);
        self.tray.update(&tip, false);
        let visible = self.is_visible(hwnd);
        if auto {
            if visible {
                self.toast(
                    format!("已到设定时间，自动停止定时截图（共 {} 张）", count),
                    ToastKind::Info,
                    3600,
                    hwnd,
                );
            } else if self.tray.added {
                self.tray.notify(
                    "已到设定时间，自动停止定时截图",
                    &format!("本次共保存 {} 张截图", count),
                    false,
                );
            }
        } else if by_tray && self.tray.added && !visible {
            self.tray.notify("ChronoShot 已停止定时截图", &format!("本次共保存 {} 张截图", count), false);
        } else if visible {
            self.toast(format!("已停止定时截图，本次共保存 {} 张", count), ToastKind::Info, 2000, hwnd);
        }
        self.invalidate();
    }

    pub fn is_visible(&self, hwnd: HWND) -> bool {
        unsafe { IsWindowVisible(hwnd).as_bool() }
    }

    fn request_capture(&mut self, hwnd: HWND, kind: CaptureKind, delay_ms: Option<u32>) {
        if self.capture_pending {
            return;
        }
        self.capture_pending = true;
        self.pending_kind = kind;
        let visible = unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() };
        self.restore_after_capture = visible;
        let wait = if visible {
            self.clear_tip();
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            210
        } else {
            delay_ms.unwrap_or(0)
        };
        if wait == 0 {
            self.start_capture_worker(hwnd, kind);
        } else {
            unsafe {
                let _ = SetTimer(hwnd, TIMER_CAPTURE, wait, None);
            }
        }
    }

    fn manual_capture(&mut self, hwnd: HWND) {
        if self.capture_pending {
            return;
        }
        self.request_capture(hwnd, CaptureKind::Manual, None);
    }

    /// 在低优先级后台线程里完成「抓屏 + PNG 编码 + 缩略图」，UI 线程不再被阻塞；
    /// 线程优先级设为 BELOW_NORMAL，即使和前台游戏落在同一个核上也会主动让出 CPU。
    fn start_capture_worker(&mut self, hwnd: HWND, kind: CaptureKind) {
        let folder = self.folder.clone();
        let moment = LocalTime::now();
        let (tx, rx) = mpsc::channel::<CaptureOutcome>();
        self.capture_rx = Some(rx);
        let hwnd_raw = hwnd.0;
        let spawned = std::thread::Builder::new()
            .name("chronoshot-capture".to_string())
            .spawn(move || {
                unsafe {
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                }
                let result = (|| -> Result<CaptureDone, String> {
                    let cap = capture::capture_screen()?;
                    let (path, size) = capture::save_screenshot(&cap, &folder, &moment)?;
                    let thumb = capture::make_thumbnail(&cap, 264, 168);
                    Ok(CaptureDone { path, size, width: cap.width, height: cap.height, moment, thumb })
                })();
                let _ = tx.send(CaptureOutcome { kind, result });
                unsafe {
                    let _ = PostMessageW(HWND(hwnd_raw), WM_CAPTURE_DONE, WPARAM(0), LPARAM(0));
                }
            });
        if spawned.is_err() {
            // 线程创建失败（极少见）：复位状态并恢复窗口
            self.capture_rx = None;
            self.capture_pending = false;
            if self.restore_after_capture {
                self.restore_after_capture = false;
                unsafe {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                }
            }
            self.invalidate();
        }
    }

    fn on_capture_done(&mut self, hwnd: HWND) {
        let outcome = self.capture_rx.as_ref().and_then(|rx| rx.try_recv().ok());
        self.capture_rx = None;
        match outcome {
            Some(out) => self.finish_capture(hwnd, out.kind, out.result),
            None => {
                // 结果意外丢失：复位待截状态并恢复窗口
                self.capture_pending = false;
                if self.restore_after_capture {
                    self.restore_after_capture = false;
                    unsafe {
                        let _ = ShowWindow(hwnd, SW_SHOW);
                    }
                }
                self.invalidate();
            }
        }
    }

    fn finish_capture(&mut self, hwnd: HWND, kind: CaptureKind, result: Result<CaptureDone, String>) {
        self.capture_pending = false;
        let mut error: Option<String> = None;
        match result {
            Ok(done) => {
                self.last_error = None;
                self.consecutive_errors = 0;
                self.session_count += 1;
                let filename = done
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "截屏.png".to_string());
                let meta = format!(
                    "{}  ·  {} × {}  ·  {}",
                    done.moment.friendly(),
                    done.width,
                    done.height,
                    format_size(done.size)
                );
                self.last_meta = Some(LatestMeta { filename, meta, path: done.path });
                self.pending_thumb = Some(done.thumb);
            }
            Err(err) => error = Some(err),
        }

        if let Some(err) = &error {
            self.last_error = Some(err.clone());
            self.consecutive_errors += 1;
        }

        let was_first = kind == CaptureKind::Auto && self.first_capture;
        if was_first {
            self.first_capture = false;
        }
        let restored = self.restore_after_capture;
        self.restore_after_capture = false;
        if restored {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetForegroundWindow(hwnd);
            }
            self.set_focus_idle();
        }

        let visible = self.is_visible(hwnd);
        match &error {
            Some(err) => {
                if visible {
                    self.toast(format!("截图失败：{}", err), ToastKind::Error, 4200, hwnd);
                } else if self.tray.added && (was_first || self.consecutive_errors == 1 || kind == CaptureKind::Manual) {
                    self.tray.notify("截图失败", err, true);
                }
            }
            None => {
                if kind == CaptureKind::Manual {
                    if visible {
                        self.toast("已截取并保存".to_string(), ToastKind::Ok, 2000, hwnd);
                    } else if self.tray.added {
                        let name = self.last_meta.as_ref().map(|m| m.filename.clone()).unwrap_or_default();
                        self.tray.notify("已保存截图", &name, false);
                    }
                } else if was_first && self.running {
                    if visible {
                        self.toast("已开始定时截图，首张已保存".to_string(), ToastKind::Ok, 2400, hwnd);
                    } else if self.tray.added {
                        let folder_name = Path::new(&self.folder)
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| self.folder.clone());
                        let body = format!(
                            "每 {} 截取一次，首张已保存到「{}」。点击托盘图标（可能在右下角 ^ 中）可打开窗口",
                            format_interval(self.active_interval),
                            folder_name
                        );
                        self.tray.notify("ChronoShot 已启动定时截图", &body, false);
                    }
                }
            }
        }
        let tip = self.tray_tooltip(self.running, self.active_interval);
        self.tray.update(&tip, self.running);
        self.invalidate();
    }

    fn on_tick(&mut self, hwnd: HWND) {
        let now = Instant::now();
        let mut dirty = false;
        if let Some(due) = self.save_due {
            if now >= due {
                self.save_config_now();
            }
        }
        if let Some(t) = &self.toast {
            if now >= t.until {
                self.toast = None;
                dirty = true;
            }
        }
        if self.editing() {
            dirty = true; // 光标闪烁
        }
        if let Some(tip) = &mut self.tip {
            if !tip.visible && now >= tip.show_at {
                tip.visible = true;
                dirty = true;
            }
        }
        if self.running {
            self.pulse_phase = (self.pulse_phase + 0.1 / 1.8).rem_euclid(1.0);
            dirty = true;
            let auto_due = self.auto_stop_at.map(|d| now >= d).unwrap_or(false);
            if auto_due {
                // 等正在进行的截图结束再停，保证提示里的保存张数准确；期间不再排下一张。
                if !self.capture_pending {
                    self.stop_timer_auto(hwnd);
                }
            } else if let Some(due) = self.next_due {
                if now >= due {
                    let interval = Duration::from_secs(self.active_interval.max(1) as u64);
                    let mut next = due + interval;
                    while next <= now {
                        next += interval;
                    }
                    self.next_due = Some(next);
                    self.request_capture(hwnd, CaptureKind::Auto, Some(220));
                }
            }
        }
        if dirty {
            self.invalidate();
        }
    }

    // ------------------------------------------------------------------
    // 文件夹 / 提示 / 托盘
    // ------------------------------------------------------------------

    fn browse_folder(&mut self, hwnd: HWND) {
        if self.running {
            return;
        }
        let current = PathBuf::from(&self.folder);
        let initial = if current.exists() {
            current.to_string_lossy().to_string()
        } else if current.parent().map(|p| p.exists()).unwrap_or(false) {
            current.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default()
        } else {
            PathBuf::from(config::default_folder())
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default()
        };
        self.blur_edit();
        if let Some(chosen) = platform::pick_folder(hwnd, &initial) {
            let new_folder = PathBuf::from(&chosen).to_string_lossy().to_string();
            if new_folder != self.folder {
                self.folder = new_folder;
                self.schedule_save();
                self.toast("保存位置已更新".to_string(), ToastKind::Ok, 1800, hwnd);
                self.invalidate();
            }
        }
    }

    fn open_folder(&mut self, hwnd: HWND) {
        if let Err(err) = fs::create_dir_all(&self.folder) {
            self.feedback(hwnd, &format!("无法创建文件夹：{}", err), ToastKind::Error, 3600);
            return;
        }
        if !platform::open_with_shell(Path::new(&self.folder)) {
            self.feedback(hwnd, "无法打开保存文件夹", ToastKind::Error, 3200);
        }
    }

    fn open_latest(&mut self, hwnd: HWND) {
        let Some(meta) = &self.last_meta else { return };
        if !meta.path.exists() {
            self.feedback(hwnd, "截图文件不存在，可能已被移动或删除", ToastKind::Error, 3200);
            return;
        }
        if !platform::open_with_shell(&meta.path) {
            self.feedback(hwnd, "无法打开这张截图", ToastKind::Error, 3200);
        }
    }

    pub fn toast(&mut self, text: String, kind: ToastKind, duration_ms: u64, hwnd: HWND) {
        self.toast = Some(ToastState { text, kind, until: Instant::now() + Duration::from_millis(duration_ms) });
        self.invalidate();
        let _ = hwnd;
    }

    fn feedback(&mut self, hwnd: HWND, text: &str, kind: ToastKind, duration_ms: u64) {
        if self.is_visible(hwnd) {
            self.toast(text.to_string(), kind, duration_ms, hwnd);
        } else if self.tray.added {
            self.tray.notify("ChronoShot 定时截屏", text, kind == ToastKind::Error);
        }
    }

    fn show_window(&mut self, hwnd: HWND) {
        self.clear_tip();
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_RESTORE);
            } else {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
            let _ = SetForegroundWindow(hwnd);
            SetFocus(hwnd);
        }
        self.blur_edit();
        self.invalidate();
    }

    fn minimize_to_tray(&mut self, hwnd: HWND) {
        self.clear_tip();
        if self.tray.added {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            self.tray.notify(
                "已最小化到托盘",
                "截图任务会继续在后台运行，点击托盘图标（可能在右下角 ^ 中）可重新打开窗口。",
                false,
            );
        } else {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWMINIMIZED);
            }
        }
    }

    fn on_close_request(&mut self, hwnd: HWND) -> bool {
        self.clear_tip();
        self.save_config_now();
        if self.running && self.tray.added {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            self.tray.notify(
                "ChronoShot 继续在后台运行",
                "点击托盘图标（可能在右下角 ^ 中）可以重新打开窗口或停止任务。",
                false,
            );
            return true;
        }
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        false
    }

    fn on_close_clicked(&mut self, hwnd: HWND) {
        if !self.on_close_request(hwnd) {
            // 已经在 on_close_request 中销毁窗口
        }
    }

    fn on_tray_command(&mut self, hwnd: HWND, cmd: TrayCommand) {
        match cmd {
            TrayCommand::Show => self.show_window(hwnd),
            TrayCommand::Capture => self.manual_capture(hwnd),
            TrayCommand::Toggle => {
                if self.running {
                    self.stop_timer(hwnd, true);
                } else {
                    self.start_timer(hwnd);
                }
            }
            TrayCommand::OpenFolder => self.open_folder(hwnd),
            TrayCommand::Quit => {
                self.save_config_now();
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
            }
        }
    }

    fn set_focus_idle(&mut self) {
        self.blur_edit();
    }

    // ------------------------------------------------------------------
    // 预览渲染支持
    // ------------------------------------------------------------------

    pub fn apply_preview_state(&mut self, state: &str, output: Option<String>) {
        self.preview_shot = output;
        match state {
            "running" => {
                self.value = Some(5);
                self.unit = UNIT_MINUTES;
                self.interval_edit.text = "5".to_string();
                self.interval_edit.caret = 1;
                self.auto_stop_enabled = true;
                self.auto_stop_value = Some(8);
                self.auto_stop_unit = AUTO_STOP_UNIT_HOURS;
                self.auto_stop_edit.text = "8".to_string();
                self.auto_stop_edit.caret = 1;
                self.running = true;
                self.active_interval = 300;
                self.session_count = 12;
                self.last_error = None;
                self.next_due = Some(Instant::now() + Duration::from_secs(272));
                self.auto_stop_at = Some(Instant::now() + Duration::from_secs(6 * 3600 + 23 * 60 + 45));
                let thumb = synthetic_thumb();
                self.pending_thumb = Some(thumb);
                self.last_meta = Some(LatestMeta {
                    filename: "截屏_20261216_192845.png".to_string(),
                    meta: "今天 19:28:45  ·  1920 × 1080  ·  1.42 MB".to_string(),
                    path: PathBuf::from(&self.folder).join("截屏_20261216_192845.png"),
                });
            }
            "toast" => {
                self.toast = Some(ToastState {
                    text: "已截取并保存".to_string(),
                    kind: ToastKind::Ok,
                    until: Instant::now() + Duration::from_secs(60),
                });
            }
            "error" => {
                self.toast = Some(ToastState {
                    text: "截图失败：无法创建保存文件夹".to_string(),
                    kind: ToastKind::Error,
                    until: Instant::now() + Duration::from_secs(60),
                });
            }
            "tooltip" => {
                self.tip = Some(TipState {
                    text: "开始后立即截取第一张，之后按设定间隔循环".to_string(),
                    anchor: self.layout.primary,
                    show_at: Instant::now(),
                    visible: true,
                });
            }
            _ => {}
        }
    }

    fn save_preview_shot(&mut self, hwnd: HWND) {
        let Some(path) = self.preview_shot.clone() else { return };
        unsafe {
            let mut rect = RECT::default();
            let _ = GetWindowRect(hwnd, &mut rect);
            let w = (rect.right - rect.left) as u32;
            let h = (rect.bottom - rect.top) as u32;
            if let Ok(shot) = capture::capture_screen() {
                let pad = 10i32;
                let x = rect.left - pad;
                let y = rect.top - pad;
                let _ = capture::save_region_png(&shot, x, y, w + pad as u32 * 2, h + pad as u32 * 2, Path::new(&path));
            }
            let _ = DestroyWindow(hwnd);
        }
    }
}

fn synthetic_thumb() -> Thumb {
    let (w, h) = (264u32, 168u32);
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 / w as f32;
            let fy = y as f32 / h as f32;
            let mut r = 27.0 + 50.0 * fx + 70.0 * fy;
            let mut g = 42.0 + 8.0 * fx + 26.0 * fy;
            let mut b = 68.0 + 30.0 * fx - 10.0 * fy;
            // 右下暖色光晕
            let dx = fx - 0.76;
            let dy = fy - 0.82;
            let d = (dx * dx + dy * dy).sqrt();
            let glow = (1.0 - (d / 0.55).min(1.0)).powf(2.0) * 0.85;
            r = r + (255.0 - r) * glow * 0.65;
            g = g + (168.0 - g) * glow * 0.55;
            b = b + (102.0 - b) * glow * 0.35;
            let idx = ((y * w + x) * 4) as usize;
            bgra[idx] = b.clamp(0.0, 255.0) as u8;
            bgra[idx + 1] = g.clamp(0.0, 255.0) as u8;
            bgra[idx + 2] = r.clamp(0.0, 255.0) as u8;
            bgra[idx + 3] = 255;
        }
    }
    Thumb { width: w, height: h, bgra }
}

fn tooltip_text(running: bool, active_interval: u32) -> String {
    if running {
        format!("ChronoShot · 运行中（每 {}）", format_interval(active_interval))
    } else {
        "ChronoShot · 待机中".to_string()
    }
}
