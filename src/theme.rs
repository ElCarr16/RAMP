use eframe::egui;
use serde::{Deserialize, Serialize};
use std::fs;

const fn glass_rgba(r: u8, g: u8, b: u8, a: u8) -> egui::Color32 {
    let pr = ((r as u16 * a as u16 + 127) / 255) as u8;
    let pg = ((g as u16 * a as u16 + 127) / 255) as u8;
    let pb = ((b as u16 * a as u16 + 127) / 255) as u8;
    egui::Color32::from_rgba_premultiplied(pr, pg, pb, a)
}

// Konstanta grid spacing presisi (kelipatan 4px)
pub const SPACE_XS: f32 = 4.0;
pub const SPACE_SM: f32 = 8.0;
pub const SPACE_MD: f32 = 12.0;
pub const SPACE_LG: f32 = 16.0;
pub const PANEL_RADIUS: f32 = 14.0;
pub const CARD_RADIUS: f32 = 10.0;

// Warna dial Analog VU Meter (vintage warm — bagus di Dark maupun Light)
pub const VU_FACE_BG: egui::Color32 = egui::Color32::from_rgb(246, 234, 205);
pub const VU_FACE_WARM: egui::Color32 = egui::Color32::from_rgb(230, 210, 168);
pub const VU_INK: egui::Color32 = egui::Color32::from_rgb(34, 30, 26);
pub const VU_RED_ZONE: egui::Color32 = egui::Color32::from_rgb(206, 48, 44);
pub const VU_NEEDLE: egui::Color32 = egui::Color32::from_rgb(218, 56, 36);

#[derive(PartialEq, Eq, Clone, Copy, Serialize, Deserialize, Debug)]
pub enum ThemeMode {
    Dark,
    Light,
}

impl Default for ThemeMode {
    fn default() -> Self {
        Self::Dark
    }
}

/// Palet warna dinamis penuh untuk Mode Gelap & Mode Terang Glassmorphism
#[derive(Clone, Copy)]
pub struct ThemePalette {
    pub mode: ThemeMode,
    pub bg_base: egui::Color32,
    pub backdrop_veil: egui::Color32,
    pub glass_panel: egui::Color32,
    pub glass_panel_main: egui::Color32,
    pub glass_panel_stage: egui::Color32,
    pub glass_bar: egui::Color32,
    pub glass_card: egui::Color32,
    pub glass_card_hover: egui::Color32,
    pub glass_elevated: egui::Color32,
    pub glass_pill: egui::Color32,
    pub glass_modal: egui::Color32,
    pub glass_border: egui::Color32,
    pub glass_border_strong: egui::Color32,
    pub glass_highlight: egui::Color32,
    pub glass_divider: egui::Color32,
    pub shadow_color: egui::Color32,
    pub track_rail: egui::Color32,
    pub spec_bar_bg: egui::Color32,
    pub text_primary: egui::Color32,
    pub text_secondary: egui::Color32,
    pub text_muted: egui::Color32,
    pub text_on_accent: egui::Color32,
    pub lyric_past: egui::Color32,
    pub lyric_upcoming: egui::Color32,
    pub hires_gold: egui::Color32,
    pub hires_gold_bg: egui::Color32,
    pub sq_teal: egui::Color32,
    pub sq_teal_bg: egui::Color32,
    pub hq_silver: egui::Color32,
    pub favorite_rose: egui::Color32,
    pub danger_red: egui::Color32,
}

impl ThemePalette {
    pub const DARK: Self = Self {
        mode: ThemeMode::Dark,
        bg_base: egui::Color32::from_rgb(7, 10, 18),
        backdrop_veil: glass_rgba(8, 11, 20, 126),
        glass_panel: glass_rgba(14, 19, 30, 178),
        glass_panel_main: glass_rgba(15, 20, 32, 160),
        glass_panel_stage: glass_rgba(12, 16, 28, 112),
        glass_bar: glass_rgba(12, 16, 26, 196),
        glass_card: glass_rgba(255, 255, 255, 11),
        glass_card_hover: glass_rgba(255, 255, 255, 22),
        glass_elevated: glass_rgba(255, 255, 255, 16),
        glass_pill: glass_rgba(14, 19, 31, 176),
        glass_modal: glass_rgba(16, 21, 34, 240),
        glass_border: glass_rgba(255, 255, 255, 26),
        glass_border_strong: glass_rgba(255, 255, 255, 46),
        glass_highlight: glass_rgba(255, 255, 255, 34),
        glass_divider: glass_rgba(255, 255, 255, 18),
        shadow_color: glass_rgba(0, 0, 0, 92),
        track_rail: glass_rgba(255, 255, 255, 30),
        spec_bar_bg: glass_rgba(255, 255, 255, 14),
        text_primary: egui::Color32::from_rgb(245, 248, 255),
        text_secondary: egui::Color32::from_rgb(166, 179, 202),
        text_muted: egui::Color32::from_rgb(112, 126, 150),
        text_on_accent: egui::Color32::from_rgb(7, 10, 18),
        lyric_past: glass_rgba(245, 248, 255, 86),
        lyric_upcoming: glass_rgba(245, 248, 255, 178),
        hires_gold: egui::Color32::from_rgb(240, 194, 88),
        hires_gold_bg: glass_rgba(240, 194, 88, 28),
        sq_teal: egui::Color32::from_rgb(64, 224, 198),
        sq_teal_bg: glass_rgba(64, 224, 198, 26),
        hq_silver: egui::Color32::from_rgb(176, 190, 214),
        favorite_rose: egui::Color32::from_rgb(248, 92, 122),
        danger_red: egui::Color32::from_rgb(242, 92, 92),
    };

    pub const LIGHT: Self = Self {
        mode: ThemeMode::Light,
        bg_base: egui::Color32::from_rgb(232, 239, 250),
        backdrop_veil: glass_rgba(240, 245, 253, 168),
        glass_panel: glass_rgba(255, 255, 255, 194),
        glass_panel_main: glass_rgba(255, 255, 255, 178),
        glass_panel_stage: glass_rgba(255, 255, 255, 140),
        glass_bar: glass_rgba(255, 255, 255, 214),
        glass_card: glass_rgba(255, 255, 255, 160),
        glass_card_hover: glass_rgba(255, 255, 255, 226),
        glass_elevated: glass_rgba(15, 23, 42, 14),
        glass_pill: glass_rgba(255, 255, 255, 212),
        glass_modal: glass_rgba(248, 251, 255, 246),
        glass_border: glass_rgba(15, 23, 42, 24),
        glass_border_strong: glass_rgba(15, 23, 42, 44),
        glass_highlight: glass_rgba(255, 255, 255, 215),
        glass_divider: glass_rgba(15, 23, 42, 18),
        shadow_color: glass_rgba(15, 23, 42, 26),
        track_rail: glass_rgba(15, 23, 42, 30),
        spec_bar_bg: glass_rgba(15, 23, 42, 16),
        text_primary: egui::Color32::from_rgb(15, 23, 42),
        text_secondary: egui::Color32::from_rgb(71, 85, 105),
        text_muted: egui::Color32::from_rgb(100, 116, 139),
        text_on_accent: egui::Color32::from_rgb(255, 255, 255),
        lyric_past: glass_rgba(15, 23, 42, 82),
        lyric_upcoming: glass_rgba(15, 23, 42, 168),
        hires_gold: egui::Color32::from_rgb(176, 118, 6),
        hires_gold_bg: glass_rgba(217, 152, 24, 32),
        sq_teal: egui::Color32::from_rgb(13, 148, 136),
        sq_teal_bg: glass_rgba(13, 148, 136, 26),
        hq_silver: egui::Color32::from_rgb(71, 85, 105),
        favorite_rose: egui::Color32::from_rgb(225, 29, 72),
        danger_red: egui::Color32::from_rgb(220, 38, 38),
    };

    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::DARK,
            ThemeMode::Light => Self::LIGHT,
        }
    }
}

#[derive(PartialEq, Eq, Clone, Copy, Serialize, Deserialize, Debug)]
pub enum AccentTheme {
    Cyan,
    Gold,
    Emerald,
    Crimson,
    Custom([u8; 3]),
}

impl Default for AccentTheme {
    fn default() -> Self {
        Self::Cyan
    }
}

impl AccentTheme {
    pub fn primary(&self) -> egui::Color32 {
        match *self {
            AccentTheme::Cyan => egui::Color32::from_rgb(0, 184, 245),
            AccentTheme::Gold => egui::Color32::from_rgb(224, 168, 48),
            AccentTheme::Emerald => egui::Color32::from_rgb(26, 198, 136),
            AccentTheme::Crimson => egui::Color32::from_rgb(236, 72, 104),
            AccentTheme::Custom([r, g, b]) => egui::Color32::from_rgb(r, g, b),
        }
    }

    /// Warna teks/ikon aksen yang disesuaikan kontrasnya untuk Dark maupun Light mode
    pub fn text_accent(&self, mode: ThemeMode) -> egui::Color32 {
        match mode {
            ThemeMode::Dark => match *self {
                AccentTheme::Cyan => egui::Color32::from_rgb(104, 224, 255),
                AccentTheme::Gold => egui::Color32::from_rgb(252, 218, 128),
                AccentTheme::Emerald => egui::Color32::from_rgb(106, 240, 190),
                AccentTheme::Crimson => egui::Color32::from_rgb(255, 134, 156),
                AccentTheme::Custom([r, g, b]) => egui::Color32::from_rgb(
                    r.saturating_add(((255 - r) as f32 * 0.35) as u8),
                    g.saturating_add(((255 - g) as f32 * 0.35) as u8),
                    b.saturating_add(((255 - b) as f32 * 0.35) as u8),
                ),
            },
            ThemeMode::Light => match *self {
                AccentTheme::Cyan => egui::Color32::from_rgb(2, 132, 199),
                AccentTheme::Gold => egui::Color32::from_rgb(180, 118, 8),
                AccentTheme::Emerald => egui::Color32::from_rgb(5, 150, 105),
                AccentTheme::Crimson => egui::Color32::from_rgb(218, 30, 72),
                AccentTheme::Custom([r, g, b]) => egui::Color32::from_rgb(
                    (r as f32 * 0.72) as u8,
                    (g as f32 * 0.72) as u8,
                    (b as f32 * 0.72) as u8,
                ),
            },
        }
    }

    pub fn fill_accent(&self, mode: ThemeMode) -> egui::Color32 {
        match mode {
            ThemeMode::Dark => self.primary(),
            ThemeMode::Light => self.text_accent(ThemeMode::Light),
        }
    }

    pub fn secondary_orb(&self) -> egui::Color32 {
        match *self {
            AccentTheme::Cyan => egui::Color32::from_rgb(112, 72, 245),
            AccentTheme::Gold => egui::Color32::from_rgb(198, 92, 68),
            AccentTheme::Emerald => egui::Color32::from_rgb(38, 132, 235),
            AccentTheme::Crimson => egui::Color32::from_rgb(138, 66, 232),
            AccentTheme::Custom([r, g, b]) => egui::Color32::from_rgb(
                b.saturating_add(32),
                r.saturating_add(24),
                g.saturating_add(48),
            ),
        }
    }

    pub fn soft_bg(&self, mode: ThemeMode) -> egui::Color32 {
        let c = self.fill_accent(mode);
        let alpha = match mode {
            ThemeMode::Dark => 34,
            ThemeMode::Light => 28,
        };
        egui::Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
    }

    pub fn border_tint(&self, mode: ThemeMode) -> egui::Color32 {
        let c = self.fill_accent(mode);
        let alpha = match mode {
            ThemeMode::Dark => 140,
            ThemeMode::Light => 125,
        };
        egui::Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
    }

    pub fn label(&self) -> &'static str {
        match self {
            AccentTheme::Cyan => "Electric Cyan",
            AccentTheme::Gold => "Amber Gold",
            AccentTheme::Emerald => "Emerald",
            AccentTheme::Crimson => "Studio Red",
            AccentTheme::Custom(_) => "Custom",
        }
    }

    pub const ALL: [AccentTheme; 4] = [
        AccentTheme::Cyan,
        AccentTheme::Gold,
        AccentTheme::Emerald,
        AccentTheme::Crimson,
    ];
}

/// Fungsi cubic smoothstep (0..1 -> 0..1) untuk transisi animasi organik
#[inline]
pub fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Fungsi ease-out kubik untuk gerakan cepat lalu melambat halus
#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    1.0 - (1.0 - x).powi(3)
}

/// Menggambar latar belakang ambient Glassmorphism (Dark / Light) dengan animasi
/// cross-fade halus (fade-in / fade-out) saat memulai atau mengganti lagu
pub fn draw_glass_backdrop(
    ctx: &egui::Context,
    bg_prev: Option<&egui::TextureHandle>,
    bg_curr: Option<&egui::TextureHandle>,
    fade_t: f32,
    pal: &ThemePalette,
    accent: AccentTheme,
) {
    let screen = ctx.screen_rect();
    let painter = ctx.layer_painter(egui::LayerId::background());
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    let eased = smoothstep(fade_t);

    painter.rect_filled(screen, egui::Rounding::ZERO, pal.bg_base);

    // Gambar aurora ambient jika belum ada cover penuh (saat idle, fade-in awal, atau fade-out ke lagu tanpa cover)
    let need_aurora = bg_curr.is_none() || (bg_prev.is_none() && eased < 0.995);
    if need_aurora {
        let p1 = egui::pos2(
            screen.left() + screen.width() * 0.16,
            screen.top() + screen.height() * 0.20,
        );
        let p2 = egui::pos2(
            screen.left() + screen.width() * 0.82,
            screen.top() + screen.height() * 0.78,
        );
        let p3 = egui::pos2(
            screen.left() + screen.width() * 0.56,
            screen.top() + screen.height() * 0.14,
        );
        let base_r = screen.width().max(screen.height()) * 0.42;

        let (a1, a2, a3) = match pal.mode {
            ThemeMode::Dark => (30, 32, 12),
            ThemeMode::Light => (36, 32, 20),
        };
        draw_soft_orb(&painter, p1, base_r, accent.primary(), a1);
        draw_soft_orb(&painter, p2, base_r * 1.05, accent.secondary_orb(), a2);
        draw_soft_orb(&painter, p3, base_r * 0.65, pal.hires_gold, a3);
    }

    // Lapisan outgoing (fade-out halus)
    if let Some(prev) = bg_prev {
        let alpha_prev = ((1.0 - eased) * 255.0).round().clamp(0.0, 255.0) as u8;
        if alpha_prev > 1 {
            painter.image(prev.id(), screen, uv, egui::Color32::from_white_alpha(alpha_prev));
        }
    }

    // Lapisan incoming (fade-in halus)
    if let Some(curr) = bg_curr {
        let alpha_curr = (eased * 255.0).round().clamp(0.0, 255.0) as u8;
        if alpha_curr > 1 {
            painter.image(curr.id(), screen, uv, egui::Color32::from_white_alpha(alpha_curr));
        }
    }

    // Veil kaca lembut di atas latar gambar (proporsional saat fade-in dari aurora agar tidak gelap mendadak)
    let cover_strength = match (bg_prev.is_some(), bg_curr.is_some()) {
        (true, true) => 1.0,
        (false, true) => eased,
        (true, false) => 1.0 - eased,
        (false, false) => 0.0,
    };
    if cover_strength > 0.01 {
        let veil_a = ((pal.backdrop_veil.a() as f32) * cover_strength)
            .round()
            .clamp(0.0, 255.0) as u8;
        let base_veil = match pal.mode {
            ThemeMode::Dark => egui::Color32::from_rgba_unmultiplied(8, 11, 20, veil_a),
            ThemeMode::Light => egui::Color32::from_rgba_unmultiplied(240, 245, 253, veil_a),
        };
        painter.rect_filled(screen, egui::Rounding::ZERO, base_veil);
    }
}

/// Interpolasi halus antar dua warna RGB (untuk transisi glow dominan cover album)
#[inline]
pub fn lerp_color32(a: egui::Color32, b: egui::Color32, t: f32) -> egui::Color32 {
    let k = t.clamp(0.0, 1.0);
    let r = (a.r() as f32 + (b.r() as f32 - a.r() as f32) * k).round() as u8;
    let g = (a.g() as f32 + (b.g() as f32 - a.g() as f32) * k).round() as u8;
    let bl = (a.b() as f32 + (b.b() as f32 - a.b() as f32) * k).round() as u8;
    egui::Color32::from_rgb(r, g, bl)
}

/// Aura glow ambient lembut (misalnya di belakang Cover Art / Vinyl pada Now Playing)
pub fn paint_ambient_halo(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    color: egui::Color32,
    strength: f32,
    pal: &ThemePalette,
) {
    let base_peak = match pal.mode {
        ThemeMode::Dark => 44.0_f32,
        ThemeMode::Light => 34.0_f32,
    };
    let peak = (base_peak * strength.clamp(0.1, 1.8)).clamp(4.0, 68.0) as u8;
    draw_soft_orb(painter, center, radius, color, peak);
}

fn draw_soft_orb(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    color: egui::Color32,
    peak_alpha: u8,
) {
    let rings = 10;
    for i in (1..=rings).rev() {
        let t = i as f32 / rings as f32;
        let r = radius * t;
        let falloff = (1.0 - t * 0.85).powi(2);
        let alpha = ((peak_alpha as f32) * falloff * 0.45)
            .round()
            .clamp(1.0, 52.0) as u8;
        painter.circle_filled(
            center,
            r,
            egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha),
        );
    }
}

/// Garis kilau spekular tipis di tepi atas panel/kartu kaca
pub fn paint_glass_specular_top(
    painter: &egui::Painter,
    rect: egui::Rect,
    radius: f32,
    pal: &ThemePalette,
) {
    let inset = (radius * 0.65).max(6.0);
    if rect.width() > inset * 2.0 + 4.0 {
        painter.line_segment(
            [
                egui::pos2(rect.left() + inset, rect.top() + 1.0),
                egui::pos2(rect.right() - inset, rect.top() + 1.0),
            ],
            egui::Stroke::new(1.0_f32, pal.glass_highlight),
        );
    }
}

/// Frame panel frosted glass mengambang dengan shadow adaptif Dark/Light
pub fn glass_panel_frame(
    fill: egui::Color32,
    padding: egui::Margin,
    pal: &ThemePalette,
) -> egui::Frame {
    egui::Frame::none()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
        .rounding(egui::Rounding::same(PANEL_RADIUS))
        .shadow(egui::epaint::Shadow {
            offset: egui::vec2(0.0, 8.0),
            blur: 24.0,
            spread: 0.0,
            color: pal.shadow_color,
        })
        .inner_margin(padding)
}

pub fn apply_ramp_theme(ctx: &egui::Context, mode: ThemeMode, accent: AccentTheme) {
    let pal = ThemePalette::for_mode(mode);
    let mut visuals = match mode {
        ThemeMode::Dark => egui::Visuals::dark(),
        ThemeMode::Light => egui::Visuals::light(),
    };

    visuals.window_rounding = egui::Rounding::same(14.0);
    visuals.menu_rounding = egui::Rounding::same(10.0);
    visuals.panel_fill = egui::Color32::TRANSPARENT;
    visuals.window_fill = pal.glass_modal;
    visuals.extreme_bg_color = pal.glass_pill;
    visuals.faint_bg_color = pal.glass_card;

    visuals.widgets.noninteractive.rounding = egui::Rounding::same(8.0);
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, pal.glass_divider);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, pal.text_secondary);

    visuals.widgets.inactive.rounding = egui::Rounding::same(10.0);
    visuals.widgets.inactive.bg_fill = pal.glass_elevated;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, pal.glass_border);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, pal.text_primary);

    visuals.widgets.hovered.rounding = egui::Rounding::same(10.0);
    visuals.widgets.hovered.bg_fill = pal.glass_card_hover;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, accent.border_tint(mode));
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, pal.text_primary);

    visuals.widgets.active.rounding = egui::Rounding::same(10.0);
    visuals.widgets.active.bg_fill = accent.soft_bg(mode);
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, accent.text_accent(mode));
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, pal.text_primary);

    visuals.selection.bg_fill = accent.soft_bg(mode);
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, accent.fill_accent(mode));

    visuals.popup_shadow = egui::epaint::Shadow {
        offset: egui::vec2(0.0, 10.0),
        blur: 24.0,
        spread: 0.0,
        color: pal.shadow_color,
    };

    ctx.set_visuals(visuals);
}

pub fn load_multilingual_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    let primary_candidates = [
        ("ui_segoe", r"C:\Windows\Fonts\segoeui.ttf"),
        ("ui_segoe_sym", r"C:\Windows\Fonts\seguisym.ttf"),
    ];
    let cjk_candidates = [
        r"C:\Windows\Fonts\YuGothM.ttc",
        r"C:\Windows\Fonts\YuGothR.ttc",
        r"C:\Windows\Fonts\meiryo.ttc",
        r"C:\Windows\Fonts\msgothic.ttc",
    ];

    let mut loaded_any = false;

    for (name, path) in primary_candidates {
        if let Ok(bytes) = fs::read(path) {
            fonts
                .font_data
                .insert(name.to_owned(), egui::FontData::from_owned(bytes));
            if name == "ui_segoe" {
                fonts
                    .families
                    .entry(egui::FontFamily::Proportional)
                    .or_default()
                    .insert(0, name.to_owned());
            } else {
                fonts
                    .families
                    .entry(egui::FontFamily::Proportional)
                    .or_default()
                    .push(name.to_owned());
            }
            loaded_any = true;
        }
    }

    for path in cjk_candidates {
        if let Ok(bytes) = fs::read(path) {
            let mut jp_data = egui::FontData::from_owned(bytes);
            // Sejajarkan baseline font CJK (YuGothic/Meiryo) dengan Segoe UI
            jp_data.tweak.scale = 0.96;
            jp_data.tweak.y_offset_factor = 0.11;
            fonts.font_data.insert("jp_font".to_owned(), jp_data);
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .push("jp_font".to_owned());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("jp_font".to_owned());
            loaded_any = true;
            break;
        }
    }

    if loaded_any {
        ctx.set_fonts(fonts);
    }
}
