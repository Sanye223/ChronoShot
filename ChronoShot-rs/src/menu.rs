//! 自绘托盘右键菜单：深色圆角外观（对齐 Python 版 QMenu 样式），替代系统原生浅色菜单。
//!
//! 独立的 WS_POPUP 顶层窗口，使用 Direct2D 直接绘制：深色底 + 细边框 + 圆角高亮项 + 分隔线。

use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Factory;
use windows::Win32::Graphics::DirectWrite::IDWriteFactory;
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, HBRUSH, InvalidateRect, MonitorFromPoint, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetCursorPos, LoadCursorW,
    PostMessageW, RegisterClassExW, SetForegroundWindow, ShowWindow, CS_DROPSHADOW, HICON, HMENU,
    IDC_ARROW, SW_SHOW, WA_INACTIVE, WNDCLASSEXW, WM_ACTIVATE, WM_APP, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_PAINT, WM_RBUTTONDOWN, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use crate::gfx::{hex, measure_dwrite, Gfx, HAlign, Rect, VAlign, FONT_UI};
use crate::platform::{self, TrayCommand};

const CLASS_NAME: &str = "ChronoShotRsTrayMenu";
const WM_MOUSELEAVE: u32 = 0x02A3;

/// 通知主窗口“用户选择了托盘菜单项”，wparam 为命令编号。
pub const WM_MENU_CMD: u32 = WM_APP + 3;

// 与 Python 版 QMenu QSS 对齐的尺寸（DIP）
const ITEM_H: f32 = 31.0;
const SEP_H: f32 = 11.0;
const PAD: f32 = 6.0;
const TEXT_LEFT: f32 = 12.0;
const TEXT_RIGHT: f32 = 22.0;
const MIN_W: f32 = 150.0;

static CLASS_REGISTERED: AtomicBool = AtomicBool::new(false);

struct Entry {
    text: String,
    cmd: Option<TrayCommand>,
    rect: Rect,
}

struct MenuState {
    hwnd: HWND,
    owner: HWND,
    factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    gfx: Option<Gfx>,
    dpi: f32,
    scale: f32,
    entries: Vec<Entry>,
    w: f32,
    h: f32,
    hover: Option<usize>,
    tracking: bool,
}

thread_local! {
    static MENU: RefCell<Option<MenuState>> = RefCell::new(None);
}

fn id_of(cmd: TrayCommand) -> usize {
    match cmd {
        TrayCommand::Show => 1,
        TrayCommand::Capture => 2,
        TrayCommand::Toggle => 3,
        TrayCommand::OpenFolder => 4,
        TrayCommand::Quit => 5,
    }
}

pub fn command_from_id(id: u32) -> Option<TrayCommand> {
    match id {
        1 => Some(TrayCommand::Show),
        2 => Some(TrayCommand::Capture),
        3 => Some(TrayCommand::Toggle),
        4 => Some(TrayCommand::OpenFolder),
        5 => Some(TrayCommand::Quit),
        _ => None,
    }
}

/// 在鼠标位置弹出托盘菜单（不阻塞：菜单是独立窗口，选择后通过 WM_MENU_CMD 通知主窗口）。
pub fn show(owner: HWND, factory: &ID2D1Factory, dwrite: &IDWriteFactory, running: bool) {
    unsafe {
        // 已有一个菜单窗口时先关掉
        let prev = MENU.with(|c| c.borrow().as_ref().map(|s| s.hwnd));
        if let Some(h) = prev {
            let _ = DestroyWindow(h);
        }

        let toggle = if running { "停止定时截图" } else { "开始定时截图" };
        let items: [(&str, TrayCommand); 4] = [
            ("显示主界面", TrayCommand::Show),
            ("立即截一张", TrayCommand::Capture),
            (toggle, TrayCommand::Toggle),
            ("打开截图文件夹", TrayCommand::OpenFolder),
        ];
        let mut max_w = 0.0f32;
        for (label, _) in items.iter() {
            max_w = max_w.max(measure_dwrite(dwrite, label, FONT_UI, 12.0, 400));
        }
        let w = (max_w + TEXT_LEFT + TEXT_RIGHT + PAD * 2.0).ceil().max(MIN_W);

        let mut entries: Vec<Entry> = Vec::with_capacity(6);
        let mut y = PAD;
        for (label, cmd) in items.iter() {
            entries.push(Entry {
                text: (*label).to_string(),
                cmd: Some(*cmd),
                rect: Rect::new(PAD, y, w - PAD * 2.0, ITEM_H),
            });
            y += ITEM_H;
        }
        entries.push(Entry {
            text: String::new(),
            cmd: None,
            rect: Rect::new(PAD, y, w - PAD * 2.0, SEP_H),
        });
        y += SEP_H;
        entries.push(Entry {
            text: "退出".to_string(),
            cmd: Some(TrayCommand::Quit),
            rect: Rect::new(PAD, y, w - PAD * 2.0, ITEM_H),
        });
        y += ITEM_H;
        let h = y + PAD;

        if !CLASS_REGISTERED.load(Ordering::SeqCst) {
            let instance = platform::module_instance();
            let class_w = platform::wide(CLASS_NAME);
            let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_DROPSHADOW,
                lpfnWndProc: Some(menu_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: HINSTANCE(instance.0),
                hIcon: HICON(0),
                hCursor: cursor,
                hbrBackground: HBRUSH(0),
                lpszMenuName: PCWSTR::null(),
                lpszClassName: PCWSTR(class_w.as_ptr()),
                hIconSm: HICON(0),
            };
            if RegisterClassExW(&wc) == 0 {
                return;
            }
            CLASS_REGISTERED.store(true, Ordering::SeqCst);
        }

        let mut dpi = GetDpiForWindow(owner) as f32;
        if !dpi.is_finite() || dpi < 72.0 {
            dpi = 96.0;
        }
        let scale = dpi / 96.0;
        let pw = (w * scale).ceil() as i32;
        let ph = (h * scale).ceil() as i32;

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let work = if GetMonitorInfoW(monitor, &mut mi).as_bool() {
            mi.rcWork
        } else {
            RECT { left: 0, top: 0, right: 1920, bottom: 1080 }
        };
        // 贴着光标弹出：下方不够向上弹，右侧不够向左弹，再夹到工作区内
        let mut x = if pt.x + pw <= work.right { pt.x } else { pt.x - pw };
        let mut y = if pt.y + ph <= work.bottom { pt.y } else { pt.y - ph };
        x = x.clamp(work.left, (work.right - pw).max(work.left));
        y = y.clamp(work.top, (work.bottom - ph).max(work.top));

        let class_w = platform::wide(CLASS_NAME);
        let title_w = platform::wide("ChronoShot 托盘菜单");
        let instance = platform::module_instance();
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP,
            x,
            y,
            pw,
            ph,
            owner,
            HMENU(0),
            HINSTANCE(instance.0),
            None,
        );
        if hwnd.0 == 0 {
            return;
        }
        let pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const c_void,
            size_of::<windows::Win32::Graphics::Dwm::DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        MENU.with(|c| {
            *c.borrow_mut() = Some(MenuState {
                hwnd,
                owner,
                factory: factory.clone(),
                dwrite: dwrite.clone(),
                gfx: None,
                dpi,
                scale,
                entries,
                w,
                h,
                hover: None,
                tracking: false,
            });
        });
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(hwnd);
    }
}

unsafe extern "system" fn menu_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEMOVE => {
            on_mouse_move(hwnd, lparam);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            clear_hover(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            on_click(hwnd, lparam, None);
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            on_key(hwnd, wparam.0 as u32);
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wparam.0 as u32 & 0xFFFF) == WA_INACTIVE {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_NCDESTROY => {
            MENU.with(|c| {
                let _ = c.borrow_mut().take();
            });
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        if rc.right > 0 && rc.bottom > 0 {
            MENU.with(|cell| {
                let mut guard = cell.borrow_mut();
                if let Some(st) = guard.as_mut() {
                    if st.gfx.is_none() {
                        st.gfx = Gfx::create(&st.factory, &st.dwrite, st.dpi);
                    }
                    if let Some(mut gfx) = st.gfx.take() {
                        if gfx.bind(hdc, rc.right, rc.bottom) {
                            draw(st, &mut gfx);
                            if gfx.end() {
                                st.gfx = Some(gfx);
                            }
                        } else {
                            st.gfx = Some(gfx);
                        }
                    }
                }
            });
        }
        let _ = EndPaint(hwnd, &ps);
    }
}

fn draw(st: &MenuState, gfx: &mut Gfx) {
    let w = st.w;
    let h = st.h;
    // 底色与 Python 版 QMenu 一致：背景 #161C27，边框 #2C3648，圆角 10，内边距 6
    gfx.begin(hex(0x161C27));
    gfx.fill_rrect(Rect::new(0.0, 0.0, w, h), 10.0, hex(0x161C27));
    gfx.stroke_rrect(Rect::new(0.5, 0.5, w - 1.0, h - 1.0), 10.0, hex(0x2C3648), 1.0);
    for (i, e) in st.entries.iter().enumerate() {
        if e.cmd.is_none() {
            // 分隔线：1px #2A3344，左右各留 8px 边距
            let cy = e.rect.center_y();
            gfx.fill_rect(Rect::new(e.rect.x + 8.0, cy - 0.5, e.rect.w - 16.0, 1.0), hex(0x2A3344));
            continue;
        }
        let hovered = st.hover == Some(i);
        if hovered {
            gfx.fill_rrect(e.rect, 6.0, hex(0x232C3B));
        }
        let color = if hovered { hex(0xFFFFFF) } else { hex(0xE7EBF3) };
        gfx.draw_text(
            &e.text,
            FONT_UI,
            12.0,
            400,
            color,
            Rect::new(e.rect.x + TEXT_LEFT, e.rect.y, e.rect.w - TEXT_LEFT - 4.0, e.rect.h),
            HAlign::Left,
            VAlign::Center,
        );
    }
}

fn local_point(lparam: LPARAM, scale: f32) -> (f32, f32) {
    let x = (lparam.0 & 0xFFFF) as u16 as i16 as f32 / scale;
    let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32 / scale;
    (x, y)
}

fn on_mouse_move(hwnd: HWND, lparam: LPARAM) {
    let mut invalidate = false;
    MENU.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(st) = guard.as_mut() else { return };
        let (lx, ly) = local_point(lparam, st.scale);
        let hit = st
            .entries
            .iter()
            .position(|e| e.cmd.is_some() && e.rect.contains(lx, ly));
        if hit != st.hover {
            st.hover = hit;
            invalidate = true;
        }
        if !st.tracking {
            st.tracking = true;
            let mut tme = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
        }
    });
    if invalidate {
        unsafe {
            let _ = InvalidateRect(hwnd, None, false);
        }
    }
}

fn clear_hover(hwnd: HWND) {
    let mut invalidate = false;
    MENU.with(|cell| {
        let mut guard = cell.borrow_mut();
        if let Some(st) = guard.as_mut() {
            st.tracking = false;
            if st.hover.take().is_some() {
                invalidate = true;
            }
        }
    });
    if invalidate {
        unsafe {
            let _ = InvalidateRect(hwnd, None, false);
        }
    }
}

/// 点击（或回车激活）菜单项：把命令异步通知给主窗口后关闭菜单。
fn activate_entry(hwnd: HWND, index: Option<usize>) {
    let mut target: Option<(HWND, TrayCommand)> = None;
    MENU.with(|cell| {
        let guard = cell.borrow();
        if let Some(st) = guard.as_ref() {
            if let Some(i) = index {
                if let Some(cmd) = st.entries.get(i).and_then(|e| e.cmd) {
                    target = Some((st.owner, cmd));
                }
            }
        }
    });
    if let Some((owner, cmd)) = target {
        unsafe {
            let _ = PostMessageW(owner, WM_MENU_CMD, WPARAM(id_of(cmd)), LPARAM(0));
        }
    }
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

fn on_click(hwnd: HWND, lparam: LPARAM, forced: Option<usize>) {
    if let Some(i) = forced {
        activate_entry(hwnd, Some(i));
        return;
    }
    let index = MENU.with(|cell| {
        let guard = cell.borrow();
        let Some(st) = guard.as_ref() else { return None };
        let (lx, ly) = local_point(lparam, st.scale);
        st.entries
            .iter()
            .position(|e| e.cmd.is_some() && e.rect.contains(lx, ly))
    });
    match index {
        Some(i) => activate_entry(hwnd, Some(i)),
        None => unsafe {
            let _ = DestroyWindow(hwnd);
        },
    }
}

fn on_key(hwnd: HWND, vk: u32) {
    match vk {
        0x1B => {
            // Esc：关闭
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        0x0D => {
            // Enter：激活当前高亮项
            let hover = MENU.with(|cell| cell.borrow().as_ref().and_then(|s| s.hover));
            if let Some(i) = hover {
                activate_entry(hwnd, Some(i));
            }
        }
        0x28 | 0x26 => {
            // Down / Up：在可选菜单项之间循环移动高亮
            let mut invalidate = false;
            MENU.with(|cell| {
                let mut guard = cell.borrow_mut();
                let Some(st) = guard.as_mut() else { return };
                let selectable: Vec<usize> = st
                    .entries
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e.cmd.is_some())
                    .map(|(i, _)| i)
                    .collect();
                if selectable.is_empty() {
                    return;
                }
                let next = match st.hover.and_then(|h| selectable.iter().position(|&i| i == h)) {
                    Some(pos) => {
                        let n = selectable.len();
                        let np = if vk == 0x28 { (pos + 1) % n } else { (pos + n - 1) % n };
                        selectable[np]
                    }
                    None => {
                        if vk == 0x28 {
                            selectable[0]
                        } else {
                            selectable[selectable.len() - 1]
                        }
                    }
                };
                if st.hover != Some(next) {
                    st.hover = Some(next);
                    invalidate = true;
                }
            });
            if invalidate {
                unsafe {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
        }
        _ => {}
    }
}
