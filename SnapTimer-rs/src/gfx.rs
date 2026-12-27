//! Direct2D + DirectWrite 绘制封装。

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::HDC;
use windows::core::Interface;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_END_CLOSED, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, ID2D1GradientStopCollection,
    ID2D1RenderTarget, ID2D1SolidColorBrush,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_GAMMA_2_2,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

pub const FONT_UI: &str = "Microsoft YaHei UI";
pub const FONT_NUM: &str = "Bahnschrift";

#[derive(Clone, Copy, Debug)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

pub fn hex(v: u32) -> Color {
    Color {
        r: ((v >> 16) & 0xff) as f32 / 255.0,
        g: ((v >> 8) & 0xff) as f32 / 255.0,
        b: (v & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

pub fn rgba(v: u32, alpha: f32) -> Color {
    let mut c = hex(v);
    c.a = alpha;
    c
}

impl Color {
    pub fn to_d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F { r: self.r, g: self.g, b: self.b, a: self.a }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn center_x(&self) -> f32 {
        self.x + self.w * 0.5
    }

    pub fn center_y(&self) -> f32 {
        self.y + self.h * 0.5
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }

    pub fn inset(&self, dx: f32, dy: f32) -> Self {
        Self { x: self.x + dx, y: self.y + dy, w: self.w - dx * 2.0, h: self.h - dy * 2.0 }
    }

    pub fn to_d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.x + self.w, bottom: self.y + self.h }
    }

    pub fn rounded(&self, radius: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT { rect: self.to_d2d(), radiusX: radius, radiusY: radius }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VAlign {
    Center,
}

pub struct Gfx {
    pub factory: ID2D1Factory,
    pub dwrite: IDWriteFactory,
    dc: ID2D1DCRenderTarget,
    pub rt: ID2D1RenderTarget,
}

impl Gfx {
    pub fn create_factories() -> Result<(ID2D1Factory, IDWriteFactory), String> {
        unsafe {
            let factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).map_err(|e| e.to_string())?;
            let dwrite: IDWriteFactory =
                DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).map_err(|e| e.to_string())?;
            Ok((factory, dwrite))
        }
    }

    /// 创建绑定到 GDI 设备上下文的 Direct2D 渲染目标：直接绘制到窗口表面，
    /// 不经过 DXGI 交换链，抓屏 / 远程桌面 / 虚拟机环境下都稳定可见。
    pub fn create(factory: &ID2D1Factory, dwrite: &IDWriteFactory, dpi: f32) -> Option<Self> {
        unsafe {
            let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let dc = factory.CreateDCRenderTarget(&rt_props).ok()?;
            let rt: ID2D1RenderTarget = dc.cast().ok()?;
            rt.SetDpi(dpi, dpi);
            let _ = rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
            let _ = rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            Some(Self { factory: factory.clone(), dwrite: dwrite.clone(), dc, rt })
        }
    }

    /// 每次绘制前把渲染目标绑定到窗口的客户区 HDC。
    pub fn bind(&self, hdc: HDC, width: i32, height: i32) -> bool {
        let rect = RECT { left: 0, top: 0, right: width.max(1), bottom: height.max(1) };
        unsafe { self.dc.BindDC(hdc, &rect).is_ok() }
    }

    pub fn begin(&self, clear: Color) {
        unsafe {
            self.rt.BeginDraw();
            let c = clear.to_d2d();
            self.rt.Clear(Some(&c));
        }
    }

    pub fn end(&mut self) -> bool {
        unsafe { self.rt.EndDraw(None, None).is_ok() }
    }

    // ---------------- 基础图元 ----------------

    fn solid(&self, color: Color) -> Option<ID2D1SolidColorBrush> {
        unsafe {
            let c = color.to_d2d();
            self.rt.CreateSolidColorBrush(&c, None).ok()
        }
    }

    fn stop_collection(&self, stops: &[(f32, Color)]) -> Option<ID2D1GradientStopCollection> {
        unsafe {
            let gs: Vec<D2D1_GRADIENT_STOP> = stops
                .iter()
                .map(|(pos, c)| D2D1_GRADIENT_STOP { position: *pos, color: c.to_d2d() })
                .collect();
            self.rt
                .CreateGradientStopCollection(&gs, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                .ok()
        }
    }

    #[allow(dead_code)]
    pub fn fill_rect(&self, rect: Rect, color: Color) {
        if let Some(b) = self.solid(color) {
            unsafe {
                let _ = self.rt.FillRectangle(&rect.to_d2d(), &b);
            }
        }
    }

    pub fn fill_rrect(&self, rect: Rect, radius: f32, color: Color) {
        if let Some(b) = self.solid(color) {
            unsafe {
                self.rt.FillRoundedRectangle(&rect.rounded(radius), &b);
            }
        }
    }

    pub fn stroke_rrect(&self, rect: Rect, radius: f32, color: Color, width: f32) {
        if let Some(b) = self.solid(color) {
            unsafe {
                self.rt.DrawRoundedRectangle(&rect.rounded(radius), &b, width, None);
            }
        }
    }

    pub fn fill_ellipse(&self, cx: f32, cy: f32, rx: f32, ry: f32, color: Color) {
        if let Some(b) = self.solid(color) {
            unsafe {
                let e = D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: rx, radiusY: ry };
                self.rt.FillEllipse(&e, &b);
            }
        }
    }

    pub fn stroke_ellipse(&self, cx: f32, cy: f32, rx: f32, ry: f32, color: Color, width: f32) {
        if let Some(b) = self.solid(color) {
            unsafe {
                let e = D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: rx, radiusY: ry };
                self.rt.DrawEllipse(&e, &b, width, None);
            }
        }
    }

    pub fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, color: Color, width: f32) {
        if let Some(b) = self.solid(color) {
            unsafe {
                let _ = self.rt.DrawLine(D2D_POINT_2F { x: x1, y: y1 }, D2D_POINT_2F { x: x2, y: y2 }, &b, width, None);
            }
        }
    }

    pub fn fill_rect_linear(&self, rect: Rect, start: (f32, f32), end: (f32, f32), stops: &[(f32, Color)]) {
        let Some(coll) = self.stop_collection(stops) else { return };
        unsafe {
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: start.0, y: start.1 },
                endPoint: D2D_POINT_2F { x: end.0, y: end.1 },
            };
            if let Ok(brush) = self.rt.CreateLinearGradientBrush(&props, None, &coll) {
                let _ = self.rt.FillRectangle(&rect.to_d2d(), &brush);
            }
        }
    }

    pub fn fill_rrect_linear(&self, rect: Rect, radius: f32, start: (f32, f32), end: (f32, f32), stops: &[(f32, Color)]) {
        let Some(coll) = self.stop_collection(stops) else { return };
        unsafe {
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: start.0, y: start.1 },
                endPoint: D2D_POINT_2F { x: end.0, y: end.1 },
            };
            if let Ok(brush) = self.rt.CreateLinearGradientBrush(&props, None, &coll) {
                self.rt.FillRoundedRectangle(&rect.rounded(radius), &brush);
            }
        }
    }

    pub fn fill_rect_radial(&self, rect: Rect, center: (f32, f32), radius: f32, stops: &[(f32, Color)]) {
        let Some(coll) = self.stop_collection(stops) else { return };
        unsafe {
            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: D2D_POINT_2F { x: center.0, y: center.1 },
                gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                radiusX: radius,
                radiusY: radius,
            };
            if let Ok(brush) = self.rt.CreateRadialGradientBrush(&props, None, &coll) {
                let _ = self.rt.FillRectangle(&rect.to_d2d(), &brush);
            }
        }
    }

    pub fn fill_circle_radial(&self, cx: f32, cy: f32, rx: f32, ry: f32, center: (f32, f32), radius: f32, stops: &[(f32, Color)]) {
        let Some(coll) = self.stop_collection(stops) else { return };
        unsafe {
            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: D2D_POINT_2F { x: center.0, y: center.1 },
                gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                radiusX: radius,
                radiusY: radius,
            };
            if let Ok(brush) = self.rt.CreateRadialGradientBrush(&props, None, &coll) {
                let e = D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: rx, radiusY: ry };
                self.rt.FillEllipse(&e, &brush);
            }
        }
    }

    pub fn fill_triangle(&self, p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), color: Color) {
        let Some(b) = self.solid(color) else { return };
        unsafe {
            let Ok(pg) = self.factory.CreatePathGeometry() else { return };
            let Ok(sink) = pg.Open() else { return };
            sink.BeginFigure(D2D_POINT_2F { x: p0.0, y: p0.1 }, D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(D2D_POINT_2F { x: p1.0, y: p1.1 });
            sink.AddLine(D2D_POINT_2F { x: p2.0, y: p2.1 });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            let _ = self.rt.FillGeometry(&pg, &b, None::<&windows::Win32::Graphics::Direct2D::ID2D1Brush>);
        }
    }

    /// 绘制一条粗的圆头线段（用于图标）。
    #[allow(dead_code)]
    pub fn stroke_line_round(&self, x1: f32, y1: f32, x2: f32, y2: f32, color: Color, width: f32) {
        self.line(x1, y1, x2, y2, color, width);
        self.fill_ellipse(x1, y1, width * 0.5, width * 0.5, color);
        self.fill_ellipse(x2, y2, width * 0.5, width * 0.5, color);
    }

    // ---------------- 文本 ----------------

    fn make_format(&self, family: &str, size: f32, weight: i32, halign: HAlign, valign: VAlign) -> Option<windows::Win32::Graphics::DirectWrite::IDWriteTextFormat> {
        unsafe {
            let fam = crate::platform::wide(family);
            let fmt = self
                .dwrite
                .CreateTextFormat(
                    PCWSTR(fam.as_ptr()),
                    None,
                    DWRITE_FONT_WEIGHT(weight),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("zh-cn"),
                )
                .ok()?;
            let _ = fmt.SetTextAlignment(match halign {
                HAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                HAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                HAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            let _ = valign;
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            Some(fmt)
        }
    }

    pub fn measure_text(&self, text: &str, family: &str, size: f32, weight: i32) -> f32 {
        measure_dwrite(&self.dwrite, text, family, size, weight)
    }

    pub fn fit_end(&self, text: &str, family: &str, size: f32, weight: i32, max_w: f32) -> String {
        if self.measure_text(text, family, size, weight) <= max_w {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        let mut lo = 0usize;
        let mut hi = chars.len();
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            let candidate: String = chars[..mid].iter().collect::<String>() + "…";
            if self.measure_text(&candidate, family, size, weight) <= max_w {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        chars[..lo].iter().collect::<String>() + "…"
    }

    pub fn fit_middle(&self, text: &str, family: &str, size: f32, weight: i32, max_w: f32) -> String {
        if self.measure_text(text, family, size, weight) <= max_w {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        let n = chars.len();
        if n <= 1 || self.measure_text("…", family, size, weight) > max_w {
            return "…".to_string();
        }
        // 优先保留尾部（文件夹名 / 文件名），再尽可能补充开头
        let mut lo = 0usize;
        let mut hi = n - 1;
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            let candidate: String = "…".to_string() + &chars[n - mid..].iter().collect::<String>();
            if self.measure_text(&candidate, family, size, weight) <= max_w {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let tail = lo;
        let tail_str: String = chars[n - tail..].iter().collect();
        let mut best = format!("…{}", tail_str);
        for head in 1..=(n - tail) {
            let head_str: String = chars[..head].iter().collect();
            let candidate = format!("{}…{}", head_str, tail_str);
            if self.measure_text(&candidate, family, size, weight) <= max_w {
                best = candidate;
            } else {
                break;
            }
        }
        best
    }

    pub fn draw_text(&self, text: &str, family: &str, size: f32, weight: i32, color: Color, rect: Rect, halign: HAlign, valign: VAlign) {
        if text.is_empty() {
            return;
        }
        unsafe {
            let Some(fmt) = self.make_format(family, size, weight, halign, valign) else { return };
            let units: Vec<u16> = text.encode_utf16().collect();
            // 保证行高足够，不被 DirectWrite 裁掉字形上下缘；同时保持垂直中心不变
            let min_h = size * 1.5;
            let (ly, lh) = if rect.h < min_h {
                (rect.center_y() - min_h * 0.5, min_h)
            } else {
                (rect.y, rect.h)
            };
            let Ok(layout) = self.dwrite.CreateTextLayout(&units, &fmt, rect.w.max(1.0), lh.max(1.0)) else { return };
            let Some(brush) = self.solid(color) else { return };
            let origin = D2D_POINT_2F { x: rect.x, y: ly };
            let _ = self.rt.DrawTextLayout(origin, &layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
    }

    // ---------------- 位图 ----------------

    /// 将 BGRA（直通 alpha）缩略图转成预乘 alpha 的位图，并按圆角裁剪透明。
    pub fn create_thumb_bitmap(&self, width: u32, height: u32, bgra: &[u8], radius_px: f32) -> Option<ID2D1Bitmap> {
        let n = (width * height) as usize;
        let mut pm = vec![0u8; n * 4];
        let ss = 4usize;
        let inv = 1.0 / ss as f32;
        for y in 0..height as usize {
            for x in 0..width as usize {
                let mut cov = 0.0f32;
                for sy in 0..ss {
                    for sx in 0..ss {
                        let fx = x as f32 + (sx as f32 + 0.5) * inv;
                        let fy = y as f32 + (sy as f32 + 0.5) * inv;
                        if rounded_contains(fx, fy, width as f32, height as f32, radius_px) {
                            cov += 1.0;
                        }
                    }
                }
                let a = cov / (ss * ss) as f32;
                let idx = (y * width as usize + x) * 4;
                let b = bgra[idx] as f32;
                let g = bgra[idx + 1] as f32;
                let r = bgra[idx + 2] as f32;
                pm[idx] = (b * a).round() as u8;
                pm[idx + 1] = (g * a).round() as u8;
                pm[idx + 2] = (r * a).round() as u8;
                pm[idx + 3] = (255.0 * a).round() as u8;
            }
        }
        unsafe {
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            self.rt
                .CreateBitmap(D2D_SIZE_U { width, height }, Some(pm.as_ptr() as *const core::ffi::c_void), width * 4, &props)
                .ok()
        }
    }

    pub fn draw_bitmap(&self, bitmap: &ID2D1Bitmap, dest: Rect) {
        unsafe {
            let rect = dest.to_d2d();
            let _ = self.rt.DrawBitmap(
                bitmap,
                Some(&rect as *const D2D_RECT_F),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }
}

fn rounded_contains(x: f32, y: f32, w: f32, h: f32, r: f32) -> bool {
    let r = r.min(w * 0.5).min(h * 0.5);
    let cx = x.clamp(r, w - r);
    let cy = y.clamp(r, h - r);
    let dx = x - cx;
    let dy = y - cy;
    dx * dx + dy * dy <= r * r
}

/// 独立的文本宽度测量（布局计算阶段也可使用）。
pub fn measure_dwrite(dwrite: &IDWriteFactory, text: &str, family: &str, size: f32, weight: i32) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    unsafe {
        let fam = crate::platform::wide(family);
        let Ok(fmt) = dwrite.CreateTextFormat(
            PCWSTR(fam.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT(weight),
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("zh-cn"),
        ) else {
            return 0.0;
        };
        let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        let units: Vec<u16> = text.encode_utf16().collect();
        let Ok(layout) = dwrite.CreateTextLayout(&units, &fmt, 8000.0, 400.0) else { return 0.0 };
        let mut metrics = windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
        if layout.GetMetrics(&mut metrics).is_ok() {
            metrics.widthIncludingTrailingWhitespace
        } else {
            0.0
        }
    }
}
