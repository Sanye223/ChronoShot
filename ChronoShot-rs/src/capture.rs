//! 全屏截图引擎：GDI BitBlt 抓取整个虚拟桌面（多显示器合并、物理像素），PNG 保存与缩略图。

use std::ffi::c_void;
use std::fs::{self, File};
use std::io::BufWriter;
use std::mem::size_of;
use std::path::{Path, PathBuf};

use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS,
    HGDIOBJ, SRCCOPY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

use crate::platform::LocalTime;

pub struct Captured {
    pub width: u32,
    pub height: u32,
    /// 自顶向下的 BGRA 像素
    pub bgra: Vec<u8>,
}

pub struct Thumb {
    pub width: u32,
    pub height: u32,
    /// BGRA（alpha = 255）
    pub bgra: Vec<u8>,
}

/// 抓取整个虚拟桌面（所有显示器拼成一张图），按物理像素输出。
pub fn capture_screen() -> Result<Captured, String> {
    unsafe {
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let height = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if width <= 0 || height <= 0 {
            return Err("无法获取屏幕尺寸".into());
        }

        let hdc_screen = GetDC(None);
        if hdc_screen.0 == 0 {
            return Err("无法连接屏幕设备".into());
        }
        let result = (|| -> Result<Captured, String> {
            let hdc_mem = CreateCompatibleDC(hdc_screen);
            if hdc_mem.0 == 0 {
                return Err("无法创建内存画布".into());
            }
            let cleanup_mem = |hdc: windows::Win32::Graphics::Gdi::HDC| {
                let _ = DeleteDC(hdc);
            };
            let hbitmap = CreateCompatibleBitmap(hdc_screen, width, height);
            if hbitmap.0 == 0 {
                cleanup_mem(hdc_mem);
                return Err("无法创建位图".into());
            }
            let old = SelectObject(hdc_mem, HGDIOBJ(hbitmap.0));
            let rop = windows::Win32::Graphics::Gdi::ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0);
            let blt = BitBlt(hdc_mem, 0, 0, width, height, hdc_screen, left, top, rop);
            if let Err(err) = blt {
                if !old.0 == 0 {
                    SelectObject(hdc_mem, old);
                }
                let _ = DeleteObject(HGDIOBJ(hbitmap.0));
                cleanup_mem(hdc_mem);
                return Err(format!("屏幕抓取失败：{}", err));
            }
            if !old.0 == 0 {
                SelectObject(hdc_mem, old);
            }

            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // 负数 = 自顶向下
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            let mut buffer = vec![0u8; (width as usize) * (height as usize) * 4];
            let scanned = GetDIBits(
                hdc_mem,
                hbitmap,
                0,
                height as u32,
                Some(buffer.as_mut_ptr() as *mut c_void),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            let _ = DeleteObject(HGDIOBJ(hbitmap.0));
            cleanup_mem(hdc_mem);
            if scanned == 0 {
                return Err("读取屏幕像素失败".into());
            }
            // 锁屏 / 熄屏时 GDI 往往返回全黑画面：跳过保存，下个周期重试
            if buffer.iter().all(|&b| b == 0) {
                return Err("屏幕画面全黑（可能处于锁屏或熄屏状态），已跳过保存".into());
            }
            Ok(Captured { width: width as u32, height: height as u32, bgra: buffer })
        })();
        let _ = ReleaseDC(None, hdc_screen);
        result
    }
}

/// 生成中心裁剪、双线性缩放的缩略图（BGRA），用于「最近一张截图」卡片。
pub fn make_thumbnail(cap: &Captured, tw: u32, th: u32) -> Thumb {
    let iw = cap.width as f32;
    let ih = cap.height as f32;
    let target_ratio = tw as f32 / th as f32;
    let source_ratio = iw / ih.max(1.0);
    let (crop_w, crop_h) = if source_ratio > target_ratio {
        (ih * target_ratio, ih)
    } else {
        (iw, iw / target_ratio)
    };
    let ox = (iw - crop_w) * 0.5;
    let oy = (ih - crop_h) * 0.5;
    let mut out = vec![0u8; (tw as usize) * (th as usize) * 4];
    for y in 0..th {
        let fy = oy + (y as f32 + 0.5) / th as f32 * crop_h - 0.5;
        let y0 = fy.floor().max(0.0) as i32;
        let y1 = (y0 + 1).min(cap.height as i32 - 1);
        let wy = (fy - y0 as f32).clamp(0.0, 1.0);
        for x in 0..tw {
            let fx = ox + (x as f32 + 0.5) / tw as f32 * crop_w - 0.5;
            let x0 = fx.floor().max(0.0) as i32;
            let x1 = (x0 + 1).min(cap.width as i32 - 1);
            let wx = (fx - x0 as f32).clamp(0.0, 1.0);
            let mut px = [0u8; 4];
            for c in 0..3 {
                let p00 = cap.bgra[((y0 * cap.width as i32 + x0) as usize) * 4 + c] as f32;
                let p10 = cap.bgra[((y0 * cap.width as i32 + x1) as usize) * 4 + c] as f32;
                let p01 = cap.bgra[((y1 * cap.width as i32 + x0) as usize) * 4 + c] as f32;
                let p11 = cap.bgra[((y1 * cap.width as i32 + x1) as usize) * 4 + c] as f32;
                let top_v = p00 + (p10 - p00) * wx;
                let bot_v = p01 + (p11 - p01) * wx;
                px[c] = (top_v + (bot_v - top_v) * wy).round().clamp(0.0, 255.0) as u8;
            }
            px[3] = 255;
            let idx = ((y * tw + x) as usize) * 4;
            out[idx..idx + 4].copy_from_slice(&px);
        }
    }
    Thumb { width: tw, height: th, bgra: out }
}

/// 生成不重复的截图路径：截屏_YYYYMMDD_HHMMSS.png。
pub fn build_path(folder: &Path, moment: &LocalTime) -> PathBuf {
    let stem = format!("截屏_{}", moment.file_stamp());
    let mut candidate = folder.join(format!("{}.png", stem));
    let mut index = 2;
    while candidate.exists() {
        candidate = folder.join(format!("{}_{}.png", stem, index));
        index += 1;
    }
    candidate
}

pub fn save_screenshot(cap: &Captured, folder: &str, moment: &LocalTime) -> Result<(PathBuf, u64), String> {
    let folder_path = Path::new(folder);
    fs::create_dir_all(folder_path).map_err(|e| format!("无法创建保存文件夹：{}", e))?;
    let path = build_path(folder_path, moment);

    let mut rgb = Vec::with_capacity(cap.bgra.len() / 4 * 3);
    for px in cap.bgra.chunks_exact(4) {
        rgb.push(px[2]);
        rgb.push(px[1]);
        rgb.push(px[0]);
    }
    let file = File::create(&path).map_err(|e| format!("无法创建截图文件：{}", e))?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), cap.width, cap.height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    // 游戏友好：固定 Up 滤波（跳过自适应滤波的逐行评估）+ flate2 级别 1。
    // 实测编码时间降到原来的约 1/10（合成 1440p 图 576ms → 51ms），体积只大约 10%
    // （2913KB → 3222KB），换来截屏瞬间的 CPU 占用大幅缩小、对前台游戏的干扰更小。
    encoder.set_deflate_compression(png::DeflateCompression::Level(1));
    encoder.set_filter(png::Filter::Up);
    let mut writer = encoder.write_header().map_err(|e| format!("写入 PNG 文件头失败：{}", e))?;
    writer.write_image_data(&rgb).map_err(|e| format!("写入 PNG 数据失败：{}", e))?;
    writer.finish().map_err(|e| format!("写入 PNG 结束块失败：{}", e))?;
    let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    Ok((path, size))
}

/// 把桌面截图中指定区域另存为 PNG（用于预览渲染验证）。
pub fn save_region_png(cap: &Captured, x: i32, y: i32, w: u32, h: u32, path: &Path) -> Result<(), String> {
    let x0 = x.clamp(0, cap.width as i32) as u32;
    let y0 = y.clamp(0, cap.height as i32) as u32;
    let w = w.min(cap.width - x0);
    let h = h.min(cap.height - y0);
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for row in y0..y0 + h {
        for col in x0..x0 + w {
            let idx = ((row * cap.width + col) * 4) as usize;
            rgb.push(cap.bgra[idx + 2]);
            rgb.push(cap.bgra[idx + 1]);
            rgb.push(cap.bgra[idx]);
        }
    }
    let file = File::create(path).map_err(|e| e.to_string())?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), w, h);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&rgb).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(())
}
