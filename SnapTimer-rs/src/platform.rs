//! Win32 平台相关封装：托盘、通知、文件夹选择、剪贴板、时间与系统路径。

use std::mem::size_of;
use std::path::PathBuf;

use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{HGLOBAL, HWND};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED, CLSCTX_INPROC_SERVER,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::{
    FileOpenDialog, SHCreateItemFromParsingName, SHGetKnownFolderPath, ShellExecuteW,
    Shell_NotifyIconW, FOLDERID_Pictures, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS,
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_WARNING, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, HICON, SM_CXSMICON, SM_CYSMICON, SW_SHOWNORMAL,
};

pub const WM_TRAY: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;
pub const WM_APP_SHOW: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 2;

const TRAY_ID: u32 = 1;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn init_com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

pub fn known_pictures_folder() -> Option<PathBuf> {
    unsafe {
        let pw: PWSTR = SHGetKnownFolderPath(&FOLDERID_Pictures, Default::default(), None).ok()?;
        let text = pw.to_string().ok();
        CoTaskMemFree(Some(pw.0 as *const core::ffi::c_void));
        text.filter(|s| !s.is_empty()).map(PathBuf::from)
    }
}

pub fn open_with_shell(path: &std::path::Path) -> bool {
    unsafe {
        let target = wide(&path.to_string_lossy());
        let result = ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        result.0 as isize > 32
    }
}

/// 原生“选择文件夹”对话框（IFileOpenDialog + FOS_PICKFOLDERS）。
pub fn pick_folder(owner: HWND, initial: &str) -> Option<String> {
    unsafe {
        let dialog: windows::Win32::UI::Shell::IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        if let Ok(opts) = dialog.GetOptions() {
            let _ = dialog.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST);
        }
        if !initial.is_empty() {
            let w_init = wide(initial);
            if let Ok(item) = SHCreateItemFromParsingName::<PCWSTR, Option<&windows::Win32::System::Com::IBindCtx>, windows::Win32::UI::Shell::IShellItem>(
                PCWSTR(w_init.as_ptr()),
                None,
            ) {
                let _ = dialog.SetFolder(&item);
            }
        }
        if dialog.Show(owner).is_err() {
            return None;
        }
        let item = dialog.GetResult().ok()?;
        let pw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let text = pw.to_string().ok();
        CoTaskMemFree(Some(pw.0 as *const core::ffi::c_void));
        text.filter(|s| !s.is_empty())
    }
}

pub fn clipboard_text(owner: HWND) -> Option<String> {
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_err() {
            return None;
        }
        OpenClipboard(owner).ok()?;
        let handle = match GetClipboardData(CF_UNICODETEXT.0 as u32) {
            Ok(h) => h,
            Err(_) => {
                let _ = CloseClipboard();
                return None;
            }
        };
        let ptr = GlobalLock(HGLOBAL(handle.0 as *mut core::ffi::c_void)) as *const u16;
        let text = if ptr.is_null() {
            None
        } else {
            let mut len = 0usize;
            while *ptr.add(len) != 0 && len < 4096 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let _ = GlobalUnlock(HGLOBAL(handle.0 as *mut core::ffi::c_void));
            Some(String::from_utf16_lossy(slice))
        };
        let _ = CloseClipboard();
        text
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LocalTime {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

impl LocalTime {
    pub fn now() -> Self {
        unsafe {
            let st = GetLocalTime();
            Self {
                year: st.wYear,
                month: st.wMonth,
                day: st.wDay,
                hour: st.wHour,
                minute: st.wMinute,
                second: st.wSecond,
            }
        }
    }

    pub fn file_stamp(&self) -> String {
        format!(
            "{:04}{:02}{:02}_{:02}{:02}{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }

    pub fn friendly(&self) -> String {
        let now = Self::now();
        if now.year == self.year && now.month == self.month && now.day == self.day {
            format!("今天 {:02}:{:02}:{:02}", self.hour, self.minute, self.second)
        } else if now.year == self.year {
            format!("{:02}-{:02} {:02}:{:02}:{:02}", self.month, self.day, self.hour, self.minute, self.second)
        } else {
            format!("{:04}-{:02}-{:02} {:02}:{:02}", self.year, self.month, self.day, self.hour, self.minute)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TrayCommand {
    Show,
    Capture,
    Toggle,
    OpenFolder,
    Quit,
}

pub struct Tray {
    pub added: bool,
    hwnd: HWND,
    hicon_idle: HICON,
    hicon_running: HICON,
    current_running: bool,
}

impl Tray {
    pub fn new(hwnd: HWND) -> Self {
        unsafe {
            let cx = GetSystemMetrics(SM_CXSMICON).max(16);
            let cy = GetSystemMetrics(SM_CYSMICON).max(16);
            let size = cx.max(cy) as u32;
            let hicon_idle = crate::icons::render_tray_icon(size, false);
            let hicon_running = crate::icons::render_tray_icon(size, true);
            Self {
                added: false,
                hwnd,
                hicon_idle,
                hicon_running,
                current_running: false,
            }
        }
    }

    fn base_nid(&self, running: bool) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW::default();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = self.hwnd;
        nid.uID = TRAY_ID;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = if running { self.hicon_running } else { self.hicon_idle };
        nid
    }

    pub fn add(&mut self, tooltip: &str, running: bool) {
        if self.hicon_idle.0 == 0 {
            return;
        }
        let mut nid = self.base_nid(running);
        copy_wide(&mut nid.szTip, tooltip);
        self.current_running = running;
        unsafe {
            self.added = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
        }
    }

    pub fn update(&mut self, tooltip: &str, running: bool) {
        if self.hicon_idle.0 == 0 {
            return;
        }
        if !self.added {
            self.add(tooltip, running);
            return;
        }
        let mut nid = self.base_nid(running);
        copy_wide(&mut nid.szTip, tooltip);
        self.current_running = running;
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn remove(&mut self) {
        if self.added && self.hicon_idle.0 != 0 {
            let mut nid = NOTIFYICONDATAW::default();
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = self.hwnd;
            nid.uID = TRAY_ID;
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
        }
        self.added = false;
    }

    pub fn notify(&self, title: &str, body: &str, warning: bool) {
        if !self.added || self.hicon_idle.0 == 0 {
            return;
        }
        let mut nid = NOTIFYICONDATAW::default();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = self.hwnd;
        nid.uID = TRAY_ID;
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = if warning { NIIF_WARNING } else { NIIF_INFO };
        copy_wide(&mut nid.szInfoTitle, title);
        copy_wide(&mut nid.szInfo, body);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn destroy_icons(&mut self) {
        unsafe {
            if self.hicon_idle.0 != 0 {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyIcon(self.hicon_idle);
                self.hicon_idle = HICON(0);
            }
            if self.hicon_running.0 != 0 {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyIcon(self.hicon_running);
                self.hicon_running = HICON(0);
            }
        }
    }
}

fn copy_wide(dst: &mut [u16], text: &str) {
    dst.fill(0);
    for (i, unit) in text.encode_utf16().take(dst.len().saturating_sub(1)).enumerate() {
        dst[i] = unit;
    }
}

/// 返回当前进程模块句柄（HMODULE 与 HINSTANCE 在 Win32 中是同一类句柄）。
pub fn module_instance() -> windows::Win32::Foundation::HINSTANCE {
    unsafe {
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        let module = GetModuleHandleW(None).unwrap_or_default();
        windows::Win32::Foundation::HINSTANCE(module.0)
    }
}
