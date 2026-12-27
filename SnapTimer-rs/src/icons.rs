//! 运行时软件光栅化应用 / 托盘图标（4x 超采样），输出 HICON。

use std::ffi::c_void;
use std::mem::size_of;

use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, GetDC, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

fn round_rect(x: f32, y: f32, rx: f32, ry: f32, rw: f32, rh: f32, rad: f32) -> bool {
    let cx = rx + rw * 0.5;
    let cy = ry + rh * 0.5;
    let hx = rw * 0.5 - rad;
    let hy = rh * 0.5 - rad;
    let dx = (x - cx).abs() - hx;
    let dy = (y - cy).abs() - hy;
    let ax = dx.max(0.0);
    let ay = dy.max(0.0);
    ax * ax + ay * ay <= rad * rad && (dx <= 0.0 || dy <= 0.0 || ax * ax + ay * ay <= rad * rad)
}

fn circle(x: f32, y: f32, cx: f32, cy: f32, r: f32) -> bool {
    let dx = x - cx;
    let dy = y - cy;
    dx * dx + dy * dy <= r * r
}

fn hex_rgb(v: u32) -> [f32; 3] {
    [((v >> 16) & 0xff) as f32 / 255.0, ((v >> 8) & 0xff) as f32 / 255.0, (v & 0xff) as f32 / 255.0]
}

fn blend_over(dst: &mut [f32; 4], src: [f32; 3], alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let out_a = a + dst[3] * (1.0 - a);
    if out_a <= 0.0 {
        return;
    }
    for i in 0..3 {
        dst[i] = (src[i] * a + dst[i] * dst[3] * (1.0 - a)) / out_a;
    }
    dst[3] = out_a;
}

/// 在 64x64 设计网格中采样一个点，返回直通 alpha 的 RGBA 颜色。
fn sample_logo(px: f32, py: f32, dot: bool, running: bool) -> Option<[f32; 4]> {
    // 采样点按 46x46 圆角区域外扩到 64 网格：整体稍微内缩，托盘小图标四周留 2px 空白
    let inset = 2.0f32;
    let scale = 60.0 / 64.0;
    let gx = (px - inset) / scale;
    let gy = (py - inset) / scale;
    if !round_rect(gx, gy, 0.0, 0.0, 64.0, 64.0, 15.0) && !(gx >= 0.0 && gx <= 64.0 && gy >= 0.0 && gy <= 64.0) {
        return None;
    }
    if gx < 0.0 || gx > 64.0 || gy < 0.0 || gy > 64.0 {
        return None;
    }
    let mut dst = [0.0f32; 4];

    let in_panel = round_rect(gx, gy, 0.0, 0.0, 64.0, 64.0, 15.0);
    if in_panel {
        // 面板渐变 #FFA552 -> #FF6A47 -> #EE3E6C，沿 (4,0) 到 (60,64)
        let t = ((gx - 4.0) * 56.0 + gy * 64.0) / (56.0 * 56.0 + 64.0 * 64.0);
        let t = t.clamp(0.0, 1.0);
        let c0 = hex_rgb(0xFFA552);
        let c1 = hex_rgb(0xFF6A47);
        let c2 = hex_rgb(0xEE3E6C);
        let col = if t < 0.48 {
            let k = t / 0.48;
            [c0[0] + (c1[0] - c0[0]) * k, c0[1] + (c1[1] - c0[1]) * k, c0[2] + (c1[2] - c0[2]) * k]
        } else {
            let k = (t - 0.48) / 0.52;
            [c1[0] + (c2[0] - c1[0]) * k, c1[1] + (c2[1] - c1[1]) * k, c1[2] + (c2[2] - c1[2]) * k]
        };
        blend_over(&mut dst, col, 1.0);
        // 左上高光
        let d = ((gx - 13.0).powi(2) + (gy - 4.0).powi(2)).sqrt();
        if d < 48.0 {
            blend_over(&mut dst, [1.0, 1.0, 1.0], 76.0 / 255.0 * (1.0 - d / 48.0));
        }
        // 底部暗部
        if gy > 40.0 {
            let k = ((gy - 40.0) / 24.0).clamp(0.0, 1.0);
            blend_over(&mut dst, hex_rgb(0x5A0A1E), 46.0 / 255.0 * k);
        }
    }

    // 相机
    let white = hex_rgb(0xFFFFFF);
    if round_rect(gx, gy, 23.0, 14.2, 18.0, 13.0, 4.6) {
        blend_over(&mut dst, white, 248.0 / 255.0);
    }
    if round_rect(gx, gy, 11.2, 21.2, 41.6, 29.0, 8.4) {
        blend_over(&mut dst, white, 248.0 / 255.0);
    }
    if circle(gx, gy, 32.0, 36.0, 8.1) {
        blend_over(&mut dst, hex_rgb(0xFF5D49), 1.0);
    }
    if circle(gx, gy, 32.0, 36.0, 5.2) {
        blend_over(&mut dst, hex_rgb(0xFFF8F3), 1.0);
    }
    if circle(gx, gy, 32.0, 36.0, 3.05) {
        blend_over(&mut dst, hex_rgb(0xFF6447), 1.0);
    }
    if circle(gx, gy, 30.6, 34.5, 1.05) {
        blend_over(&mut dst, white, 200.0 / 255.0);
    }
    if circle(gx, gy, 44.3, 27.4, 1.8) {
        blend_over(&mut dst, hex_rgb(0xFF5D49), 1.0);
    }

    // 状态圆点（托盘图标）
    if dot {
        if circle(gx, gy, 50.0, 51.0, 11.0) {
            blend_over(&mut dst, hex_rgb(0x0E121A), 1.0);
        }
        if circle(gx, gy, 50.0, 51.0, 7.2) {
            blend_over(&mut dst, hex_rgb(if running { 0x3ED9A4 } else { 0x98A3B6 }), 1.0);
        }
    }

    if dst[3] <= 0.001 {
        None
    } else {
        Some(dst)
    }
}

/// 渲染图标为 BGRA（直通 alpha，自顶向下）。
fn raster_logo(px: usize, dot: bool, running: bool) -> Vec<u8> {
    let ss = 4usize;
    let inv = 1.0f32 / ss as f32;
    let mut out = vec![0u8; px * px * 4];
    let unit = 64.0f32 / px as f32;
    for y in 0..px {
        for x in 0..px {
            let mut acc = [0.0f32; 4];
            for sy in 0..ss {
                for sx in 0..ss {
                    let gx = (x as f32 + (sx as f32 + 0.5) * inv) * unit;
                    let gy = (y as f32 + (sy as f32 + 0.5) * inv) * unit;
                    if let Some(c) = sample_logo(gx, gy, dot, running) {
                        // 预乘后累加
                        acc[0] += c[0] * c[3];
                        acc[1] += c[1] * c[3];
                        acc[2] += c[2] * c[3];
                        acc[3] += c[3];
                    }
                }
            }
            let n = (ss * ss) as f32;
            let a = acc[3] / n;
            let idx = (y * px + x) * 4;
            if a > 0.0001 {
                let r = (acc[0] / n / a).clamp(0.0, 1.0);
                let g = (acc[1] / n / a).clamp(0.0, 1.0);
                let b = (acc[2] / n / a).clamp(0.0, 1.0);
                out[idx] = (b * 255.0).round() as u8;
                out[idx + 1] = (g * 255.0).round() as u8;
                out[idx + 2] = (r * 255.0).round() as u8;
                out[idx + 3] = (a * 255.0).round() as u8;
            }
        }
    }
    out
}

fn rgba_to_hicon(px: usize, bgra_topdown: &[u8]) -> HICON {
    unsafe {
        let screen_dc = GetDC(None);
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: px as i32,
            biHeight: px as i32, // 自底向上
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let Ok(color) = CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = ReleaseDC(None, screen_dc);
            return HICON(0);
        };
        let dst = std::slice::from_raw_parts_mut(bits as *mut u8, px * px * 4);
        for row in 0..px {
            let src_row = px - 1 - row;
            dst[row * px * 4..(row + 1) * px * 4]
                .copy_from_slice(&bgra_topdown[src_row * px * 4..(src_row + 1) * px * 4]);
        }
        let mask_stride = ((px + 15) / 16) * 2;
        let mask = vec![0u8; mask_stride * px];
        let mask_bmp = CreateBitmap(px as i32, px as i32, 1, 1, Some(mask.as_ptr() as *const c_void));
        let info = ICONINFO {
            fIcon: windows::Win32::Foundation::BOOL(1),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color,
        };
        let icon = CreateIconIndirect(&info).unwrap_or(HICON(0));
        let _ = DeleteObject(HGDIOBJ(color.0));
        let _ = DeleteObject(HGDIOBJ(mask_bmp.0));
        let _ = ReleaseDC(None, screen_dc);
        icon
    }
}

/// 托盘图标：带右下角状态圆点（运行中为绿色，待机为灰色）。
pub fn render_tray_icon(px: u32, running: bool) -> HICON {
    let px = px.clamp(16, 128) as usize;
    rgba_to_hicon(px, &raster_logo(px, true, running))
}

/// 窗口 / 任务栏图标：不带状态圆点。
pub fn render_app_icon(px: u32) -> HICON {
    let px = px.clamp(16, 256) as usize;
    rgba_to_hicon(px, &raster_logo(px, false, false))
}
