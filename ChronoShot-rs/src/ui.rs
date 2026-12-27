//! 界面布局与绘制：使用 Direct2D / DirectWrite 复刻 Python 版的深色卡片界面。

use std::time::Instant;

use windows::Win32::Graphics::DirectWrite::IDWriteFactory;

use crate::app::{App, ToastKind};
use crate::config::{format_clock, format_interval, max_auto_stop_value, PRESETS, UNIT_MINUTES};
use crate::gfx::{
    hex, measure_dwrite, rgba, Color, Gfx, HAlign, Rect, VAlign, FONT_NUM, FONT_UI,
};

pub const WIN_W: f32 = 532.0;
pub const WIN_H: f32 = 724.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    None,
    Close,
    Minimize,
    Primary,
    Secondary,
    Minus,
    Plus,
    Edit,
    Segment(usize),
    Preset(usize),
    Toggle,
    AutoStopToggle,
    AutoStopMinus,
    AutoStopEdit,
    AutoStopPlus,
    AutoStopSegment(usize),
    Browse,
    OpenFolder,
    Latest,
}

#[derive(Clone, Copy, Debug)]
pub struct ChipLayout {
    pub rect: Rect,
    pub value: i32,
    pub unit: u8,
}

pub struct Layout {
    pub close: Rect,
    pub minimize: Rect,
    pub pill: Rect,
    pub hero: Rect,
    pub interval: Rect,
    pub folder: Rect,
    pub latest: Rect,
    pub primary: Rect,
    pub secondary: Rect,
    pub stepper: Rect,
    pub minus: Rect,
    pub edit: Rect,
    pub plus: Rect,
    pub segmented: Rect,
    pub seg_cells: [Rect; 2],
    pub chips: Vec<ChipLayout>,
    pub toggle: Rect,
    pub auto_stop: Rect,
    pub auto_stop_toggle: Rect,
    pub auto_stop_stepper: Rect,
    pub auto_stop_unitbox: Rect,
    pub auto_stop_segments: [Rect; 2],
    pub auto_stop_minus: Rect,
    pub auto_stop_edit: Rect,
    pub auto_stop_plus: Rect,
    pub field: Rect,
    pub browse: Rect,
    pub open_folder: Rect,
}

impl Layout {
    pub fn compute(dwrite: &IDWriteFactory) -> Self {
        let x0 = 24.0f32;
        let w = 484.0f32;
        let right = x0 + w; // 508
        let close = Rect::new(right - 30.0, 24.0, 30.0, 30.0);
        let minimize = Rect::new(close.x - 30.0, 24.0, 30.0, 30.0);
        let pill_w = (13.0 + 7.0 + 7.0 + measure_dwrite(dwrite, "待机中", FONT_UI, 12.0, 600) + 14.0).max(64.0).ceil();
        let pill = Rect::new(minimize.x - 6.0 - pill_w, 25.0, pill_w, 28.0);

        let hero = Rect::new(x0, 74.0, w, 144.0);
        let interval = Rect::new(x0, 230.0, w, 130.0);
        let folder = Rect::new(x0, 372.0, w, 76.0);
        let auto_stop = Rect::new(x0, 460.0, w, 84.0);
        let latest = Rect::new(x0, 650.0, w, 56.0);
        let primary = Rect::new(x0, 590.0, w - 10.0 - 142.0, 48.0);
        let secondary = Rect::new(primary.right() + 10.0, 590.0, 142.0, 48.0);
        let toggle = Rect::new(26.0, 556.0, 38.0, 22.0);

        // “限时自动停止”卡片内部：左侧开关，右侧小时步进框，最右为“小时”。
        let auto_stop_toggle = Rect::new(auto_stop.x + 18.0, auto_stop.y + 44.0, 38.0, 22.0);
        let auto_stop_unitbox = Rect::new(right - 18.0 - 64.0, auto_stop.y + 41.0, 64.0, 32.0);
        let auto_stop_stepper = Rect::new(auto_stop_unitbox.x - 6.0 - 90.0, auto_stop.y + 41.0, 90.0, 32.0);
        let auto_stop_minus = Rect::new(auto_stop_stepper.x + 3.0, auto_stop_stepper.y + 3.0, 26.0, 26.0);
        let auto_stop_edit = Rect::new(auto_stop_minus.right(), auto_stop_stepper.y + 3.0, 32.0, 26.0);
        let auto_stop_plus = Rect::new(auto_stop_edit.right(), auto_stop_stepper.y + 3.0, 26.0, 26.0);
        let unit_cell_w = (auto_stop_unitbox.w - 6.0) / 2.0;
        let auto_stop_segments = [
            Rect::new(auto_stop_unitbox.x + 3.0, auto_stop_unitbox.y + 3.0, unit_cell_w, auto_stop_unitbox.h - 6.0),
            Rect::new(auto_stop_unitbox.x + 3.0 + unit_cell_w, auto_stop_unitbox.y + 3.0, unit_cell_w, auto_stop_unitbox.h - 6.0),
        ];

        let ix = x0 + 18.0; // 42
        let iy = interval.y + 13.0; // 243
        let cy = iy + 18.0 + 8.0; // 269
        let stepper = Rect::new(ix, cy, 146.0, 42.0);
        let minus = Rect::new(stepper.x + 4.0, stepper.y + 4.0, 34.0, 34.0);
        let edit = Rect::new(minus.x + 34.0, stepper.y + 5.0, 66.0, 32.0);
        let plus = Rect::new(edit.x + 66.0, stepper.y + 4.0, 34.0, 34.0);
        let segmented = Rect::new(stepper.right() + 8.0, cy, 130.0, 42.0);
        let cell_w = (segmented.w - 6.0) / 2.0;
        let seg_cells = [
            Rect::new(segmented.x + 3.0, segmented.y + 3.0, cell_w, segmented.h - 6.0),
            Rect::new(segmented.x + 3.0 + cell_w, segmented.y + 3.0, cell_w, segmented.h - 6.0),
        ];
        let mut chips = Vec::new();
        let mut cx = ix;
        let chips_y = cy + 42.0 + 8.0; // 319
        for &(value, unit) in PRESETS.iter() {
            let label = if unit == UNIT_MINUTES { format!("{} 分钟", value) } else { format!("{} 秒", value) };
            let text_w = measure_dwrite(dwrite, &label, FONT_UI, 12.0, 500);
            let chip_w = (text_w + 24.0).ceil();
            chips.push(ChipLayout { rect: Rect::new(cx, chips_y, chip_w, 24.0), value, unit });
            cx += chip_w + 6.0;
        }

        let field = Rect::new(folder.x + 16.0, 404.0, 456.0, 34.0);
        let open_folder = Rect::new(field.right() - 4.0 - 42.0, field.y + 5.0, 42.0, 24.0);
        let browse = Rect::new(open_folder.x - 2.0 - 42.0, field.y + 5.0, 42.0, 24.0);

        Self {
            close,
            minimize,
            pill,
            hero,
            interval,
            folder,
            latest,
            primary,
            secondary,
            stepper,
            minus,
            edit,
            plus,
            segmented,
            seg_cells,
            chips,
            toggle,
            auto_stop,
            auto_stop_toggle,
            auto_stop_stepper,
            auto_stop_unitbox,
            auto_stop_segments,
            auto_stop_minus,
            auto_stop_edit,
            auto_stop_plus,
            field,
            browse,
            open_folder,
        }
    }

    pub fn hit(&self, x: f32, y: f32) -> Hit {
        if self.close.contains(x, y) {
            return Hit::Close;
        }
        if self.minimize.contains(x, y) {
            return Hit::Minimize;
        }
        if self.primary.contains(x, y) {
            return Hit::Primary;
        }
        if self.secondary.contains(x, y) {
            return Hit::Secondary;
        }
        if self.minus.contains(x, y) {
            return Hit::Minus;
        }
        if self.plus.contains(x, y) {
            return Hit::Plus;
        }
        if self.edit.contains(x, y) {
            return Hit::Edit;
        }
        if self.seg_cells[0].contains(x, y) {
            return Hit::Segment(0);
        }
        if self.seg_cells[1].contains(x, y) {
            return Hit::Segment(1);
        }
        for (i, chip) in self.chips.iter().enumerate() {
            if chip.rect.contains(x, y) {
                return Hit::Preset(i);
            }
        }
        if self.toggle.contains(x, y) {
            return Hit::Toggle;
        }
        if self.auto_stop_toggle.contains(x, y) {
            return Hit::AutoStopToggle;
        }
        if self.auto_stop_minus.contains(x, y) {
            return Hit::AutoStopMinus;
        }
        if self.auto_stop_edit.contains(x, y) {
            return Hit::AutoStopEdit;
        }
        if self.auto_stop_plus.contains(x, y) {
            return Hit::AutoStopPlus;
        }
        if self.auto_stop_segments[0].contains(x, y) {
            return Hit::AutoStopSegment(0);
        }
        if self.auto_stop_segments[1].contains(x, y) {
            return Hit::AutoStopSegment(1);
        }
        if self.browse.contains(x, y) {
            return Hit::Browse;
        }
        if self.open_folder.contains(x, y) {
            return Hit::OpenFolder;
        }
        if self.latest.contains(x, y) {
            return Hit::Latest;
        }
        Hit::None
    }
}

// ----------------------------------------------------------------------------
// 小图标（24x24 网格）
// ----------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub enum Glyph {
    Play,
    Stop,
    Camera,
    Folder,
    Plus,
    Minus,
    Image,
    ChevronRight,
}

fn glyph_line(gfx: &Gfx, x1: f32, y1: f32, x2: f32, y2: f32, color: Color, w: f32, round: bool) {
    gfx.line(x1, y1, x2, y2, color, w);
    if round {
        gfx.fill_ellipse(x1, y1, w * 0.5, w * 0.5, color);
        gfx.fill_ellipse(x2, y2, w * 0.5, w * 0.5, color);
    }
}

pub fn draw_glyph(gfx: &Gfx, glyph: Glyph, x: f32, y: f32, size: f32, color: Color, stroke: f32) {
    let s = size / 24.0;
    let px = |v: f32| x + v * s;
    let py = |v: f32| y + v * s;
    let w = stroke * s;
    match glyph {
        Glyph::Play => {
            gfx.fill_triangle((px(8.6), py(5.8)), (px(18.6), py(12.0)), (px(8.6), py(18.2)), color);
            for (vx, vy) in [(8.9f32, 6.4f32), (18.2, 12.0), (8.9, 17.6)] {
                gfx.fill_ellipse(px(vx), py(vy), 1.55 * s, 1.55 * s, color);
            }
        }
        Glyph::Stop => {
            gfx.fill_rrect(Rect::new(px(7.0), py(7.0), 10.0 * s, 10.0 * s), 2.6 * s, color);
        }
        Glyph::Camera => {
            gfx.stroke_rrect(Rect::new(px(3.1), py(7.3), 17.8 * s, 12.2 * s), 3.4 * s, color, w);
            glyph_line(gfx, px(8.4), py(7.3), px(9.6), py(4.9), color, w, true);
            glyph_line(gfx, px(9.6), py(4.9), px(14.4), py(4.9), color, w, true);
            glyph_line(gfx, px(14.4), py(4.9), px(15.6), py(7.3), color, w, true);
            gfx.stroke_ellipse(px(12.0), py(13.4), 3.55 * s, 3.55 * s, color, w);
        }
        Glyph::Folder => {
            gfx.stroke_rrect(Rect::new(px(3.0), py(8.8), 18.0 * s, 10.8 * s), 2.8 * s, color, w);
            glyph_line(gfx, px(4.0), py(8.9), px(5.5), py(5.7), color, w, true);
            glyph_line(gfx, px(5.5), py(5.7), px(9.2), py(5.7), color, w, true);
            glyph_line(gfx, px(9.2), py(5.7), px(11.0), py(8.9), color, w, true);
        }
        Glyph::Plus => {
            glyph_line(gfx, px(12.0), py(5.2), px(12.0), py(18.8), color, w, true);
            glyph_line(gfx, px(5.2), py(12.0), px(18.8), py(12.0), color, w, true);
        }
        Glyph::Minus => {
            glyph_line(gfx, px(5.2), py(12.0), px(18.8), py(12.0), color, w, true);
        }
        Glyph::Image => {
            gfx.stroke_rrect(Rect::new(px(3.2), py(4.6), 17.6 * s, 14.8 * s), 3.2 * s, color, w);
            gfx.fill_ellipse(px(8.4), py(9.4), 1.5 * s, 1.5 * s, color);
            let pts = [(4.8f32, 17.0f32), (9.6, 12.2), (13.2, 15.6), (16.2, 12.8), (19.4, 16.0)];
            for pair in pts.windows(2) {
                glyph_line(gfx, px(pair[0].0), py(pair[0].1), px(pair[1].0), py(pair[1].1), color, w, true);
            }
        }
        Glyph::ChevronRight => {
            glyph_line(gfx, px(9.6), py(5.8), px(15.8), py(12.0), color, w, true);
            glyph_line(gfx, px(15.8), py(12.0), px(9.6), py(18.2), color, w, true);
        }
    }
}

fn draw_brand(gfx: &Gfx, x: f32, y: f32, size: f32) {
    let s = size / 64.0;
    let r = |v: f32| v * s;
    let panel = Rect::new(x, y, size, size);
    gfx.fill_rrect_linear(
        panel,
        15.0 * s,
        (x + 4.0 * s, y),
        (x + 60.0 * s, y + 64.0 * s),
        &[(0.0, hex(0xFFA552)), (0.48, hex(0xFF6A47)), (1.0, hex(0xEE3E6C))],
    );
    // 柔和左上高光
    gfx.fill_circle_radial(
        x + 13.0 * s,
        y + 8.0 * s,
        14.0 * s,
        9.0 * s,
        (x + 15.0 * s, y + 8.0 * s),
        13.0 * s,
        &[(0.0, rgba(0xFFFFFF, 0.30)), (1.0, rgba(0xFFFFFF, 0.0))],
    );
    // 相机
    let white = rgba(0xFFFFFF, 248.0 / 255.0);
    gfx.fill_rrect(Rect::new(x + 23.0 * s, y + 14.2 * s, 18.0 * s, 13.0 * s), 4.6 * s, white);
    gfx.fill_rrect(Rect::new(x + 11.2 * s, y + 21.2 * s, 41.6 * s, 29.0 * s), 8.4 * s, white);
    let lx = x + 32.0 * s;
    let ly = y + 36.0 * s;
    gfx.fill_ellipse(lx, ly, r(8.1), r(8.1), hex(0xFF5D49));
    gfx.fill_ellipse(lx, ly, r(5.2), r(5.2), hex(0xFFF8F3));
    gfx.fill_ellipse(lx, ly, r(3.05), r(3.05), hex(0xFF6447));
    gfx.fill_ellipse(x + 30.6 * s, y + 34.5 * s, r(1.05), r(1.05), rgba(0xFFFFFF, 200.0 / 255.0));
    gfx.fill_ellipse(x + 44.3 * s, y + 27.4 * s, r(1.8), r(1.8), hex(0xFF5D49));
}

// ----------------------------------------------------------------------------
// 主渲染
// ----------------------------------------------------------------------------

fn tx(gfx: &Gfx, text: &str, family: &str, size: f32, weight: i32, color: Color, rect: Rect, h: HAlign, v: VAlign) {
    gfx.draw_text(text, family, size, weight, color, rect, h, v);
}

pub fn render(app: &App, gfx: &mut Gfx) {
    let enabled = !app.running;
    let now = Instant::now();
    gfx.begin(hex(0x0C1017));

    // ---------------- 根背景 ----------------
    let whole = Rect::new(0.0, 0.0, WIN_W, WIN_H);
    gfx.fill_rect_linear(
        whole,
        (0.0, 0.0),
        (WIN_W * 0.35, WIN_H),
        &[(0.0, hex(0x161C28)), (0.45, hex(0x111620)), (1.0, hex(0x0C1017))],
    );
    gfx.fill_rect_radial(
        whole,
        (WIN_W - 70.0, -40.0),
        300.0,
        &[(0.0, rgba(0xFF6B45, 34.0 / 255.0)), (0.55, rgba(0xFF6B45, 9.0 / 255.0)), (1.0, rgba(0xFF6B45, 0.0))],
    );
    gfx.fill_rect_radial(
        whole,
        (-40.0, WIN_H + 30.0),
        260.0,
        &[(0.0, rgba(0x5870FF, 20.0 / 255.0)), (1.0, rgba(0x5870FF, 0.0))],
    );
    gfx.stroke_rrect(Rect::new(0.5, 0.5, WIN_W - 1.0, WIN_H - 1.0), 24.0, rgba(0xFFFFFF, 22.0 / 255.0), 1.0);

    // ---------------- 标题栏 ----------------
    draw_brand(gfx, 24.0, 19.0, 40.0);
    tx(gfx, "ChronoShot", FONT_UI, 20.0, 600, hex(0xF5F7FB), Rect::new(75.0, 17.0, 180.0, 27.0), HAlign::Left, VAlign::Center);
    tx(gfx, "定时截屏 · 全屏自动截图，安静保存每一次画面", FONT_UI, 11.0, 400, hex(0x7E8A9E), Rect::new(75.0, 43.0, 280.0, 16.0), HAlign::Left, VAlign::Center);

    draw_status_pill(app, gfx, now);
    draw_window_button(app, gfx, &app.layout.close, true);
    draw_window_button(app, gfx, &app.layout.minimize, false);

    // ---------------- 主卡片（倒计时） ----------------
    draw_hero(app, gfx, now);

    // ---------------- 截图间隔 ----------------
    draw_interval(app, gfx, enabled);

    // ---------------- 保存位置 ----------------
    draw_folder(app, gfx);

    // ---------------- 限时自动停止 ----------------
    draw_auto_stop(app, gfx, enabled);

    // ---------------- 托盘选项 ----------------
    draw_toggle_row(app, gfx, enabled);

    // ---------------- 操作按钮 ----------------
    draw_primary_button(app, gfx);
    draw_secondary_button(app, gfx);

    // ---------------- 最近截图 ----------------
    draw_latest(app, gfx);

    // ---------------- Toast ----------------
    draw_toast(app, gfx);

    // ---------------- 悬停提示（最顶层） ----------------
    draw_tooltip(app, gfx);
}

fn draw_status_pill(app: &App, gfx: &Gfx, now: Instant) {
    let rect = app.layout.pill;
    let (bg, border, text_color, dot) = if app.running {
        (hex(0x163B3A), rgba(0x2E7C6A, 150.0 / 255.0), hex(0x74E8C2), hex(0x3ED9A4))
    } else {
        (hex(0x1A212D), hex(0x2B3546), hex(0xA1ACBD), hex(0x738095))
    };
    gfx.fill_rrect(rect, rect.h * 0.5, bg);
    gfx.stroke_rrect(Rect::new(rect.x + 0.5, rect.y + 0.5, rect.w - 1.0, rect.h - 1.0), (rect.h - 1.0) * 0.5, border, 1.0);
    let cx = rect.x + 17.0;
    let cy = rect.center_y();
    if app.running {
        let _ = now;
        let wave = ((app.pulse_phase * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2).sin() + 1.0) * 0.5;
        gfx.fill_ellipse(cx, cy, 5.0 + 2.6 * wave, 5.0 + 2.6 * wave, rgba(0x3ED9A4, 18.0 / 255.0 + 70.0 / 255.0 * (1.0 - wave)));
    }
    gfx.fill_ellipse(cx, cy, 3.4, 3.4, dot);
    let label = if app.running { "运行中" } else { "待机中" };
    tx(gfx, label, FONT_UI, 12.0, 600, text_color, Rect::new(rect.x + 28.0, rect.y, rect.w - 34.0, rect.h), HAlign::Left, VAlign::Center);
}

fn draw_window_button(app: &App, gfx: &Gfx, rect: &Rect, is_close: bool) {
    let hit = if is_close { Hit::Close } else { Hit::Minimize };
    let hover = app.hover == hit;
    let pressed = app.pressed == Some(hit) && hover;
    let circle = rect.inset(1.0, 1.0);
    if hover {
        let fill = if is_close {
            if pressed { hex(0xD93B48) } else { hex(0xE5484D) }
        } else {
            rgba(0xFFFFFF, if pressed { 34.0 / 255.0 } else { 22.0 / 255.0 })
        };
        gfx.fill_ellipse(circle.center_x(), circle.center_y(), circle.w * 0.5, circle.h * 0.5, fill);
    }
    let color = if hover && is_close {
        hex(0xFFFFFF)
    } else if hover {
        hex(0xE7ECF4)
    } else {
        hex(0x97A3B6)
    };
    let cx = rect.center_x();
    let cy = rect.center_y();
    if is_close {
        glyph_line(gfx, cx - 4.6, cy - 4.6, cx + 4.6, cy + 4.6, color, 1.7, true);
        glyph_line(gfx, cx + 4.6, cy - 4.6, cx - 4.6, cy + 4.6, color, 1.7, true);
    } else {
        glyph_line(gfx, cx - 5.0, cy + 3.0, cx + 5.0, cy + 3.0, color, 1.7, true);
    }
}

fn draw_hero(app: &App, gfx: &Gfx, now: Instant) {
    let r = app.layout.hero;
    // 卡片背景渐变
    gfx.fill_rrect_linear(
        r,
        18.0,
        (r.x, r.y),
        (r.x + r.w * 0.55, r.y + r.h),
        &[(0.0, hex(0x1D2534)), (0.55, hex(0x161D2A)), (1.0, hex(0x121823))],
    );
    // 右上角暖色光晕（沿圆角形状填充）
    gfx.fill_rrect_linear(
        r,
        18.0,
        (r.right(), r.y),
        (r.right() - 230.0, r.y + 150.0),
        &[(0.0, rgba(0xFF7046, 0.26)), (0.42, rgba(0xFF5A50, 0.08)), (1.0, rgba(0xFF5A50, 0.0))],
    );
    gfx.stroke_rrect(Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 18.0, hex(0x303B4E), 1.0);

    // 内容
    let running = app.running;
    let (clock, hint, hint_color, progress, urgent): (String, String, Color, f32, bool) = if running {
        let remaining = app.next_due.map(|d| d.saturating_duration_since(now).as_secs_f64()).unwrap_or(0.0);
        let interval = app.active_interval.max(1) as f64;
        let progress = (1.0 - (remaining / interval).clamp(0.0, 1.0)).clamp(0.0, 1.0) as f32;
        let clock = format_clock((remaining - 1e-6).ceil().max(0.0));
        let urgent = remaining <= 5.0;
        let (hint, hint_color) = if let Some(err) = &app.last_error {
            (format!("上次截图失败，下个周期自动重试：{}", err), hex(0xFF5F6D))
        } else {
            (format!("每 {} 截取一次 · 截图瞬间自动隐藏窗口", format_interval(app.active_interval)), hex(0xA4AEBF))
        };
        (clock, hint, hint_color, progress, urgent)
    } else if let Some(secs) = app.current_interval_seconds() {
        (
            format_clock(secs as f64),
            "开始后会立即截取第一张，之后按间隔自动循环".to_string(),
            hex(0x707B8E),
            0.0,
            false,
        )
    } else {
        ("--:--".to_string(), "请输入 1 以上的整数".to_string(), hex(0xFF5F6D), 0.0, false)
    };

    let label = if running { "距离下次截图" } else { "截图间隔" };
    tx(gfx, label, FONT_UI, 12.0, 600, hex(0x95A2B7), Rect::new(r.x + 22.0, r.y + 15.0, 220.0, 20.0), HAlign::Left, VAlign::Center);
    if running {
        let lw = gfx.measure_text(label, FONT_UI, 12.0, 600);
        let pill = Rect::new(r.x + 22.0 + lw + 10.0, r.y + 17.0, 40.0, 16.0);
        gfx.fill_rrect(pill, 8.0, rgba(0x3ED9A4, 30.0 / 255.0));
        tx(gfx, "LIVE", FONT_UI, 9.5, 600, hex(0x6FE5BD), pill, HAlign::Center, VAlign::Center);
    }

    let clock_color = if running {
        if urgent { hex(0xFFB491) } else { hex(0xFFFFFF) }
    } else if clock == "--:--" {
        hex(0xFF8D98)
    } else {
        hex(0xF5F7FB)
    };
    tx(gfx, &clock, FONT_NUM, 50.0, 600, clock_color, Rect::new(r.x + 21.0, r.y + 32.0, r.w - 150.0, 62.0), HAlign::Left, VAlign::Center);

    // 右侧统计
    let div_x = r.right() - 124.0;
    gfx.line(div_x, r.y + 26.0, div_x, r.y + 80.0, rgba(0xFFFFFF, 20.0 / 255.0), 1.0);
    tx(gfx, "已保存", FONT_UI, 11.5, 400, hex(0x8C99AD), Rect::new(r.right() - 116.0, r.y + 17.0, 94.0, 18.0), HAlign::Right, VAlign::Center);
    let count_text = app.session_count.to_string();
    let count_w = gfx.measure_text(&count_text, FONT_NUM, 34.0, 600);
    let suffix_w = gfx.measure_text("张", FONT_UI, 12.0, 400);
    let num_x = r.right() - 22.0 - suffix_w - 4.0 - count_w;
    tx(gfx, &count_text, FONT_NUM, 34.0, 600, hex(0xF3F6FB), Rect::new(num_x, r.y + 36.0, count_w + 10.0, 42.0), HAlign::Left, VAlign::Center);
    tx(gfx, "张", FONT_UI, 12.0, 400, hex(0x8C99AD), Rect::new(r.right() - 22.0 - suffix_w - 2.0, r.y + 53.0, suffix_w + 4.0, 24.0), HAlign::Right, VAlign::Center);

    // 提示
    let hint_fitted = gfx.fit_end(&hint, FONT_UI, 12.0, 400, r.w - 44.0);
    tx(gfx, &hint_fitted, FONT_UI, 12.0, 400, hint_color, Rect::new(r.x + 22.0, r.y + 99.0, r.w - 44.0, 20.0), HAlign::Left, VAlign::Center);

    // 进度条
    let bar = Rect::new(r.x + 22.0, r.y + r.h - 17.0, r.w - 44.0, 5.0);
    gfx.fill_rrect(bar, 2.5, rgba(0xFFFFFF, 18.0 / 255.0));
    if running && progress > 0.0005 {
        let fw = bar.w * progress;
        let fill = Rect::new(bar.x, bar.y, fw, bar.h);
        gfx.fill_rrect_linear(
            fill,
            2.5,
            (bar.x, bar.y),
            (bar.right(), bar.y),
            &[(0.0, hex(0xFF8F45)), (0.6, hex(0xFF6B45)), (1.0, hex(0xF2436B))],
        );
        if fw > bar.h {
            gfx.fill_ellipse(bar.x + fw - bar.h * 0.5, bar.y + bar.h * 0.5, 2.2, 2.2, rgba(0xFFFFFF, 215.0 / 255.0));
        }
    }
}

fn draw_interval(app: &App, gfx: &Gfx, enabled: bool) {
    let r = app.layout.interval;
    gfx.fill_rrect(r, 16.0, hex(0x171D28));
    gfx.stroke_rrect(Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 16.0, hex(0x283142), 1.0);

    let ix = r.x + 18.0;
    let iy = r.y + 13.0;
    tx(gfx, "截图间隔", FONT_UI, 13.0, 600, hex(0xCBD4E2), Rect::new(ix, iy - 2.0, 120.0, 22.0), HAlign::Left, VAlign::Center);
    let range = if app.unit == UNIT_MINUTES { "最长 7 天" } else { "最长 24 小时" };
    tx(gfx, range, FONT_UI, 11.5, 400, hex(0x536074), Rect::new(r.right() - 230.0, iy - 2.0, 212.0, 22.0), HAlign::Right, VAlign::Center);

    // 步进输入框
    let sb = app.layout.stepper;
    gfx.fill_rrect(sb, 12.0, if enabled { hex(0x0A0D13) } else { hex(0x0C1016) });
    gfx.stroke_rrect(Rect::new(sb.x + 0.5, sb.y + 0.5, sb.w - 1.0, sb.h - 1.0), 12.0, if enabled { hex(0x232B3A) } else { hex(0x1A2130) }, 1.0);

    for (rect, hit, glyph) in [(&app.layout.minus, Hit::Minus, Glyph::Minus), (&app.layout.plus, Hit::Plus, Glyph::Plus)] {
        let hover = enabled && app.hover == hit;
        if hover {
            let pressed = app.pressed == Some(hit);
            gfx.fill_ellipse(rect.center_x(), rect.center_y(), 16.0, 16.0, rgba(0xFFFFFF, if pressed { 26.0 / 255.0 } else { 16.0 / 255.0 }));
        }
        let color = if !enabled {
            hex(0x445064)
        } else if hover {
            hex(0xFFFFFF)
        } else {
            hex(0xC9D3E2)
        };
        draw_glyph(gfx, glyph, rect.center_x() - 8.0, rect.center_y() - 8.0, 16.0, color, 2.2);
    }

    // 数字输入
    let er = app.layout.edit;
    let edit_color = if enabled { hex(0xF5F7FB) } else { hex(0x5B677B) };
    let ed = &app.interval_edit;
    let text_w = gfx.measure_text(&ed.text, FONT_NUM, 23.0, 600);
    let text_x = er.center_x() - text_w * 0.5;
    let show_caret = ed.focused && !ed.select_all;
    if ed.focused && ed.select_all && !ed.text.is_empty() {
        gfx.fill_rrect(Rect::new(text_x - 3.0, er.y + 4.0, text_w + 6.0, er.h - 8.0), 5.0, rgba(0xFF6B45, 0.78));
    }
    tx(gfx, &ed.text, FONT_NUM, 23.0, 600, edit_color, Rect::new(er.x, er.y, er.w, er.h), HAlign::Center, VAlign::Center);
    if show_caret {
        let visible = (ed.caret_reset.elapsed().as_millis() / 530) % 2 == 0;
        if visible {
            let prefix: String = ed.text.chars().take(ed.caret).collect();
            let prefix_w = gfx.measure_text(&prefix, FONT_NUM, 23.0, 600);
            let cx = text_x + prefix_w + 0.8;
            gfx.fill_rrect(Rect::new(cx, er.y + 5.0, 1.6, er.h - 10.0), 0.8, hex(0xFF8A55));
        }
    }

    // 单位分段
    let sg = app.layout.segmented;
    gfx.fill_rrect(sg, 12.0, if enabled { hex(0x0A0D13) } else { hex(0x0C1016) });
    gfx.stroke_rrect(Rect::new(sg.x + 0.5, sg.y + 0.5, sg.w - 1.0, sg.h - 1.0), 12.0, if enabled { hex(0x232B3A) } else { hex(0x1A2130) }, 1.0);
    let idx = app.unit as usize;
    let thumb = app.layout.seg_cells[idx];
    if enabled {
        gfx.fill_rrect_linear(
            thumb,
            9.0,
            (thumb.x, thumb.y),
            (thumb.right(), thumb.bottom()),
            &[(0.0, hex(0x323E53)), (1.0, hex(0x283347))],
        );
        gfx.stroke_rrect(Rect::new(thumb.x + 0.5, thumb.y + 0.5, thumb.w - 1.0, thumb.h - 1.0), 9.0, hex(0x43526B), 1.0);
    } else {
        gfx.fill_rrect(thumb, 9.0, hex(0x1A2230));
        gfx.stroke_rrect(Rect::new(thumb.x + 0.5, thumb.y + 0.5, thumb.w - 1.0, thumb.h - 1.0), 9.0, hex(0x263146), 1.0);
    }
    for (i, label) in ["秒", "分钟"].iter().enumerate() {
        let cell = app.layout.seg_cells[i];
        let hover_seg = enabled && app.hover == Hit::Segment(i);
        let color = if i == idx {
            if enabled { hex(0xFFFFFF) } else { hex(0x76839A) }
        } else if hover_seg {
            hex(0xC9D3E3)
        } else if enabled {
            hex(0x7F8CA1)
        } else {
            hex(0x4F5B6E)
        };
        tx(gfx, label, FONT_UI, 12.5, 600, color, cell, HAlign::Center, VAlign::Center);
    }

    // 右侧汇总
    let summary = match app.value {
        Some(_) => format!("= {}", format_interval(app.current_interval_seconds().unwrap_or(1))),
        None => "请输入有效数字".to_string(),
    };
    let sy = app.layout.stepper.y;
    tx(gfx, &summary, FONT_UI, 11.5, 400, hex(0x707B8E), Rect::new(r.right() - 170.0, sy, 152.0, 42.0), HAlign::Right, VAlign::Center);

    // 预设
    for (i, chip) in app.layout.chips.iter().enumerate() {
        let checked = app.value == Some(chip.value) && app.unit == chip.unit;
        let hovered = enabled && app.hover == Hit::Preset(i);
        let label = if chip.unit == UNIT_MINUTES { format!("{} 分钟", chip.value) } else { format!("{} 秒", chip.value) };
        let (bg, border, color) = if !enabled {
            (hex(0x11161E), hex(0x1C2330), hex(0x4B5668))
        } else if checked {
            let bg = if hovered { rgba(0xFF6B45, 0.19) } else { rgba(0xFF6B45, 0.145) };
            let border = if hovered { rgba(0xFF6B45, 0.85) } else { rgba(0xFF6B45, 0.70) };
            let color = if hovered { hex(0xFFC0A6) } else { hex(0xFFAD8D) };
            (bg, border, color)
        } else if hovered {
            (hex(0x1B2330), hex(0x364257), hex(0xE7ECF4))
        } else {
            (hex(0x141A24), hex(0x232C3B), hex(0x96A1B4))
        };
        let cr = chip.rect;
        gfx.fill_rrect(cr, 12.0, bg);
        gfx.stroke_rrect(Rect::new(cr.x + 0.5, cr.y + 0.5, cr.w - 1.0, cr.h - 1.0), 11.5, border, 1.0);
        tx(gfx, &label, FONT_UI, 12.0, 500, color, cr, HAlign::Center, VAlign::Center);
    }
}

fn draw_folder(app: &App, gfx: &Gfx) {
    let r = app.layout.folder;
    gfx.fill_rrect(r, 16.0, hex(0x171D28));
    gfx.stroke_rrect(Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 16.0, hex(0x283142), 1.0);
    tx(gfx, "保存位置", FONT_UI, 13.0, 600, hex(0xCBD4E2), Rect::new(r.x + 18.0, r.y + 8.0, 120.0, 20.0), HAlign::Left, VAlign::Center);
    tx(gfx, "PNG · 截屏_日期_时间", FONT_UI, 11.0, 400, hex(0x536074), Rect::new(r.right() - 230.0, r.y + 8.0, 212.0, 20.0), HAlign::Right, VAlign::Center);

    let f = app.layout.field;
    gfx.fill_rrect(f, 10.0, hex(0x0A0D13));
    gfx.stroke_rrect(Rect::new(f.x + 0.5, f.y + 0.5, f.w - 1.0, f.h - 1.0), 10.0, hex(0x232B3A), 1.0);
    draw_glyph(gfx, Glyph::Folder, f.x + 10.0, f.center_y() - 7.5, 15.0, hex(0x8492A8), 1.9);

    let path_avail = (app.layout.browse.x - 8.0) - (f.x + 33.0);
    let fitted = gfx.fit_middle(&app.folder, FONT_UI, 12.5, 400, path_avail.max(40.0));
    tx(gfx, &fitted, FONT_UI, 12.5, 400, hex(0xDCE2EC), Rect::new(f.x + 33.0, f.y, path_avail, f.h), HAlign::Left, VAlign::Center);

    // 更改 / 打开
    let enabled = !app.running;
    for (rect, hit, label, on) in [
        (&app.layout.browse, Hit::Browse, "更改", enabled),
        (&app.layout.open_folder, Hit::OpenFolder, "打开", true),
    ] {
        let hover = on && app.hover == hit;
        if hover {
            gfx.fill_rrect(*rect, 8.0, hex(0x232C3B));
        }
        let color = if !on {
            hex(0x4F5A6C)
        } else if hover {
            hex(0xFFFFFF)
        } else {
            hex(0xA4AEBF)
        };
        tx(gfx, label, FONT_UI, 12.0, 400, color, *rect, HAlign::Center, VAlign::Center);
    }
}

fn draw_auto_stop(app: &App, gfx: &Gfx, enabled: bool) {
    let l = &app.layout;
    let r = l.auto_stop;
    gfx.fill_rrect(r, 16.0, hex(0x171D28));
    gfx.stroke_rrect(Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 16.0, hex(0x283142), 1.0);
    tx(gfx, "限时自动停止", FONT_UI, 13.0, 600, hex(0xCBD4E2), Rect::new(r.x + 18.0, r.y + 8.0, 160.0, 20.0), HAlign::Left, VAlign::Center);

    let now = Instant::now();
    let (status, status_color) = if app.running {
        if app.auto_stop_enabled {
            match app.auto_stop_remaining_seconds(now) {
                Some(secs) => (format!("还剩 {}", format_clock(secs.ceil())), hex(0xFFB491)),
                None => ("未开启".to_string(), hex(0x536074)),
            }
        } else {
            ("未开启".to_string(), hex(0x536074))
        }
    } else if app.auto_stop_value.is_none() {
        (format!("请输入 1–{} 的整数", max_auto_stop_value(app.auto_stop_unit)), hex(0xFF5F6D))
    } else {
        ("最长 30 天".to_string(), hex(0x536074))
    };
    tx(gfx, &status, FONT_UI, 11.5, 400, status_color, Rect::new(r.right() - 250.0, r.y + 8.0, 232.0, 20.0), HAlign::Right, VAlign::Center);

    // 开关（与“开始后自动最小化到托盘”同款）
    let tr = l.auto_stop_toggle;
    let hover_toggle = enabled && app.hover == Hit::AutoStopToggle;
    let track = Rect::new(tr.x + 1.0, tr.y + 2.0, tr.w - 2.0, tr.h - 4.0);
    if app.auto_stop_enabled {
        gfx.fill_rrect_linear(
            track,
            9.0,
            (track.x, track.y),
            (track.x, track.bottom()),
            &[(0.0, hex(0xFF8F45)), (1.0, hex(0xFF6B45))],
        );
    } else {
        gfx.fill_rrect(track, 9.0, if enabled { hex(0x273143) } else { hex(0x1B2331) });
    }
    if hover_toggle {
        gfx.stroke_rrect(Rect::new(track.x + 0.5, track.y + 0.5, track.w - 1.0, track.h - 1.0), 9.0, rgba(0xFFFFFF, 55.0 / 255.0), 1.0);
    }
    let offset = if app.auto_stop_enabled { 1.0 } else { 0.0 };
    let knob_x = track.x + 5.0 + 8.0 + (track.w - 10.0 - 16.0) * offset;
    gfx.fill_ellipse(knob_x, tr.center_y() + 0.8, 8.4, 8.4, rgba(0x000000, 45.0 / 255.0));
    let knob_color = if !enabled {
        if app.auto_stop_enabled { hex(0xE1E7F0) } else { hex(0x98A3B5) }
    } else {
        hex(0xFFFFFF)
    };
    gfx.fill_ellipse(knob_x, tr.center_y(), 8.0, 8.0, knob_color);

    tx(
        gfx,
        "到达设定时长后自动停止定时截图",
        FONT_UI,
        12.0,
        400,
        hex(0x98A4B8),
        Rect::new(tr.right() + 9.0, tr.y - 2.0, 250.0, tr.h + 4.0),
        HAlign::Left,
        VAlign::Center,
    );

    // 时长步进输入框 + 小时 / 分钟单位分段
    let sb = l.auto_stop_stepper;
    gfx.fill_rrect(sb, 10.0, if enabled { hex(0x0A0D13) } else { hex(0x0C1016) });
    gfx.stroke_rrect(Rect::new(sb.x + 0.5, sb.y + 0.5, sb.w - 1.0, sb.h - 1.0), 10.0, if enabled { hex(0x232B3A) } else { hex(0x1A2130) }, 1.0);

    for (rect, hit, glyph) in [
        (&l.auto_stop_minus, Hit::AutoStopMinus, Glyph::Minus),
        (&l.auto_stop_plus, Hit::AutoStopPlus, Glyph::Plus),
    ] {
        let hover = enabled && app.hover == hit;
        if hover {
            let pressed = app.pressed == Some(hit);
            gfx.fill_ellipse(rect.center_x(), rect.center_y(), 12.5, 12.5, rgba(0xFFFFFF, if pressed { 26.0 / 255.0 } else { 16.0 / 255.0 }));
        }
        let color = if !enabled {
            hex(0x445064)
        } else if hover {
            hex(0xFFFFFF)
        } else {
            hex(0xC9D3E2)
        };
        draw_glyph(gfx, glyph, rect.center_x() - 6.0, rect.center_y() - 6.0, 12.0, color, 2.0);
    }

    let er = l.auto_stop_edit;
    let ed = &app.auto_stop_edit;
    let edit_color = if enabled { hex(0xF5F7FB) } else { hex(0x5B677B) };
    let text_w = gfx.measure_text(&ed.text, FONT_NUM, 16.5, 600);
    let text_x = er.center_x() - text_w * 0.5;
    if ed.focused && ed.select_all && !ed.text.is_empty() {
        gfx.fill_rrect(Rect::new(text_x - 2.0, er.y + 3.0, text_w + 4.0, er.h - 6.0), 4.0, rgba(0xFF6B45, 0.78));
    }
    tx(gfx, &ed.text, FONT_NUM, 16.5, 600, edit_color, er, HAlign::Center, VAlign::Center);
    if ed.focused && !ed.select_all {
        let visible = (ed.caret_reset.elapsed().as_millis() / 530) % 2 == 0;
        if visible {
            let prefix: String = ed.text.chars().take(ed.caret).collect();
            let prefix_w = gfx.measure_text(&prefix, FONT_NUM, 16.5, 600);
            let cx = text_x + prefix_w + 0.6;
            gfx.fill_rrect(Rect::new(cx, er.y + 4.0, 1.4, er.h - 8.0), 0.7, hex(0xFF8A55));
        }
    }

    // 小时 / 分钟单位分段
    let ub = l.auto_stop_unitbox;
    gfx.fill_rrect(ub, 10.0, if enabled { hex(0x0A0D13) } else { hex(0x0C1016) });
    gfx.stroke_rrect(Rect::new(ub.x + 0.5, ub.y + 0.5, ub.w - 1.0, ub.h - 1.0), 10.0, if enabled { hex(0x232B3A) } else { hex(0x1A2130) }, 1.0);
    let idx = app.auto_stop_unit as usize;
    let chosen = l.auto_stop_segments[idx.min(1)];
    if enabled {
        gfx.fill_rrect_linear(
            chosen,
            8.0,
            (chosen.x, chosen.y),
            (chosen.right(), chosen.bottom()),
            &[(0.0, hex(0x323E53)), (1.0, hex(0x283347))],
        );
        gfx.stroke_rrect(Rect::new(chosen.x + 0.5, chosen.y + 0.5, chosen.w - 1.0, chosen.h - 1.0), 8.0, hex(0x43526B), 1.0);
    } else {
        gfx.fill_rrect(chosen, 8.0, hex(0x1A2230));
        gfx.stroke_rrect(Rect::new(chosen.x + 0.5, chosen.y + 0.5, chosen.w - 1.0, chosen.h - 1.0), 8.0, hex(0x263146), 1.0);
    }
    for (i, label) in ["小时", "分钟"].iter().enumerate() {
        let cell = l.auto_stop_segments[i];
        let hover = enabled && app.hover == Hit::AutoStopSegment(i);
        let color = if i == idx {
            if enabled { hex(0xFFFFFF) } else { hex(0x76839A) }
        } else if hover {
            hex(0xC9D3E3)
        } else if enabled {
            hex(0x7F8CA1)
        } else {
            hex(0x4F5B6E)
        };
        tx(gfx, label, FONT_UI, 11.0, 600, color, cell, HAlign::Center, VAlign::Center);
    }
}

fn draw_toggle_row(app: &App, gfx: &Gfx, enabled: bool) {
    let r = app.layout.toggle;
    let hover = enabled && app.hover == Hit::Toggle;
    let cy = r.center_y();
    let track = Rect::new(r.x + 1.0, r.y + 2.0, r.w - 2.0, r.h - 4.0);
    if enabled && app.minimize_on_start {
        gfx.fill_rrect_linear(
            track,
            9.0,
            (track.x, track.y),
            (track.x, track.bottom()),
            &[(0.0, hex(0xFF8F45)), (1.0, hex(0xFF6B45))],
        );
    } else {
        gfx.fill_rrect(track, 9.0, if enabled { hex(0x273143) } else { hex(0x1B2331) });
    }
    if hover {
        gfx.stroke_rrect(Rect::new(track.x + 0.5, track.y + 0.5, track.w - 1.0, track.h - 1.0), 9.0, rgba(0xFFFFFF, 55.0 / 255.0), 1.0);
    }
    let offset = if app.minimize_on_start { 1.0 } else { 0.0 };
    let knob_x = track.x + 5.0 + 8.0 + (track.w - 10.0 - 16.0) * offset;
    gfx.fill_ellipse(knob_x, cy + 0.8, 8.4, 8.4, rgba(0x000000, 45.0 / 255.0));
    gfx.fill_ellipse(knob_x, cy, 8.0, 8.0, if enabled { hex(0xFFFFFF) } else { hex(0x98A3B5) });

    tx(
        gfx,
        "开始后自动最小化到托盘，避免截到本窗口",
        FONT_UI,
        12.0,
        400,
        hex(0x98A4B8),
        Rect::new(r.right() + 9.0, r.y, 386.0, r.h),
        HAlign::Left,
        VAlign::Center,
    );
}

fn draw_button_content(gfx: &Gfx, rect: &Rect, label: &str, glyph: Option<(Glyph, f32)>, glyph_color: Color, text_color: Color) {
    let text_w = gfx.measure_text(label, FONT_UI, 14.0, 600);
    let glyph_w = glyph.map(|(_, size)| size).unwrap_or(0.0);
    let gap = if glyph.is_some() { 8.0 } else { 0.0 };
    let total = glyph_w + gap + text_w;
    let start_x = rect.center_x() - total * 0.5;
    let cy = rect.center_y();
    if let Some((g, size)) = glyph {
        draw_glyph(gfx, g, start_x, cy - size * 0.5, size, glyph_color, 2.4);
    }
    tx(gfx, label, FONT_UI, 14.0, 600, text_color, Rect::new(start_x + glyph_w + gap, rect.y, text_w + 10.0, rect.h), HAlign::Left, VAlign::Center);
}

fn draw_primary_button(app: &App, gfx: &Gfx) {
    let r = app.layout.primary;
    let hover = app.hover == Hit::Primary;
    let pressed = app.pressed == Some(Hit::Primary) && hover;
    if app.running {
        let fill = if pressed { hex(0x1B2230) } else if hover { hex(0x2A3242) } else { hex(0x212937) };
        let border = if hover { hex(0x4A5770) } else { hex(0x364155) };
        gfx.fill_rrect(r, 13.0, fill);
        gfx.stroke_rrect(Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 13.0, border, 1.0);
        let glyph_color = if pressed { hex(0xFF9AA2) } else { hex(0xFF7B84) };
        draw_button_content(gfx, &r, "停止定时截图", Some((Glyph::Stop, 17.0)), glyph_color, hex(0xFFFFFF));
    } else if !app.can_start() {
        gfx.fill_rrect(r, 13.0, hex(0x222A37));
        draw_button_content(gfx, &r, "开始定时截图", None, hex(0xFFFFFF), hex(0x5B6679));
    } else {
        let (c0, c1, c2) = if pressed {
            (0xF07E38, 0xF2543F, 0xDD355F)
        } else if hover {
            (0xFFA45C, 0xFF7750, 0xF84B76)
        } else {
            (0xFF9448, 0xFF6A45, 0xEE3F69)
        };
        gfx.fill_rrect_linear(
            r,
            13.0,
            (r.x, r.y),
            (r.right(), r.bottom()),
            &[(0.0, hex(c0)), (0.55, hex(c1)), (1.0, hex(c2))],
        );
        // 顶部高光
        gfx.fill_rrect_linear(
            Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h * 0.5),
            12.0,
            (r.x, r.y),
            (r.x, r.y + r.h * 0.5),
            &[(0.0, rgba(0xFFFFFF, 46.0 / 255.0)), (1.0, rgba(0xFFFFFF, 0.0))],
        );
        if hover {
            gfx.stroke_rrect(Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 13.0, rgba(0xFFFFFF, 42.0 / 255.0), 1.0);
        }
        draw_button_content(gfx, &r, "开始定时截图", Some((Glyph::Play, 17.0)), hex(0xFFFFFF), hex(0xFFFFFF));
    }
}

fn draw_secondary_button(app: &App, gfx: &Gfx) {
    let r = app.layout.secondary;
    let hover = app.hover == Hit::Secondary;
    let pressed = app.pressed == Some(Hit::Secondary) && hover;
    let fill = if pressed { hex(0x202938) } else if hover { hex(0x273143) } else { hex(0x1A212D) };
    let border = if hover { hex(0x44536B) } else { hex(0x2D384A) };
    gfx.fill_rrect(r, 13.0, fill);
    gfx.stroke_rrect(Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 13.0, border, 1.0);
    draw_button_content(gfx, &r, "立即截一张", Some((Glyph::Camera, 17.0)), hex(0xE8EDF5), hex(0xF3F6FB));
}

fn draw_latest(app: &App, gfx: &Gfx) {
    let r = app.layout.latest;
    let active = app.last_meta.is_some();
    let hover = active && app.hover == Hit::Latest;
    let pressed = hover && app.pressed == Some(Hit::Latest);
    let (bg0, bg1, border) = if hover {
        ("#1A2231", "#141B27", if pressed { rgba(0x485A78, 1.0) } else { hex(0x3A4860) })
    } else {
        ("#141A25", "#111621", hex(0x222B3A))
    };
    let col = |s: &str| hex(u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0));
    gfx.fill_rrect_linear(
        r,
        14.0,
        (r.x, r.y),
        (r.right(), r.bottom()),
        &[(0.0, col(bg0)), (1.0, col(bg1))],
    );
    gfx.stroke_rrect(Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 14.0, border, 1.0);

    let thumb = Rect::new(r.x + 10.0, r.y + 7.0, 66.0, 42.0);
    if let (Some(meta), Some(bitmap)) = (&app.last_meta, &app.thumb) {
        let _ = meta;
        gfx.draw_bitmap(bitmap, thumb);
    } else {
        gfx.fill_rrect(thumb, 8.0, hex(0x0E131C));
        gfx.stroke_rrect(Rect::new(thumb.x + 0.5, thumb.y + 0.5, thumb.w - 1.0, thumb.h - 1.0), 8.0, hex(0x232D3E), 1.0);
        draw_glyph(gfx, Glyph::Image, thumb.center_x() - 10.0, thumb.center_y() - 10.0, 20.0, hex(0x48566D), 1.8);
    }

    let text_x = r.x + 90.0;
    let right_reserve = if active { 58.0 } else { 12.0 };
    let text_w = (r.w - 90.0 - right_reserve).max(40.0);
    if let Some(meta) = &app.last_meta {
        let title = gfx.fit_middle(&meta.filename, FONT_UI, 13.0, 600, text_w);
        let meta_text = gfx.fit_end(&meta.meta, FONT_UI, 11.0, 400, text_w);
        tx(gfx, &title, FONT_UI, 13.0, 600, hex(0xF3F6FB), Rect::new(text_x, r.y + 8.0, text_w, 20.0), HAlign::Left, VAlign::Center);
        tx(gfx, &meta_text, FONT_UI, 11.0, 400, hex(0x8592A7), Rect::new(text_x, r.y + 28.0, text_w, 18.0), HAlign::Left, VAlign::Center);
        let link_color = if hover { hex(0xFFA98A) } else { hex(0x7F8CA1) };
        let link_w = gfx.measure_text("查看", FONT_UI, 11.5, 600);
        tx(gfx, "查看", FONT_UI, 11.5, 600, link_color, Rect::new(r.right() - 12.0 - 16.0 - link_w, r.y, link_w + 3.0, r.h), HAlign::Left, VAlign::Center);
        draw_glyph(gfx, Glyph::ChevronRight, r.right() - 25.0, r.center_y() - 6.5, 13.0, link_color, 2.1);
    } else {
        tx(gfx, "还没有截图", FONT_UI, 13.0, 600, hex(0xC9D2E0), Rect::new(text_x, r.y + 8.0, text_w, 20.0), HAlign::Left, VAlign::Center);
        tx(gfx, "点击「立即截一张」，马上生成第一张", FONT_UI, 11.0, 400, hex(0x6F7C91), Rect::new(text_x, r.y + 28.0, text_w, 18.0), HAlign::Left, VAlign::Center);
    }
}

fn draw_toast(app: &App, gfx: &Gfx) {
    let Some(toast) = &app.toast else { return };
    let fitted = gfx.fit_end(&toast.text, FONT_UI, 12.5, 600, 360.0);
    let text_w = gfx.measure_text(&fitted, FONT_UI, 12.5, 600);
    let w = (18.0 + 8.0 + 7.0 + text_w + 18.0).ceil();
    let h = 38.0f32;
    let x = (WIN_W - w) * 0.5;
    let bottom = WIN_H - 18.0 - 56.0 - 6.0;
    let rect = Rect::new(x, bottom - h, w, h);
    let border = match toast.kind {
        ToastKind::Ok => hex(0x385A58),
        ToastKind::Error => hex(0x8B3E49),
        ToastKind::Info => hex(0x3D4A61),
    };
    let dot = match toast.kind {
        ToastKind::Ok => hex(0x3ED9A4),
        ToastKind::Error => hex(0xFF5F6D),
        ToastKind::Info => hex(0xFF8F45),
    };
    gfx.fill_rrect(rect, 12.0, hex(0x232C3B));
    gfx.stroke_rrect(Rect::new(rect.x + 0.5, rect.y + 0.5, rect.w - 1.0, rect.h - 1.0), 12.0, border, 1.0);
    gfx.fill_ellipse(rect.x + 22.0, rect.center_y(), 3.6, 3.6, dot);
    tx(gfx, &fitted, FONT_UI, 12.5, 600, hex(0xF3F6FB), Rect::new(rect.x + 35.0, rect.y, rect.w - 50.0, rect.h), HAlign::Left, VAlign::Center);
}

/// 悬停提示气泡：深色底 + 细边框 + 轻微投影，配色对齐 Python 版 QToolTip
/// （背景 #1D2532、文字 #E9EDF5、边框 #354055、内边距 8×5、字号 12px）。
fn draw_tooltip(app: &App, gfx: &Gfx) {
    let Some(tip) = &app.tip else { return };
    if !tip.visible || tip.text.is_empty() {
        return;
    }
    let text_w = gfx.measure_text(&tip.text, FONT_UI, 12.0, 400);
    let w = (text_w + 16.0).ceil();
    let h = 28.0f32;
    let margin = 8.0f32;
    // 默认显示在控件正下方；左右越界时夹回窗口内，下方放不下时翻到控件上方
    let mut x = tip.anchor.center_x() - w * 0.5;
    x = x.clamp(margin, (WIN_W - margin - w).max(margin));
    let mut y = tip.anchor.bottom() + 8.0;
    if y + h > WIN_H - margin {
        y = tip.anchor.y - 8.0 - h;
    }
    if y < margin {
        y = (tip.anchor.bottom() + 8.0).min(WIN_H - margin - h).max(margin);
    }
    let rect = Rect::new(x.round(), y.round(), w, h);
    // 轻微投影
    gfx.fill_rrect(Rect::new(rect.x - 1.0, rect.y + 1.0, rect.w + 2.0, rect.h + 2.0), 7.5, rgba(0x000000, 0.32));
    gfx.fill_rrect(rect, 6.0, hex(0x1D2532));
    gfx.stroke_rrect(Rect::new(rect.x + 0.5, rect.y + 0.5, rect.w - 1.0, rect.h - 1.0), 6.0, hex(0x354055), 1.0);
    tx(gfx, &tip.text, FONT_UI, 12.0, 400, hex(0xE9EDF5), Rect::new(rect.x + 8.0, rect.y, rect.w - 16.0, rect.h), HAlign::Center, VAlign::Center);
}
