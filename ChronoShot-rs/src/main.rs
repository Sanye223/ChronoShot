#![windows_subsystem = "windows"]

mod app;
mod capture;
mod config;
mod gfx;
mod icons;
mod menu;
mod platform;
mod ui;

use std::mem::size_of;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW,
    GetSystemMetrics, GetWindowLongPtrW, LoadCursorW, PostMessageW, RegisterClassExW, SetForegroundWindow,
    SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, GWLP_USERDATA, HWND_TOPMOST,
    IDC_ARROW, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, SWP_NOACTIVATE, SWP_NOZORDER,
    SWP_SHOWWINDOW, SW_SHOW, WNDCLASSEXW, WS_EX_LAYERED, WS_POPUP,
};

use app::{App, TIMER_PREVIEW, TIMER_TICK};
use platform::WM_APP_SHOW;
use ui::{WIN_H, WIN_W};

const CLASS_NAME: &str = "ChronoShotRsMainWindow";
const WINDOW_TITLE: &str = "ChronoShot 定时截屏";

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
    if ptr.is_null() {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    } else {
        (*ptr).handle_message(hwnd, msg, wparam, lparam)
    }
}

fn parse_args() -> (Option<String>, Option<String>) {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut preview_state: Option<String> = None;
    let mut render_path: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--preview" if i + 1 < args.len() => {
                preview_state = Some(args[i + 1].clone());
                i += 2;
            }
            "--render-preview" if i + 1 < args.len() => {
                render_path = Some(args[i + 1].clone());
                i += 2;
            }
            _ => i += 1,
        }
    }
    (preview_state, render_path)
}

fn main() {
    platform::init_com();
    let (preview_state, render_path) = parse_args();
    let preview_mode = preview_state.is_some() || render_path.is_some();

    // 单实例：已有实例时唤回它的窗口后退出
    let _mutex = unsafe { CreateMutexW(None, false, w!("Local\\ChronoShot.Rs.SingleInstance.v1")) };
    if !preview_mode && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let class = platform::wide(CLASS_NAME);
        let existing = unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()) };
        if existing.0 != 0 {
            let _ = unsafe { PostMessageW(existing, WM_APP_SHOW, WPARAM(0), LPARAM(0)) };
        }
        return;
    }

    let (factory, dwrite) = match gfx::Gfx::create_factories() {
        Ok(v) => v,
        Err(_) => return,
    };

    let instance = platform::module_instance();
    unsafe {
        let class_w = platform::wide(CLASS_NAME);
        let big_cx = GetSystemMetrics(SM_CXICON).max(32);
        let big_cy = GetSystemMetrics(SM_CYICON).max(32);
        let small_cx = GetSystemMetrics(SM_CXSMICON).max(16);
        let small_cy = GetSystemMetrics(SM_CYSMICON).max(16);
        let icon_big = icons::render_app_icon(big_cx.max(big_cy) as u32);
        let icon_small = icons::render_app_icon(small_cx.max(small_cy) as u32);
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: HINSTANCE(instance.0),
            hIcon: icon_big,
            hCursor: cursor,
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(0),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(class_w.as_ptr()),
            hIconSm: icon_small,
        };
        if RegisterClassExW(&wc) == 0 {
            return;
        }

        let title_w = platform::wide(WINDOW_TITLE);
        // 以主屏 DPI 估算窗口初始像素尺寸（随后由 WM_DPICHANGED 校正）
        let probe_dpi = 96.0f32;
        let probe_w = (WIN_W * probe_dpi / 96.0).round() as i32;
        let probe_h = (WIN_H * probe_dpi / 96.0).round() as i32;
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let work = if GetMonitorInfoW(monitor, &mut mi).as_bool() {
            mi.rcWork
        } else {
            RECT { left: 0, top: 0, right: 1920, bottom: 1080 }
        };
        let x = work.left + ((work.right - work.left) - probe_w) / 2;
        let y = work.top + ((work.bottom - work.top) - probe_h) / 2;

        // 分层窗口：像素级 alpha，由应用自己绘制抗锯齿的 24 DIP 圆角（不再依赖 DWM 固定的 8 DIP 圆角）
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP,
            x,
            y,
            probe_w,
            probe_h,
            HWND(0),
            windows::Win32::UI::WindowsAndMessaging::HMENU(0),
            HINSTANCE(instance.0),
            None,
        );
        if hwnd.0 == 0 {
            return;
        }

        // 读取实际 DPI 后按物理像素校正窗口大小并居中
        let dpi = GetDpiForWindow(hwnd) as f32;
        let scale = if dpi >= 72.0 { dpi / 96.0 } else { 1.0 };
        let win_w = (WIN_W * scale).round() as i32;
        let win_h = (WIN_H * scale).round() as i32;
        let x = work.left + ((work.right - work.left) - win_w) / 2;
        let y = work.top + ((work.bottom - work.top) - win_h) / 2;
        let _ = SetWindowPos(
            hwnd,
            HWND(0),
            x,
            y,
            win_w,
            win_h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );

        let mut app = Box::new(App::new(hwnd, factory, dwrite, !preview_mode));
        if preview_mode {
            app.apply_preview_state(preview_state.as_deref().unwrap_or("idle"), render_path.clone());
        }
        let app_ptr = &mut *app as *mut App;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, app_ptr as isize);

        if preview_mode {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                y,
                win_w,
                win_h,
                SWP_SHOWWINDOW | SWP_NOACTIVATE,
            );
            let _ = SetForegroundWindow(hwnd);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(hwnd);
        }
        // 分层窗口需要应用主动提交第一帧
        app.invalidate();
        let _ = SetTimer(hwnd, TIMER_TICK, 100, None);
        if preview_mode && render_path.is_some() {
            let _ = SetTimer(hwnd, TIMER_PREVIEW, 700, None);
        }

        let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
        loop {
            let ret = GetMessageW(&mut msg, HWND(0), 0, 0);
            if ret.0 <= 0 {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // 让 Box 与资源在退出前自然释放
        drop(app);
    }
}
