use crate::audio::SPECTRUM_BANDS;
use crate::dsp::{DspConfig, EQ_BANDS, EQ_FREQS, EQ_MAX_DB, EQ_MIN_DB};
use crate::i18n::{AppLanguage, tr};
use crate::models::{
    format_durasi, volume_to_steps, ListViewMode, QualityTier, RepeatMode, MAX_VOLUME_STEPS,
};
use crate::theme::*;
use eframe::egui;
use std::f32::consts::PI;
use std::time::Duration;

/// Menggambar gambar cover di dalam `rect` tanpa mengubah kursor layout parent (anti-geser grid!)
pub fn paint_cover_in_rect(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    tex: &egui::TextureHandle,
    rounding: f32,
) {
    paint_cover_in_rect_alpha(ui, rect, tex, rounding, 1.0);
}

/// Menggambar gambar cover di dalam `rect` dengan tingkat transparansi tertentu (untuk cross-fade)
pub fn paint_cover_in_rect_alpha(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    tex: &egui::TextureHandle,
    rounding: f32,
    alpha: f32,
) {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    if a == 0 {
        return;
    }
    let mut art_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::centered_and_justified(
                egui::Direction::TopDown,
            )),
    );
    art_ui.set_clip_rect(rect.intersect(ui.clip_rect()));
    art_ui.add(
        egui::Image::new(tex)
            .fit_to_exact_size(rect.size())
            .rounding(egui::Rounding::same(rounding))
            .tint(egui::Color32::from_white_alpha(a)),
    );
}

/// Cross-fade halus antara cover album sebelumnya dan cover album baru
pub fn paint_cover_crossfade(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    prev_tex: Option<&egui::TextureHandle>,
    curr_tex: Option<&egui::TextureHandle>,
    fade_t: f32,
    rounding: f32,
) -> bool {
    let eased = smoothstep(fade_t);
    let mut drew_any = false;

    if let Some(prev) = prev_tex {
        let a_prev = 1.0 - eased;
        if a_prev > 0.01 {
            paint_cover_in_rect_alpha(ui, rect, prev, rounding, a_prev);
            drew_any = true;
        }
    }
    if let Some(curr) = curr_tex {
        if eased > 0.01 {
            paint_cover_in_rect_alpha(ui, rect, curr, rounding, eased);
            drew_any = true;
        }
    }
    drew_any
}

/// Placeholder kaca elegan saat album/artis belum memiliki cover art
pub fn paint_empty_cover_placeholder(
    painter: &egui::Painter,
    rect: egui::Rect,
    is_artist: bool,
    accent: AccentTheme,
    pal: &ThemePalette,
    rounding: f32,
) {
    painter.rect(
        rect,
        egui::Rounding::same(rounding),
        pal.glass_elevated,
        egui::Stroke::new(1.0_f32, pal.glass_divider),
    );
    let c = rect.center();
    let r = (rect.width().min(rect.height()) * 0.24).clamp(14.0, 34.0);
    let acc = accent.fill_accent(pal.mode);
    let ring_col = egui::Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), 80);

    if is_artist {
        painter.circle_stroke(c, r * 1.15, egui::Stroke::new(1.2_f32, ring_col));
        painter.circle_stroke(
            egui::pos2(c.x, c.y - r * 0.26),
            r * 0.34,
            egui::Stroke::new(1.8_f32, pal.text_muted),
        );
        let shoulders = egui::Rect::from_center_size(
            egui::pos2(c.x, c.y + r * 0.42),
            egui::vec2(r * 1.05, r * 0.52),
        );
        painter.rect_stroke(
            shoulders,
            egui::Rounding::same(r * 0.26),
            egui::Stroke::new(1.8_f32, pal.text_muted),
        );
    } else {
        painter.circle_stroke(c, r * 1.12, egui::Stroke::new(1.5_f32, ring_col));
        painter.circle_stroke(
            c,
            r * 0.72,
            egui::Stroke::new(1.0_f32, pal.glass_border_strong),
        );
        painter.circle_stroke(c, r * 0.34, egui::Stroke::new(1.6_f32, pal.text_muted));
        painter.circle_filled(c, 3.0, acc);
    }
}

/// Indikator 3-titik berdenyut ala Spotify saat intro instrumental sebelum lirik pertama masuk
pub fn paint_spotify_intro_dots(
    ui: &mut egui::Ui,
    progress: f32,
    time: f64,
    accent: AccentTheme,
    pal: &ThemePalette,
) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(72.0, 26.0), egui::Sense::hover());
    let p = ui.painter();
    let cy = rect.center().y;
    let start_x = rect.left() + 14.0;
    let t = time as f32;

    for i in 0..3 {
        let thresh = (i as f32) / 3.0;
        let phase = ((t * 3.2 - i as f32 * 0.65).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
        let active = progress >= thresh;
        let r = if active { 4.2 + phase * 1.4 } else { 3.5 };
        let col = if active {
            accent.text_accent(pal.mode)
        } else {
            pal.lyric_past
        };
        p.circle_filled(egui::pos2(start_x + i as f32 * 18.0, cy), r, col);
    }
}

/// Kontrol zoom 6-tingkat tampilan pustaka (`- | Mode | +`)
pub fn ramp_view_mode_control(
    ui: &mut egui::Ui,
    current: ListViewMode,
    accent: AccentTheme,
    pal: &ThemePalette,
    lang: AppLanguage,
) -> Option<ListViewMode> {
    let mut next_mode = None;
    let can_out = current.index() > 0;
    let can_in = current.index() + 1 < ListViewMode::ALL.len();

    egui::Frame::none()
        .fill(pal.glass_elevated)
        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
        .rounding(egui::Rounding::same(14.0))
        .inner_margin(egui::Margin::symmetric(4.0, 2.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;

                // Tombol Zoom Out (-)
                let (r_out, resp_out) =
                    ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
                if resp_out.hovered() && can_out {
                    ui.painter().circle_filled(r_out.center(), 10.0, pal.glass_card_hover);
                }
                ui.painter().text(
                    r_out.center(),
                    egui::Align2::CENTER_CENTER,
                    "−",
                    egui::FontId::proportional(14.0),
                    if can_out { pal.text_primary } else { pal.text_muted },
                );
                if resp_out
                    .on_hover_text(tr(
                        lang,
                        "Perkecil / Lebih Padat (Ctrl+Scroll Bawah / Ctrl+-)",
                        "Zoom Out / More Compact (Ctrl+Scroll Down / Ctrl+-)",
                    ))
                    .clicked()
                    && can_out
                {
                    next_mode = Some(current.zoom_out());
                }

                // Label mode aktif (klik untuk berganti melingkar)
                let (r_lbl, resp_lbl) =
                    ui.allocate_exact_size(egui::vec2(76.0, 22.0), egui::Sense::click());
                if resp_lbl.hovered() {
                    ui.painter().rect_filled(
                        r_lbl,
                        egui::Rounding::same(8.0),
                        accent.soft_bg(pal.mode),
                    );
                }
                ui.painter().text(
                    r_lbl.center(),
                    egui::Align2::CENTER_CENTER,
                    current.label_lang(lang),
                    egui::FontId::proportional(11.0),
                    if resp_lbl.hovered() {
                        accent.text_accent(pal.mode)
                    } else {
                        pal.text_primary
                    },
                );
                if resp_lbl
                    .on_hover_text(tr(
                        lang,
                        "Klik untuk ganti tampilan • atau Ctrl + Scroll di daftar",
                        "Click to switch view • or Ctrl + Scroll on list",
                    ))
                    .clicked()
                {
                    let next_i = (current.index() + 1) % ListViewMode::ALL.len();
                    next_mode = Some(ListViewMode::from_index(next_i));
                }

                // Tombol Zoom In (+)
                let (r_in, resp_in) =
                    ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
                if resp_in.hovered() && can_in {
                    ui.painter().circle_filled(r_in.center(), 10.0, pal.glass_card_hover);
                }
                ui.painter().text(
                    r_in.center(),
                    egui::Align2::CENTER_CENTER,
                    "+",
                    egui::FontId::proportional(14.0),
                    if can_in { pal.text_primary } else { pal.text_muted },
                );
                if resp_in
                    .on_hover_text(tr(
                        lang,
                        "Perbesar / Tampilkan Cover (Ctrl+Scroll Atas / Ctrl+=)",
                        "Zoom In / Show Covers (Ctrl+Scroll Up / Ctrl+=)",
                    ))
                    .clicked()
                    && can_in
                {
                    next_mode = Some(current.zoom_in());
                }
            });
        });

    next_mode
}

/// Tombol toggle Mode Gelap / Mode Terang bergaya pill kaca dengan ikon Bulan & Matahari
pub fn ramp_theme_mode_toggle(
    ui: &mut egui::Ui,
    mode: ThemeMode,
    accent: AccentTheme,
    pal: &ThemePalette,
) -> Option<ThemeMode> {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(56.0, 24.0), egui::Sense::click());
    let p = ui.painter();

    p.rect(
        rect,
        egui::Rounding::same(12.0),
        pal.glass_elevated,
        egui::Stroke::new(1.0_f32, pal.glass_border),
    );

    let is_dark = mode == ThemeMode::Dark;
    let half_w = rect.width() * 0.5;
    let active_pill = if is_dark {
        egui::Rect::from_min_size(
            egui::pos2(rect.left() + 2.0, rect.top() + 2.0),
            egui::vec2(half_w - 2.0, rect.height() - 4.0),
        )
    } else {
        egui::Rect::from_min_size(
            egui::pos2(rect.center().x, rect.top() + 2.0),
            egui::vec2(half_w - 2.0, rect.height() - 4.0),
        )
    };
    p.rect_filled(
        active_pill,
        egui::Rounding::same(10.0),
        accent.fill_accent(pal.mode),
    );

    // Kiri: Ikon Bulan Sabit (Dark)
    let mc = egui::pos2(rect.left() + half_w * 0.5, rect.center().y);
    let moon_col = if is_dark {
        pal.text_on_accent
    } else {
        pal.text_muted
    };
    p.circle_filled(mc, 5.2, moon_col);
    p.circle_filled(
        egui::pos2(mc.x + 2.8, mc.y - 2.0),
        4.4,
        if is_dark {
            accent.fill_accent(pal.mode)
        } else {
            pal.glass_panel
        },
    );

    // Kanan: Ikon Matahari (Light)
    let sc = egui::pos2(rect.right() - half_w * 0.5, rect.center().y);
    let sun_col = if !is_dark {
        pal.text_on_accent
    } else {
        pal.text_muted
    };
    p.circle_filled(sc, 3.2, sun_col);
    for i in 0..8 {
        let ang = (i as f32) * (PI * 0.25);
        let dir = egui::vec2(ang.cos(), ang.sin());
        p.line_segment(
            [sc + dir * 4.7, sc + dir * 6.5],
            egui::Stroke::new(1.2_f32, sun_col),
        );
    }

    let tip = if is_dark {
        "Ganti ke Mode Terang (T)"
    } else {
        "Ganti ke Mode Gelap (T)"
    };
    if resp.on_hover_text(tip).clicked() {
        Some(if is_dark {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        })
    } else {
        None
    }
}

/// Badge kualitas audio bergaya frosted glass (HI-RES Gold, SQ Teal, HQ Silver, STD)
pub fn ramp_quality_badge(
    ui: &mut egui::Ui,
    quality: QualityTier,
    pal: &ThemePalette,
    compact: bool,
) {
    let (text, fg, bg, border) = match quality {
        QualityTier::HiRes => ("HI-RES", pal.hires_gold, pal.hires_gold_bg, pal.hires_gold),
        QualityTier::Lossless => (
            "SQ",
            pal.sq_teal,
            pal.sq_teal_bg,
            egui::Color32::from_rgba_unmultiplied(pal.sq_teal.r(), pal.sq_teal.g(), pal.sq_teal.b(), 170),
        ),
        QualityTier::HighQuality => ("HQ", pal.hq_silver, pal.glass_elevated, pal.glass_border_strong),
        QualityTier::Standard => ("STD", pal.text_muted, pal.glass_card, pal.glass_border),
    };

    let font_size = if compact { 9.0 } else { 10.0 };
    let pad_x = if compact { 6.0 } else { 8.0 };
    let badge_h = if compact { 16.0 } else { 20.0 };
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        egui::FontId::proportional(font_size),
        fg,
    );
    let badge_w = (galley.size().x + pad_x * 2.0).ceil();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(badge_w, badge_h), egui::Sense::hover());
    ui.painter().rect(
        rect,
        egui::Rounding::same(5.0),
        bg,
        egui::Stroke::new(1.0_f32, border),
    );
    ui.painter().galley(
        egui::pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        fg,
    );
}

/// Pill telemetri audio kaca yang terukur presisi & tepat berada di tengah
pub fn ramp_centered_telemetry_pill(
    ui: &mut egui::Ui,
    quality: QualityTier,
    spec_text: &str,
    pal: &ThemePalette,
) {
    let (badge_txt, badge_fg, badge_bg, badge_border) = match quality {
        QualityTier::HiRes => ("HI-RES", pal.hires_gold, pal.hires_gold_bg, pal.hires_gold),
        QualityTier::Lossless => (
            "SQ",
            pal.sq_teal,
            pal.sq_teal_bg,
            egui::Color32::from_rgba_unmultiplied(pal.sq_teal.r(), pal.sq_teal.g(), pal.sq_teal.b(), 170),
        ),
        QualityTier::HighQuality => ("HQ", pal.hq_silver, pal.glass_elevated, pal.glass_border_strong),
        QualityTier::Standard => ("STD", pal.text_muted, pal.glass_card, pal.glass_border),
    };

    let spec_galley = ui.painter().layout_no_wrap(
        spec_text.to_string(),
        egui::FontId::monospace(11.0),
        pal.text_primary,
    );
    let badge_galley = ui.painter().layout_no_wrap(
        badge_txt.to_string(),
        egui::FontId::proportional(10.0),
        badge_fg,
    );

    let badge_w = badge_galley.size().x + 14.0;
    let badge_h = 18.0;
    let pill_h = 28.0;
    let pill_w = (12.0 + badge_w + 10.0 + spec_galley.size().x + 14.0)
        .min(ui.available_width() - 16.0)
        .max(120.0);

    let (rect, _) = ui.allocate_exact_size(egui::vec2(pill_w, pill_h), egui::Sense::hover());
    let p = ui.painter();

    p.rect(
        rect,
        egui::Rounding::same(14.0),
        pal.glass_pill,
        egui::Stroke::new(1.0_f32, pal.glass_border),
    );
    paint_glass_specular_top(p, rect, 14.0, pal);

    let badge_rect = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 8.0, rect.center().y - badge_h * 0.5),
        egui::vec2(badge_w, badge_h),
    );
    p.rect(
        badge_rect,
        egui::Rounding::same(6.0),
        badge_bg,
        egui::Stroke::new(1.0_f32, badge_border),
    );
    p.galley(
        egui::pos2(
            badge_rect.center().x - badge_galley.size().x * 0.5,
            badge_rect.center().y - badge_galley.size().y * 0.5,
        ),
        badge_galley,
        badge_fg,
    );

    let text_x = badge_rect.right() + 10.0;
    let text_y = rect.center().y - spec_galley.size().y * 0.5;
    p.galley(egui::pos2(text_x, text_y), spec_galley, pal.text_primary);
}

/// Progress bar pemutaran bergaya Samsung One UI (gelombang sinusoidal animasi saat play,
/// melurus halus saat pause, handle kapsul vertikal, dan tooltip pratinjau waktu)
#[allow(clippy::too_many_arguments)]
pub fn ramp_oneui_seek_bar(
    ui: &mut egui::Ui,
    value: &mut f32,
    min: f32,
    max: f32,
    width: f32,
    enabled: bool,
    wave_amp: f32,
    time: f64,
    accent: AccentTheme,
    pal: &ThemePalette,
) -> egui::Response {
    let desired_size = egui::vec2(width.max(80.0), 22.0);
    let sense = if enabled {
        egui::Sense::click_and_drag()
    } else {
        egui::Sense::hover()
    };
    let (rect, mut response) = ui.allocate_exact_size(desired_size, sense);

    let hover_pos = response.hover_pos();
    if enabled && (response.clicked() || response.dragged()) {
        if let Some(pos) = response.interact_pointer_pos() {
            let t = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            *value = min + t * (max - min);
            response.mark_changed();
        }
    }

    let frac = if max > min {
        ((*value - min) / (max - min)).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let active = response.hovered() || response.dragged();
    let cy = rect.center().y;
    let acc_fill = accent.fill_accent(pal.mode);
    let acc_bright = accent.text_accent(pal.mode);
    let wave_col = if active { acc_bright } else { acc_fill };

    let thumb_x = (rect.left() + rect.width() * frac).clamp(rect.left() + 3.0, rect.right() - 3.0);
    let thumb_w = if active { 6.5 } else { 5.2 };
    let thumb_h = if active { 18.0 } else { 15.0 };
    let gap = thumb_w * 0.5 + 4.5;

    let painter = ui.painter();

    // 1. Bagian belum diputar (kanan): rel lurus frosted glass bersih
    let unplayed_start = (thumb_x + gap).min(rect.right());
    if rect.right() - unplayed_start > 2.0 {
        let rail_h = 3.4;
        let unplayed_rect = egui::Rect::from_min_max(
            egui::pos2(unplayed_start, cy - rail_h * 0.5),
            egui::pos2(rect.right(), cy + rail_h * 0.5),
        );
        painter.rect_filled(unplayed_rect, egui::Rounding::same(2.0), pal.track_rail);
    }

    // 2. Bagian sudah diputar (kiri): gelombang sinusoidal animasi khas One UI
    let played_end = (thumb_x - gap).max(rect.left());
    let played_len = played_end - rect.left();
    if played_len > 1.5 {
        let amp = (wave_amp.clamp(0.0, 1.0)) * if active { 3.6 } else { 3.1 };
        let wavelength = 24.0_f32;
        let freq = (2.0 * PI) / wavelength;
        let phase = (time as f32) * 3.8;
        let stroke_w = if active { 3.6 } else { 3.1 };

        if amp < 0.08 {
            // Saat pause/rata, gambar garis kapsul halus berkecepatan tinggi
            let line_r = egui::Rect::from_min_max(
                egui::pos2(rect.left(), cy - stroke_w * 0.5),
                egui::pos2(played_end, cy + stroke_w * 0.5),
            );
            painter.rect_filled(line_r, egui::Rounding::same(stroke_w * 0.5), wave_col);
        } else {
            let steps = ((played_len / 2.2).ceil() as usize).clamp(4, 320);
            let mut pts = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let u = i as f32 / steps as f32;
                let x = rect.left() + played_len * u;
                // Taper lembut di ujung kiri & dekat handle agar transisi super organik
                let edge_fade_l = ((x - rect.left()) / 10.0).clamp(0.0, 1.0);
                let edge_fade_r = ((played_end - x) / 10.0).clamp(0.0, 1.0);
                let env = edge_fade_l.min(edge_fade_r);
                let y = cy + (x * freq - phase).sin() * amp * env;
                pts.push(egui::pos2(x, y));
            }

            // Glow lembut di belakang gelombang
            let glow_col = egui::Color32::from_rgba_unmultiplied(
                acc_fill.r(),
                acc_fill.g(),
                acc_fill.b(),
                if active { 70 } else { 40 },
            );
            painter.add(egui::Shape::line(
                pts.clone(),
                egui::Stroke::new(stroke_w + 3.5, glow_col),
            ));
            painter.add(egui::Shape::line(pts, egui::Stroke::new(stroke_w, wave_col)));
        }
    }

    // 3. Handle kapsul vertikal khas Samsung One UI
    let thumb_rect =
        egui::Rect::from_center_size(egui::pos2(thumb_x, cy), egui::vec2(thumb_w, thumb_h));
    if enabled {
        if active {
            let halo = thumb_rect.expand(3.0);
            painter.rect_filled(
                halo,
                egui::Rounding::same(halo.width() * 0.5),
                egui::Color32::from_rgba_unmultiplied(acc_fill.r(), acc_fill.g(), acc_fill.b(), 62),
            );
        }
        let handle_fill = match pal.mode {
            ThemeMode::Dark => egui::Color32::WHITE,
            ThemeMode::Light => acc_fill,
        };
        let handle_stroke = match pal.mode {
            ThemeMode::Dark => acc_fill,
            ThemeMode::Light => egui::Color32::WHITE,
        };
        painter.rect(
            thumb_rect,
            egui::Rounding::same(thumb_w * 0.5),
            handle_fill,
            egui::Stroke::new(1.2_f32, handle_stroke),
        );
    }

    // 4. Pratinjau tooltip waktu kaca saat hover / drag (di layer Tooltip agar tidak terpotong & tidak menutupi tombol Play)
    if enabled && (response.hovered() || response.dragged()) {
        if let Some(pos) = hover_pos.or_else(|| response.interact_pointer_pos()) {
            let t = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            let hover_sec = min + t * (max - min);
            let label = format_durasi(Duration::from_secs_f32(hover_sec));
            let is_mini_win = ui.ctx().screen_rect().height() < 260.0;
            let tip_y = if is_mini_win {
                rect.top() - 12.0
            } else {
                rect.bottom() + 11.0
            };
            let tip_pos = egui::pos2(
                pos.x.clamp(rect.left() + 24.0, rect.right() - 24.0),
                tip_y,
            );
            let tip_rect = egui::Rect::from_center_size(tip_pos, egui::vec2(48.0, 20.0));
            let tip_painter = ui.ctx().layer_painter(egui::LayerId::new(
                egui::Order::Tooltip,
                ui.id().with("oneui_seek_tip"),
            ));
            tip_painter.rect(
                tip_rect,
                egui::Rounding::same(7.0),
                pal.glass_modal,
                egui::Stroke::new(1.0_f32, pal.glass_border_strong),
            );
            tip_painter.text(
                tip_pos,
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::monospace(10.0),
                pal.text_primary,
            );
        }
    }

    response
}

/// Seek bar presisi bergaya glass dengan glow accent + pratinjau tooltip waktu saat hover
pub fn ramp_seek_bar(
    ui: &mut egui::Ui,
    value: &mut f32,
    min: f32,
    max: f32,
    width: f32,
    enabled: bool,
    accent: AccentTheme,
    pal: &ThemePalette,
) -> egui::Response {
    let desired_size = egui::vec2(width.max(60.0), 18.0);
    let sense = if enabled {
        egui::Sense::click_and_drag()
    } else {
        egui::Sense::hover()
    };
    let (rect, mut response) = ui.allocate_exact_size(desired_size, sense);

    let hover_pos = response.hover_pos();
    if enabled && (response.clicked() || response.dragged()) {
        if let Some(pos) = response.interact_pointer_pos() {
            let t = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            *value = min + t * (max - min);
            response.mark_changed();
        }
    }

    let frac = if max > min {
        ((*value - min) / (max - min)).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let active = response.hovered() || response.dragged();
    let track_h = if active { 4.5 } else { 3.5 };
    let cy = rect.center().y;
    let acc_fill = accent.fill_accent(pal.mode);

    let full_track = egui::Rect::from_min_max(
        egui::pos2(rect.left(), cy - track_h / 2.0),
        egui::pos2(rect.right(), cy + track_h / 2.0),
    );
    let active_x = rect.left() + rect.width() * frac;
    let active_track = egui::Rect::from_min_max(
        egui::pos2(rect.left(), cy - track_h / 2.0),
        egui::pos2(active_x, cy + track_h / 2.0),
    );

    let painter = ui.painter();
    painter.rect_filled(full_track, egui::Rounding::same(2.0), pal.track_rail);

    if frac > 0.005 {
        let glow_col = egui::Color32::from_rgba_unmultiplied(
            acc_fill.r(),
            acc_fill.g(),
            acc_fill.b(),
            if active { 75 } else { 38 },
        );
        painter.rect_filled(
            active_track.expand2(egui::vec2(0.0, 2.0)),
            egui::Rounding::same(3.0),
            glow_col,
        );
    }

    painter.rect_filled(
        active_track,
        egui::Rounding::same(2.0),
        if active {
            accent.text_accent(pal.mode)
        } else {
            acc_fill
        },
    );

    if enabled {
        let knob_r = if active { 6.0 } else { 4.0 };
        if active {
            painter.circle_filled(
                egui::pos2(active_x, cy),
                knob_r + 3.5,
                egui::Color32::from_rgba_unmultiplied(acc_fill.r(), acc_fill.g(), acc_fill.b(), 58),
            );
        }
        painter.circle_filled(egui::pos2(active_x, cy), knob_r, egui::Color32::WHITE);
        painter.circle_stroke(
            egui::pos2(active_x, cy),
            knob_r,
            egui::Stroke::new(1.5_f32, acc_fill),
        );
    }

    if enabled && response.hovered() && !response.dragged() {
        if let Some(pos) = hover_pos {
            let t = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            let hover_sec = min + t * (max - min);
            let label = format_durasi(Duration::from_secs_f32(hover_sec));
            let tip_pos = egui::pos2(
                pos.x.clamp(rect.left() + 20.0, rect.right() - 20.0),
                rect.top() - 12.0,
            );
            let tip_rect = egui::Rect::from_center_size(tip_pos, egui::vec2(46.0, 19.0));
            painter.rect(
                tip_rect,
                egui::Rounding::same(6.0),
                pal.glass_modal,
                egui::Stroke::new(1.0_f32, pal.glass_border_strong),
            );
            painter.text(
                tip_pos,
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::monospace(10.0),
                pal.text_primary,
            );
        }
    }

    response
}

/// Tombol Play/Pause bulat dengan efek glass halo
pub fn ramp_play_button(
    ui: &mut egui::Ui,
    is_paused: bool,
    diameter: f32,
    accent: AccentTheme,
    pal: &ThemePalette,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(diameter, diameter), egui::Sense::click());
    let c = rect.center();
    let scale = if resp.is_pointer_button_down_on() {
        0.95
    } else if resp.hovered() {
        1.06
    } else {
        1.0
    };
    let r = (diameter / 2.0) * scale;
    let painter = ui.painter();
    let acc = accent.fill_accent(pal.mode);

    let halo_alpha = if resp.hovered() { 76 } else { 38 };
    painter.circle_filled(
        c,
        r + 4.0,
        egui::Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), halo_alpha),
    );
    painter.circle_filled(
        c,
        r,
        if resp.hovered() {
            accent.primary()
        } else {
            acc
        },
    );
    painter.circle_stroke(
        c,
        r,
        egui::Stroke::new(
            1.0_f32,
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 80),
        ),
    );

    let icon_col = pal.text_on_accent;
    if is_paused {
        let s = diameter * 0.21;
        let pts = vec![
            egui::pos2(c.x - s * 0.58 + 1.5, c.y - s),
            egui::pos2(c.x + s * 1.12 + 1.5, c.y),
            egui::pos2(c.x - s * 0.58 + 1.5, c.y + s),
        ];
        painter.add(egui::Shape::convex_polygon(pts, icon_col, egui::Stroke::NONE));
    } else {
        let bw = diameter * 0.12;
        let bh = diameter * 0.36;
        let gap = diameter * 0.085;
        let left_bar = egui::Rect::from_center_size(
            egui::pos2(c.x - gap - bw / 2.0, c.y),
            egui::vec2(bw, bh),
        );
        let right_bar = egui::Rect::from_center_size(
            egui::pos2(c.x + gap + bw / 2.0, c.y),
            egui::vec2(bw, bh),
        );
        painter.rect_filled(left_bar, egui::Rounding::same(1.5), icon_col);
        painter.rect_filled(right_bar, egui::Rounding::same(1.5), icon_col);
    }

    resp
}

/// Tombol Prev / Next vektor
pub fn ramp_skip_button(
    ui: &mut egui::Ui,
    is_next: bool,
    size: f32,
    pal: &ThemePalette,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let c = rect.center();
    let painter = ui.painter();

    if resp.hovered() {
        painter.circle_filled(c, size * 0.48, pal.glass_elevated);
        painter.circle_stroke(c, size * 0.48, egui::Stroke::new(1.0_f32, pal.glass_border));
    }

    let col = if resp.hovered() {
        pal.text_primary
    } else {
        pal.text_secondary
    };

    let s = size * 0.22;
    let bar_w = 2.2;
    if is_next {
        let pts = vec![
            egui::pos2(c.x - s, c.y - s),
            egui::pos2(c.x + s * 0.72, c.y),
            egui::pos2(c.x - s, c.y + s),
        ];
        painter.add(egui::Shape::convex_polygon(pts, col, egui::Stroke::NONE));
        let bar = egui::Rect::from_center_size(
            egui::pos2(c.x + s * 0.88, c.y),
            egui::vec2(bar_w, s * 2.0),
        );
        painter.rect_filled(bar, egui::Rounding::same(1.0), col);
    } else {
        let pts = vec![
            egui::pos2(c.x + s, c.y - s),
            egui::pos2(c.x - s * 0.72, c.y),
            egui::pos2(c.x + s, c.y + s),
        ];
        painter.add(egui::Shape::convex_polygon(pts, col, egui::Stroke::NONE));
        let bar = egui::Rect::from_center_size(
            egui::pos2(c.x - s * 0.88, c.y),
            egui::vec2(bar_w, s * 2.0),
        );
        painter.rect_filled(bar, egui::Rounding::same(1.0), col);
    }

    resp
}

/// Tombol Shuffle vektor
pub fn ramp_shuffle_button(
    ui: &mut egui::Ui,
    active: bool,
    accent: AccentTheme,
    pal: &ThemePalette,
    lang: AppLanguage,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::click());
    let c = rect.center();
    let p = ui.painter();
    if resp.hovered() {
        p.circle_filled(c, 14.0, pal.glass_elevated);
        p.circle_stroke(c, 14.0, egui::Stroke::new(1.0_f32, pal.glass_border));
    }
    let acc = accent.text_accent(pal.mode);
    let col = if active {
        acc
    } else if resp.hovered() {
        pal.text_primary
    } else {
        pal.text_secondary
    };
    let st = egui::Stroke::new(1.7_f32, col);

    p.line_segment(
        [egui::pos2(c.x - 7.0, c.y - 4.0), egui::pos2(c.x - 2.0, c.y - 4.0)],
        st,
    );
    p.line_segment(
        [egui::pos2(c.x - 2.0, c.y - 4.0), egui::pos2(c.x + 3.0, c.y + 4.0)],
        st,
    );
    p.line_segment(
        [egui::pos2(c.x + 3.0, c.y + 4.0), egui::pos2(c.x + 7.0, c.y + 4.0)],
        st,
    );

    p.line_segment(
        [egui::pos2(c.x - 7.0, c.y + 4.0), egui::pos2(c.x - 2.0, c.y + 4.0)],
        st,
    );
    p.line_segment(
        [egui::pos2(c.x - 2.0, c.y + 4.0), egui::pos2(c.x + 3.0, c.y - 4.0)],
        st,
    );
    p.line_segment(
        [egui::pos2(c.x + 3.0, c.y - 4.0), egui::pos2(c.x + 7.0, c.y - 4.0)],
        st,
    );

    for dy in [-4.0_f32, 4.0_f32] {
        p.line_segment(
            [
                egui::pos2(c.x + 4.5, c.y + dy - 2.3),
                egui::pos2(c.x + 7.3, c.y + dy),
            ],
            st,
        );
        p.line_segment(
            [
                egui::pos2(c.x + 4.5, c.y + dy + 2.3),
                egui::pos2(c.x + 7.3, c.y + dy),
            ],
            st,
        );
    }

    if active {
        p.circle_filled(egui::pos2(c.x, rect.bottom() - 2.5), 1.8, acc);
    }
    resp.on_hover_text(if active {
        tr(lang, "Shuffle: Aktif", "Shuffle: On")
    } else {
        tr(lang, "Shuffle: Mati", "Shuffle: Off")
    })
}

/// Tombol Repeat vektor (Off / All / One)
pub fn ramp_repeat_button(
    ui: &mut egui::Ui,
    mode: RepeatMode,
    accent: AccentTheme,
    pal: &ThemePalette,
    lang: AppLanguage,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::click());
    let c = rect.center();
    let p = ui.painter();
    let active = mode != RepeatMode::Off;
    if resp.hovered() {
        p.circle_filled(c, 14.0, pal.glass_elevated);
        p.circle_stroke(c, 14.0, egui::Stroke::new(1.0_f32, pal.glass_border));
    }
    let acc = accent.text_accent(pal.mode);
    let col = if active {
        acc
    } else if resp.hovered() {
        pal.text_primary
    } else {
        pal.text_secondary
    };
    let st = egui::Stroke::new(1.7_f32, col);

    let box_r = egui::Rect::from_center_size(c, egui::vec2(14.0, 9.0));
    p.rect_stroke(box_r, egui::Rounding::same(3.5), st);
    p.line_segment(
        [
            egui::pos2(box_r.right() - 2.5, box_r.top() - 2.5),
            egui::pos2(box_r.right() + 0.5, box_r.top()),
        ],
        st,
    );
    p.line_segment(
        [
            egui::pos2(box_r.right() - 2.5, box_r.top() + 2.5),
            egui::pos2(box_r.right() + 0.5, box_r.top()),
        ],
        st,
    );

    if mode == RepeatMode::One {
        p.text(
            c,
            egui::Align2::CENTER_CENTER,
            "1",
            egui::FontId::proportional(8.5),
            acc,
        );
    }
    if active {
        p.circle_filled(egui::pos2(c.x, rect.bottom() - 2.5), 1.8, acc);
    }

    let tip = match mode {
        RepeatMode::Off => tr(lang, "Repeat: Mati", "Repeat: Off"),
        RepeatMode::All => tr(lang, "Repeat: Semua Lagu", "Repeat: All"),
        RepeatMode::One => tr(lang, "Repeat: Ulangi Satu Lagu", "Repeat: One"),
    };
    resp.on_hover_text(tip)
}

/// Tombol "+" vektor untuk menambahkan lagu ke Playlist
pub fn ramp_add_playlist_button(
    ui: &mut egui::Ui,
    size: f32,
    accent: AccentTheme,
    pal: &ThemePalette,
    lang: AppLanguage,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let c = rect.center();
    let p = ui.painter();
    if resp.hovered() {
        p.circle_filled(c, size * 0.46, accent.soft_bg(pal.mode));
    }
    let col = if resp.hovered() {
        accent.text_accent(pal.mode)
    } else {
        pal.text_secondary
    };
    let s = size * 0.24;
    let st = egui::Stroke::new(1.6_f32, col);
    p.line_segment([egui::pos2(c.x - s, c.y), egui::pos2(c.x + s, c.y)], st);
    p.line_segment([egui::pos2(c.x, c.y - s), egui::pos2(c.x, c.y + s)], st);
    resp.on_hover_text(tr(lang, "Tambahkan ke Playlist", "Add to Playlist"))
}

/// Tombol Hati Favorit vektor
pub fn ramp_heart_button(
    ui: &mut egui::Ui,
    is_fav: bool,
    size: f32,
    pal: &ThemePalette,
    lang: AppLanguage,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let c = rect.center();
    let p = ui.painter();
    if resp.hovered() {
        p.circle_filled(c, size * 0.46, pal.glass_elevated);
    }

    let col = if is_fav {
        pal.favorite_rose
    } else if resp.hovered() {
        pal.text_primary
    } else {
        pal.text_secondary
    };

    let s = size * 0.21;
    let pts = vec![
        egui::pos2(c.x, c.y + s * 1.15),
        egui::pos2(c.x - s * 1.25, c.y - s * 0.1),
        egui::pos2(c.x - s * 0.68, c.y - s * 0.95),
        egui::pos2(c.x, c.y - s * 0.35),
        egui::pos2(c.x + s * 0.68, c.y - s * 0.95),
        egui::pos2(c.x + s * 1.25, c.y - s * 0.1),
    ];

    if is_fav {
        p.circle_filled(egui::pos2(c.x - s * 0.52, c.y - s * 0.3), s * 0.56, col);
        p.circle_filled(egui::pos2(c.x + s * 0.52, c.y - s * 0.3), s * 0.56, col);
        let tri = vec![
            egui::pos2(c.x - s * 1.04, c.y - s * 0.08),
            egui::pos2(c.x + s * 1.04, c.y - s * 0.08),
            egui::pos2(c.x, c.y + s * 1.05),
        ];
        p.add(egui::Shape::convex_polygon(tri, col, egui::Stroke::NONE));
    } else {
        let mut closed = pts;
        closed.push(closed[0]);
        p.add(egui::Shape::line(closed, egui::Stroke::new(1.5_f32, col)));
    }

    resp.on_hover_text(if is_fav {
        tr(lang, "Hapus dari Favorit (F)", "Remove from Favorites (F)")
    } else {
        tr(lang, "Tambah ke Favorit (F)", "Add to Favorites (F)")
    })
}

/// Tombol Toggle Drawer Antrean Putar (Queue)
pub fn ramp_queue_button(
    ui: &mut egui::Ui,
    open: bool,
    accent: AccentTheme,
    pal: &ThemePalette,
    lang: AppLanguage,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::click());
    let c = rect.center();
    let p = ui.painter();
    if open {
        p.rect(
            rect.shrink(1.5),
            egui::Rounding::same(8.0),
            accent.soft_bg(pal.mode),
            egui::Stroke::new(1.0_f32, accent.border_tint(pal.mode)),
        );
    } else if resp.hovered() {
        p.rect(
            rect.shrink(1.5),
            egui::Rounding::same(8.0),
            pal.glass_elevated,
            egui::Stroke::new(1.0_f32, pal.glass_border),
        );
    }

    let col = if open {
        accent.text_accent(pal.mode)
    } else if resp.hovered() {
        pal.text_primary
    } else {
        pal.text_secondary
    };
    let st = egui::Stroke::new(1.7_f32, col);
    for dy in [-4.5_f32, 0.0, 4.5] {
        p.line_segment(
            [egui::pos2(c.x - 6.5, c.y + dy), egui::pos2(c.x + 6.5, c.y + dy)],
            st,
        );
    }
    resp.on_hover_text(tr(lang, "Antrean Putar (Q)", "Play Queue (Q)"))
}

/// Kontrol Volume Presisi 120-Step bergaya glass
pub struct VolumeInteraction {
    pub changed: bool,
    pub finished: bool,
    pub toggled_mute: bool,
}

pub fn ramp_volume_control(
    ui: &mut egui::Ui,
    volume: &mut f32,
    muted: bool,
    accent: AccentTheme,
    pal: &ThemePalette,
    lang: AppLanguage,
) -> VolumeInteraction {
    let mut out = VolumeInteraction {
        changed: false,
        finished: false,
        toggled_mute: false,
    };

    let display_vol = if muted { 0.0 } else { *volume };
    let steps = volume_to_steps(display_vol);

    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = SPACE_SM;

        let (dial_rect, dial_resp) =
            ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::click());
        let c = dial_rect.center();
        let p = ui.painter();

        let dial_bg = if dial_resp.hovered() {
            pal.glass_card_hover
        } else {
            pal.glass_elevated
        };
        p.circle_filled(c, 13.0, dial_bg);
        p.circle_stroke(c, 13.0, egui::Stroke::new(1.0_f32, pal.glass_border_strong));

        let frac = (steps as f32 / MAX_VOLUME_STEPS as f32).clamp(0.0, 1.0);
        if frac > 0.01 {
            let start_ang = PI * 0.75;
            let sweep = PI * 1.5 * frac;
            let segs = 20;
            let mut pts = Vec::with_capacity(segs + 1);
            for i in 0..=segs {
                let a = start_ang + sweep * (i as f32 / segs as f32);
                pts.push(egui::pos2(c.x + a.cos() * 11.2, c.y + a.sin() * 11.2));
            }
            p.add(egui::Shape::line(
                pts,
                egui::Stroke::new(2.0_f32, accent.fill_accent(pal.mode)),
            ));
        }

        let sp_col = if muted || steps == 0 {
            pal.danger_red
        } else {
            pal.text_primary
        };
        let cone = vec![
            egui::pos2(c.x - 4.5, c.y - 2.0),
            egui::pos2(c.x - 2.0, c.y - 2.0),
            egui::pos2(c.x + 1.5, c.y - 4.8),
            egui::pos2(c.x + 1.5, c.y + 4.8),
            egui::pos2(c.x - 2.0, c.y + 2.0),
            egui::pos2(c.x - 4.5, c.y + 2.0),
        ];
        p.add(egui::Shape::convex_polygon(cone, sp_col, egui::Stroke::NONE));
        if muted || steps == 0 {
            p.line_segment(
                [
                    egui::pos2(c.x + 2.5, c.y - 2.5),
                    egui::pos2(c.x + 6.0, c.y + 2.5),
                ],
                egui::Stroke::new(1.5_f32, pal.danger_red),
            );
            p.line_segment(
                [
                    egui::pos2(c.x + 6.0, c.y - 2.5),
                    egui::pos2(c.x + 2.5, c.y + 2.5),
                ],
                egui::Stroke::new(1.5_f32, pal.danger_red),
            );
        }

        if dial_resp.clicked() {
            out.toggled_mute = true;
        }
        if dial_resp.hovered() {
            let scroll = ui.input(|i| i.raw_scroll_delta.y);
            if scroll.abs() > 0.1 {
                let delta = if scroll > 0.0 { 0.025 } else { -0.025 };
                *volume = (*volume + delta).clamp(0.0, 1.5);
                out.changed = true;
                out.finished = true;
            }
        }
        dial_resp.on_hover_text(tr(
            lang,
            "Klik: Mute/Unmute (M) • Scroll: Atur Volume",
            "Click: Mute/Unmute (M) • Scroll: Volume",
        ));

        let mut slider_val = display_vol;
        let sl = ramp_seek_bar(ui, &mut slider_val, 0.0, 1.5, 86.0, true, accent, pal);
        if sl.changed() {
            *volume = slider_val;
            out.changed = true;
        }
        if sl.drag_stopped() || sl.clicked() {
            out.finished = true;
        }
        if sl.hovered() {
            let scroll = ui.input(|i| i.raw_scroll_delta.y);
            if scroll.abs() > 0.1 {
                let delta = if scroll > 0.0 { 0.025 } else { -0.025 };
                *volume = (*volume + delta).clamp(0.0, 1.5);
                out.changed = true;
                out.finished = true;
            }
        }

        ui.allocate_ui(egui::vec2(28.0, 18.0), |ui| {
            ui.label(
                egui::RichText::new(format!("{:03}", steps))
                    .monospace()
                    .strong()
                    .size(11.5)
                    .color(if muted {
                        pal.danger_red
                    } else {
                        accent.text_accent(pal.mode)
                    }),
            )
            .on_hover_text(format!("Volume: {} / {}", steps, MAX_VOLUME_STEPS));
        });
    });

    out
}

/// Equalizer animasi 3-bar untuk baris lagu yang sedang diputar
pub fn ramp_animated_eq(
    ui: &mut egui::Ui,
    playing: bool,
    time: f64,
    accent: AccentTheme,
    pal: &ThemePalette,
) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 13.0), egui::Sense::hover());
    let col = if playing {
        accent.text_accent(pal.mode)
    } else {
        pal.text_muted
    };
    let heights = if playing {
        let t = time as f32;
        [
            0.35 + 0.62 * (t * 7.2).sin().abs(),
            0.30 + 0.68 * (t * 9.5 + 1.3).sin().abs(),
            0.35 + 0.60 * (t * 6.4 + 2.5).sin().abs(),
        ]
    } else {
        [0.32, 0.45, 0.28]
    };

    for (i, h) in heights.iter().enumerate() {
        let x = rect.left() + i as f32 * 4.5;
        let bh = rect.height() * h;
        let bar = egui::Rect::from_min_max(
            egui::pos2(x, rect.bottom() - bh),
            egui::pos2(x + 2.6, rect.bottom()),
        );
        ui.painter()
            .rect_filled(bar, egui::Rounding::same(1.0), col);
    }
}

/// Chevron vektor untuk lipat/buka grup artis/album
pub fn ramp_toggle_chevron(ui: &mut egui::Ui, collapsed: bool, color: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
    let c = rect.center();
    let st = egui::Stroke::new(1.7_f32, color);
    if collapsed {
        ui.painter().line_segment(
            [egui::pos2(c.x - 2.0, c.y - 4.0), egui::pos2(c.x + 2.5, c.y)],
            st,
        );
        ui.painter().line_segment(
            [egui::pos2(c.x + 2.5, c.y), egui::pos2(c.x - 2.0, c.y + 4.0)],
            st,
        );
    } else {
        ui.painter().line_segment(
            [egui::pos2(c.x - 4.0, c.y - 2.0), egui::pos2(c.x, c.y + 2.5)],
            st,
        );
        ui.painter().line_segment(
            [egui::pos2(c.x, c.y + 2.5), egui::pos2(c.x + 4.0, c.y - 2.0)],
            st,
        );
    }
}

/// Jenis ikon sidebar
#[derive(Clone, Copy)]
pub enum SidebarIcon {
    NowPlaying,
    AllSongs,
    Playlist,
    Favorite,
    Recent,
    Folder,
    Artist,
    Album,
    Genre,
    Stats,
    Settings,
}

/// Item navigasi sidebar bergaya glass pill dengan ikon vektor & counter
pub fn ramp_sidebar_item(
    ui: &mut egui::Ui,
    icon: SidebarIcon,
    label: &str,
    count: Option<usize>,
    active: bool,
    accent: AccentTheme,
    pal: &ThemePalette,
) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), egui::Sense::click());
    let p = ui.painter();
    let acc_txt = accent.text_accent(pal.mode);

    if active {
        p.rect(
            rect,
            egui::Rounding::same(9.0),
            accent.soft_bg(pal.mode),
            egui::Stroke::new(1.0_f32, accent.border_tint(pal.mode)),
        );
        paint_glass_specular_top(p, rect, 9.0, pal);
        let pill = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 3.0, rect.center().y),
            egui::vec2(3.0, 16.0),
        );
        p.rect_filled(pill, egui::Rounding::same(2.0), accent.fill_accent(pal.mode));
    } else if resp.hovered() {
        p.rect(
            rect,
            egui::Rounding::same(9.0),
            pal.glass_card_hover,
            egui::Stroke::new(1.0_f32, pal.glass_border),
        );
    }

    let fg = if active {
        acc_txt
    } else if resp.hovered() {
        pal.text_primary
    } else {
        pal.text_secondary
    };

    let ic = egui::pos2(rect.left() + 18.0, rect.center().y);
    let st = egui::Stroke::new(1.5_f32, fg);
    match icon {
        SidebarIcon::NowPlaying => {
            p.circle_stroke(ic, 6.0, st);
            p.circle_filled(ic, 1.8, fg);
        }
        SidebarIcon::AllSongs => {
            p.circle_filled(egui::pos2(ic.x - 3.0, ic.y + 3.0), 2.2, fg);
            p.circle_filled(egui::pos2(ic.x + 3.0, ic.y + 2.0), 2.2, fg);
            p.line_segment(
                [egui::pos2(ic.x - 1.0, ic.y + 3.0), egui::pos2(ic.x - 1.0, ic.y - 4.5)],
                st,
            );
            p.line_segment(
                [egui::pos2(ic.x + 5.0, ic.y + 2.0), egui::pos2(ic.x + 5.0, ic.y - 5.5)],
                st,
            );
            p.line_segment(
                [egui::pos2(ic.x - 1.0, ic.y - 4.5), egui::pos2(ic.x + 5.0, ic.y - 5.5)],
                st,
            );
        }
        SidebarIcon::Playlist => {
            p.line_segment(
                [egui::pos2(ic.x - 5.5, ic.y - 4.0), egui::pos2(ic.x + 4.5, ic.y - 4.0)],
                st,
            );
            p.line_segment(
                [egui::pos2(ic.x - 5.5, ic.y), egui::pos2(ic.x + 2.0, ic.y)],
                st,
            );
            p.line_segment(
                [egui::pos2(ic.x - 5.5, ic.y + 4.0), egui::pos2(ic.x + 0.5, ic.y + 4.0)],
                st,
            );
            let tri = vec![
                egui::pos2(ic.x + 2.5, ic.y + 1.0),
                egui::pos2(ic.x + 6.5, ic.y + 3.5),
                egui::pos2(ic.x + 2.5, ic.y + 6.0),
            ];
            p.add(egui::Shape::convex_polygon(tri, fg, egui::Stroke::NONE));
        }
        SidebarIcon::Favorite => {
            p.circle_filled(egui::pos2(ic.x - 2.3, ic.y - 1.5), 2.5, fg);
            p.circle_filled(egui::pos2(ic.x + 2.3, ic.y - 1.5), 2.5, fg);
            let tri = vec![
                egui::pos2(ic.x - 4.7, ic.y - 0.5),
                egui::pos2(ic.x + 4.7, ic.y - 0.5),
                egui::pos2(ic.x, ic.y + 4.8),
            ];
            p.add(egui::Shape::convex_polygon(tri, fg, egui::Stroke::NONE));
        }
        SidebarIcon::Recent => {
            p.circle_stroke(ic, 5.5, st);
            p.line_segment([ic, egui::pos2(ic.x, ic.y - 3.2)], st);
            p.line_segment([ic, egui::pos2(ic.x + 2.8, ic.y + 1.0)], st);
        }
        SidebarIcon::Folder => {
            let r =
                egui::Rect::from_center_size(egui::pos2(ic.x, ic.y + 1.0), egui::vec2(11.0, 7.5));
            p.rect_stroke(r, egui::Rounding::same(1.5), st);
            p.line_segment(
                [
                    egui::pos2(r.left() + 1.0, r.top() - 1.5),
                    egui::pos2(r.left() + 5.0, r.top() - 1.5),
                ],
                st,
            );
        }
        SidebarIcon::Artist => {
            p.circle_stroke(egui::pos2(ic.x, ic.y - 2.5), 2.6, st);
            let body =
                egui::Rect::from_center_size(egui::pos2(ic.x, ic.y + 3.8), egui::vec2(9.0, 4.2));
            p.rect_stroke(body, egui::Rounding::same(2.0), st);
        }
        SidebarIcon::Album => {
            let r = egui::Rect::from_center_size(ic, egui::vec2(10.5, 10.5));
            p.rect_stroke(r, egui::Rounding::same(2.0), st);
            p.circle_stroke(ic, 2.3, st);
        }
        SidebarIcon::Genre => {
            p.line_segment(
                [egui::pos2(ic.x - 4.5, ic.y - 2.0), egui::pos2(ic.x + 4.5, ic.y - 2.0)],
                st,
            );
            p.line_segment(
                [egui::pos2(ic.x - 4.5, ic.y + 2.0), egui::pos2(ic.x + 4.5, ic.y + 2.0)],
                st,
            );
            p.line_segment(
                [egui::pos2(ic.x - 2.0, ic.y - 5.0), egui::pos2(ic.x - 2.0, ic.y + 5.0)],
                st,
            );
            p.line_segment(
                [egui::pos2(ic.x + 2.0, ic.y - 5.0), egui::pos2(ic.x + 2.0, ic.y + 5.0)],
                st,
            );
        }
        SidebarIcon::Stats => {
            for (dx, h) in [(-4.0_f32, 4.0_f32), (0.0_f32, 8.5_f32), (4.0_f32, 6.0_f32)] {
                let r = egui::Rect::from_min_max(
                    egui::pos2(ic.x + dx - 1.3, ic.y + 5.0 - h),
                    egui::pos2(ic.x + dx + 1.3, ic.y + 5.0),
                );
                p.rect_filled(r, egui::Rounding::same(1.0), fg);
            }
        }
        SidebarIcon::Settings => {
            p.circle_stroke(ic, 3.2, st);
            for i in 0..8 {
                let ang = i as f32 * std::f32::consts::TAU / 8.0;
                let p1 = ic + egui::vec2(ang.cos(), ang.sin()) * 4.2;
                let p2 = ic + egui::vec2(ang.cos(), ang.sin()) * 6.2;
                p.line_segment([p1, p2], egui::Stroke::new(1.8_f32, fg));
            }
        }
    }

    p.text(
        egui::pos2(rect.left() + 34.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.0),
        if active { pal.text_primary } else { fg },
    );

    if let Some(n) = count {
        p.text(
            egui::pos2(rect.right() - 10.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            n.to_string(),
            egui::FontId::monospace(10.5),
            if active { acc_txt } else { pal.text_muted },
        );
    }

    resp
}

/// Dual Analog VU Meter berbingkai frosted glass
pub fn ramp_dual_vu_meter(
    ui: &mut egui::Ui,
    left_level: f32,
    right_level: f32,
    width: f32,
    height: f32,
    pal: &ThemePalette,
) {
    let (outer, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let p = ui.painter();

    p.rect(
        outer,
        egui::Rounding::same(14.0),
        pal.glass_pill,
        egui::Stroke::new(1.2_f32, pal.glass_border_strong),
    );
    paint_glass_specular_top(p, outer, 14.0, pal);

    let gap = 12.0;
    let pad = 12.0;
    let dial_w = ((outer.width() - pad * 2.0 - gap) / 2.0).max(100.0);
    let dial_h = (outer.height() - pad * 2.0).max(80.0);

    let left_rect = egui::Rect::from_min_size(
        egui::pos2(outer.left() + pad, outer.top() + pad),
        egui::vec2(dial_w, dial_h),
    );
    let right_rect = egui::Rect::from_min_size(
        egui::pos2(left_rect.right() + gap, outer.top() + pad),
        egui::vec2(dial_w, dial_h),
    );

    draw_single_vu_dial(p, left_rect, left_level, "CH-L");
    draw_single_vu_dial(p, right_rect, right_level, "CH-R");
}

fn draw_single_vu_dial(p: &egui::Painter, rect: egui::Rect, level: f32, ch_label: &str) {
    p.rect_filled(rect, egui::Rounding::same(9.0), VU_FACE_BG);
    let lower_warm = egui::Rect::from_min_max(
        egui::pos2(rect.left(), rect.center().y + rect.height() * 0.1),
        rect.max,
    );
    p.rect_filled(lower_warm, egui::Rounding::same(7.0), VU_FACE_WARM);
    p.rect_stroke(
        rect,
        egui::Rounding::same(9.0),
        egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(60, 54, 46)),
    );

    let pivot = egui::pos2(rect.center().x, rect.bottom() + rect.height() * 0.24);
    let radius = rect.height() * 0.88;

    let min_deg = -42.0_f32;
    let max_deg = 42.0_f32;
    let zero_deg = 16.0_f32;

    draw_vu_arc(p, pivot, radius, min_deg, zero_deg, 2.0, VU_INK);
    draw_vu_arc(p, pivot, radius, zero_deg, max_deg, 3.0, VU_RED_ZONE);

    let ticks: [(&str, f32, bool); 7] = [
        ("-20", -42.0, false),
        ("-10", -24.0, false),
        ("-5", -8.0, false),
        ("-3", 3.0, false),
        ("0", 16.0, false),
        ("+2", 30.0, true),
        ("+3", 42.0, true),
    ];

    for (lbl, deg, is_red) in ticks {
        let rad = (deg - 90.0).to_radians();
        let dir = egui::vec2(rad.cos(), rad.sin());
        let p_in = pivot + dir * (radius - 7.0);
        let p_out = pivot + dir * (radius + 3.0);
        let p_txt = pivot + dir * (radius + 13.0);
        let col = if is_red { VU_RED_ZONE } else { VU_INK };
        p.line_segment([p_in, p_out], egui::Stroke::new(1.5_f32, col));
        if rect.contains(p_txt) {
            p.text(
                p_txt,
                egui::Align2::CENTER_CENTER,
                lbl,
                egui::FontId::monospace(9.5),
                col,
            );
        }
    }

    p.text(
        egui::pos2(rect.center().x, rect.center().y + 10.0),
        egui::Align2::CENTER_CENTER,
        "VU",
        egui::FontId::proportional(15.0),
        VU_INK,
    );
    p.text(
        egui::pos2(rect.left() + 12.0, rect.bottom() - 10.0),
        egui::Align2::LEFT_BOTTOM,
        ch_label,
        egui::FontId::monospace(9.5),
        egui::Color32::from_rgb(95, 84, 70),
    );
    p.text(
        egui::pos2(rect.right() - 12.0, rect.bottom() - 10.0),
        egui::Align2::RIGHT_BOTTOM,
        "RAMP",
        egui::FontId::proportional(10.0),
        egui::Color32::from_rgb(95, 84, 70),
    );

    let clamped = level.clamp(0.0, 1.0);
    let curved = clamped.powf(0.55);
    let needle_deg = min_deg + (max_deg - min_deg) * curved;
    let needle_rad = (needle_deg - 90.0).to_radians();
    let dir = egui::vec2(needle_rad.cos(), needle_rad.sin());

    let needle_start = pivot + dir * (rect.height() * 0.25);
    let needle_tip = pivot + dir * (radius + 4.0);

    p.line_segment(
        [
            needle_start + egui::vec2(2.0, 2.0),
            needle_tip + egui::vec2(2.0, 2.0),
        ],
        egui::Stroke::new(2.2_f32, egui::Color32::from_black_alpha(45)),
    );
    p.line_segment(
        [needle_start, needle_tip],
        egui::Stroke::new(2.0_f32, VU_NEEDLE),
    );

    let cap_rect = egui::Rect::from_center_size(
        egui::pos2(rect.center().x, rect.bottom() - 2.0),
        egui::vec2(26.0, 10.0),
    );
    p.rect_filled(
        cap_rect,
        egui::Rounding::same(4.0),
        egui::Color32::from_rgb(30, 32, 38),
    );

    let glass = egui::Rect::from_min_max(
        rect.min + egui::vec2(2.0, 2.0),
        egui::pos2(rect.right() - 2.0, rect.top() + rect.height() * 0.22),
    );
    p.rect_filled(
        glass,
        egui::Rounding::same(6.0),
        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 32),
    );
}

fn draw_vu_arc(
    p: &egui::Painter,
    pivot: egui::Pos2,
    radius: f32,
    start_deg: f32,
    end_deg: f32,
    width: f32,
    color: egui::Color32,
) {
    let steps = 20;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let deg = start_deg + (end_deg - start_deg) * t;
        let rad = (deg - 90.0).to_radians();
        pts.push(pivot + egui::vec2(rad.cos(), rad.sin()) * radius);
    }
    p.add(egui::Shape::line(pts, egui::Stroke::new(width, color)));
}

/// 16-Band Real-Time Spectrum Analyzer bergaya frosted glass kapsul bercahaya + peak-hold
#[allow(clippy::too_many_arguments)]
pub fn ramp_spectrum_visualizer(
    ui: &mut egui::Ui,
    bands: &[f32; SPECTRUM_BANDS],
    peaks: &[f32; SPECTRUM_BANDS],
    width: f32,
    height: f32,
    is_playing: bool,
    time: f64,
    tint_color: Option<egui::Color32>,
    accent: AccentTheme,
    pal: &ThemePalette,
) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let p = ui.painter();

    p.rect(
        rect,
        egui::Rounding::same(14.0),
        pal.glass_pill,
        egui::Stroke::new(1.0_f32, pal.glass_border),
    );
    paint_glass_specular_top(p, rect, 14.0, pal);

    let show_axis = height >= 64.0;
    let pad_x = 14.0;
    let pad_top = 10.0;
    let pad_bot = if show_axis { 20.0 } else { 10.0 };
    let inner = egui::Rect::from_min_max(
        egui::pos2(rect.left() + pad_x, rect.top() + pad_top),
        egui::pos2(rect.right() - pad_x, rect.bottom() - pad_bot),
    );

    // Garis baseline tipis
    p.line_segment(
        [
            egui::pos2(inner.left(), inner.bottom() + 2.0),
            egui::pos2(inner.right(), inner.bottom() + 2.0),
        ],
        egui::Stroke::new(1.0_f32, pal.glass_divider),
    );

    let gap = (inner.width() * 0.015).clamp(5.0, 9.0);
    let bar_w = ((inner.width() - gap * (SPECTRUM_BANDS as f32 - 1.0)) / SPECTRUM_BANDS as f32)
        .max(4.0);
    let bar_r = (bar_w * 0.42).min(5.0);

    let base_col = tint_color.unwrap_or_else(|| accent.fill_accent(pal.mode));
    let mid_col = accent.text_accent(pal.mode);
    let t_now = time as f32;

    for i in 0..SPECTRUM_BANDS {
        let x = inner.left() + i as f32 * (bar_w + gap);
        let idle_wave = 0.065 + 0.035 * ((t_now * 1.4 + i as f32 * 0.42).sin() * 0.5 + 0.5);
        let level = if is_playing {
            bands[i].max(0.05).clamp(0.05, 1.0)
        } else {
            bands[i].max(idle_wave).clamp(0.05, 1.0)
        };
        let bar_h = (inner.height() * level).max(4.0);

        let bg_bar = egui::Rect::from_min_max(
            egui::pos2(x, inner.top()),
            egui::pos2(x + bar_w, inner.bottom()),
        );
        p.rect_filled(bg_bar, egui::Rounding::same(bar_r), pal.spec_bar_bg);

        let active_bar = egui::Rect::from_min_max(
            egui::pos2(x, inner.bottom() - bar_h),
            egui::pos2(x + bar_w, inner.bottom()),
        );

        let col = if level > 0.78 {
            pal.hires_gold
        } else if level > 0.44 {
            mid_col
        } else {
            base_col
        };

        // Bloom glow lembut di belakang bar aktif
        if is_playing && level > 0.20 {
            let glow_alpha = ((level * 48.0).clamp(10.0, 46.0)) as u8;
            let glow_rect = active_bar.expand2(egui::vec2(2.2, 1.8));
            p.rect_filled(
                glow_rect,
                egui::Rounding::same(bar_r + 2.0),
                egui::Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), glow_alpha),
            );
        }

        let bar_fill = if is_playing {
            col
        } else {
            egui::Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 135)
        };
        p.rect_filled(active_bar, egui::Rounding::same(bar_r), bar_fill);

        // Kilau inti vertikal tipis di puncak bar
        if bar_h > 10.0 {
            let crown_h = (bar_h * 0.28).min(8.0);
            let crown = egui::Rect::from_min_size(
                egui::pos2(x + 1.0, active_bar.top()),
                egui::vec2((bar_w - 2.0).max(2.0), crown_h),
            );
            p.rect_filled(
                crown,
                egui::Rounding::same(bar_r * 0.7),
                egui::Color32::from_rgba_unmultiplied(255, 255, 255, if is_playing { 62 } else { 24 }),
            );
        }

        if is_playing || peaks[i] > 0.08 {
            let pk = peaks[i].max(level).clamp(0.06, 1.0);
            let pk_y = inner.bottom() - inner.height() * pk;
            let cap = egui::Rect::from_min_max(
                egui::pos2(x + 0.5, (pk_y - 2.6).max(inner.top())),
                egui::pos2(x + bar_w - 0.5, pk_y.max(inner.top() + 2.6)),
            );
            let cap_col = if pk > 0.78 {
                pal.hires_gold
            } else {
                pal.text_primary
            };
            p.rect_filled(cap, egui::Rounding::same(1.5), cap_col);
        }
    }

    if show_axis {
        let axis_y = rect.bottom() - 9.0;
        let labels = [
            (0.02_f32, "60Hz"),
            (0.26_f32, "250Hz"),
            (0.50_f32, "1kHz"),
            (0.74_f32, "4kHz"),
            (0.98_f32, "16kHz"),
        ];
        for (frac, txt) in labels {
            let lx = inner.left() + inner.width() * frac;
            let align = if frac < 0.1 {
                egui::Align2::LEFT_CENTER
            } else if frac > 0.9 {
                egui::Align2::RIGHT_CENTER
            } else {
                egui::Align2::CENTER_CENTER
            };
            p.text(
                egui::pos2(lx, axis_y),
                align,
                txt,
                egui::FontId::monospace(8.5),
                pal.text_muted,
            );
        }
    }
}

/// Spinning Vinyl Deck dengan bingkai glass halo, tonearm animasi halus & label cross-fade
#[allow(clippy::too_many_arguments)]
pub fn ramp_vinyl_deck(
    ui: &mut egui::Ui,
    size: f32,
    album_art_prev: Option<&egui::TextureHandle>,
    album_art: Option<&egui::TextureHandle>,
    art_fade: f32,
    angle: f32,
    arm_pos: f32,
    swap_anim: f32,
    swipe_dx: f32,
    accent: AccentTheme,
    pal: &ThemePalette,
) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click_and_drag());
    let p = ui.painter().clone();
    let e = 1.0 - (1.0 - swap_anim.clamp(0.0, 1.0)).powi(3);
    let slide_x = (1.0 - e) * 22.0;
    let center = egui::pos2(
        rect.center().x - size * 0.03 - slide_x + swipe_dx * 0.55,
        rect.center().y,
    );
    let disc_r = size * 0.46 * (0.90 + 0.10 * e);

    // Shadow melayang bertingkat
    p.circle_filled(
        center + egui::vec2(0.0, 10.0),
        disc_r + 5.0,
        pal.shadow_color,
    );
    p.circle_stroke(
        center,
        disc_r + 4.0,
        egui::Stroke::new(1.5_f32, pal.glass_border_strong),
    );

    // Piringan vinyl
    p.circle_filled(center, disc_r, egui::Color32::from_rgb(15, 18, 24));
    p.circle_stroke(
        center,
        disc_r,
        egui::Stroke::new(
            1.6_f32,
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 42),
        ),
    );

    for i in 1..=8 {
        let r = disc_r * (0.48 + i as f32 * 0.062);
        let alpha = if i % 2 == 0 { 44 } else { 20 };
        p.circle_stroke(
            center,
            r,
            egui::Stroke::new(
                1.0_f32,
                egui::Color32::from_rgba_unmultiplied(210, 224, 255, alpha),
            ),
        );
    }

    // Kilau refleksi specular berputar pada piringan
    for offset in [0.0_f32, PI] {
        let a1 = angle + offset;
        let a2 = a1 + 0.36;
        let r_in = disc_r * 0.54;
        let r_out = disc_r * 0.95;
        let pts = vec![
            center + egui::vec2(a1.cos(), a1.sin()) * r_in,
            center + egui::vec2(a1.cos(), a1.sin()) * r_out,
            center + egui::vec2(a2.cos(), a2.sin()) * r_out,
            center + egui::vec2(a2.cos(), a2.sin()) * r_in,
        ];
        p.add(egui::Shape::convex_polygon(
            pts,
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 22),
            egui::Stroke::NONE,
        ));
    }

    let label_d = disc_r * 1.06;
    let label_rect = egui::Rect::from_center_size(center, egui::vec2(label_d, label_d));
    if !paint_cover_crossfade(
        ui,
        label_rect,
        album_art_prev,
        album_art,
        art_fade,
        label_d * 0.5,
    ) {
        p.circle_filled(center, label_d * 0.5, pal.glass_pill);
        p.text(
            center,
            egui::Align2::CENTER_CENTER,
            "RAMP",
            egui::FontId::proportional(19.0),
            accent.text_accent(pal.mode),
        );
    }

    p.circle_stroke(
        center,
        label_d * 0.5,
        egui::Stroke::new(2.0_f32, accent.fill_accent(pal.mode)),
    );
    let marker_pos = center + egui::vec2(angle.cos(), angle.sin()) * (label_d * 0.42);
    p.circle_filled(marker_pos, 3.0, pal.hires_gold);

    // Spindle tengah
    p.circle_filled(center, 11.0, egui::Color32::from_rgb(10, 13, 20));
    p.circle_stroke(
        center,
        11.0,
        egui::Stroke::new(2.0_f32, pal.glass_border_strong),
    );
    p.circle_filled(center, 4.0, pal.hires_gold);

    // Tonearm dengan sudut interpolasi smooth (92 deg rest -> 115 deg playing)
    let pivot = egui::pos2(rect.right() - size * 0.10, rect.top() + size * 0.14);
    p.circle_filled(pivot, 13.0, pal.glass_pill);
    p.circle_stroke(
        pivot,
        13.0,
        egui::Stroke::new(1.5_f32, pal.glass_border_strong),
    );
    p.circle_filled(pivot, 4.8, pal.hires_gold);

    let effective_arm = if swap_anim < 0.45 {
        arm_pos * (1.0 - swap_anim / 0.45) * 0.25
    } else if swap_anim < 1.0 {
        let drop_t = (swap_anim - 0.45) / 0.55;
        let drop_e = 1.0 - (1.0 - drop_t).powi(2);
        arm_pos * drop_e
    } else {
        arm_pos
    };
    let arm_angle: f32 = 92.0_f32 + (115.0_f32 - 92.0_f32) * effective_arm.clamp(0.0, 1.0);
    let rad = arm_angle.to_radians();
    let arm_len = size * 0.49;
    let elbow = pivot + egui::vec2(rad.cos(), rad.sin()) * (arm_len * 0.72);
    let head_rad = (arm_angle + 18.0).to_radians();
    let tip = elbow + egui::vec2(head_rad.cos(), head_rad.sin()) * (arm_len * 0.28);

    let arm_col1 = match pal.mode {
        ThemeMode::Dark => egui::Color32::from_rgb(184, 196, 220),
        ThemeMode::Light => egui::Color32::from_rgb(86, 100, 122),
    };
    let arm_col2 = match pal.mode {
        ThemeMode::Dark => egui::Color32::from_rgb(224, 232, 248),
        ThemeMode::Light => egui::Color32::from_rgb(60, 72, 92),
    };
    // Shadow tonearm
    p.line_segment(
        [pivot + egui::vec2(2.0, 3.0), elbow + egui::vec2(2.0, 3.0)],
        egui::Stroke::new(4.2_f32, egui::Color32::from_black_alpha(48)),
    );
    p.line_segment([pivot, elbow], egui::Stroke::new(4.0_f32, arm_col1));
    p.line_segment([elbow, tip], egui::Stroke::new(3.5_f32, arm_col2));
    p.circle_filled(tip, 5.2, accent.fill_accent(pal.mode));

    if swipe_dx.abs() > 24.0 {
        let icon = if swipe_dx < 0.0 { "⏭" } else { "⏮" };
        let hint_c = egui::pos2(
            if swipe_dx < 0.0 {
                rect.right() - 28.0
            } else {
                rect.left() + 28.0
            },
            rect.center().y,
        );
        p.circle_filled(hint_c, 22.0, pal.glass_modal);
        p.circle_stroke(
            hint_c,
            22.0,
            egui::Stroke::new(1.4_f32, accent.fill_accent(pal.mode)),
        );
        p.text(
            hint_c,
            egui::Align2::CENTER_CENTER,
            icon,
            egui::FontId::proportional(18.0),
            accent.text_accent(pal.mode),
        );
    }

    resp
}

/// Tombol Toggle Equalizer & DSP 10-Band RAMP
pub fn ramp_eq_button(
    ui: &mut egui::Ui,
    open: bool,
    eq_enabled: bool,
    accent: AccentTheme,
    pal: &ThemePalette,
    lang: AppLanguage,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::click());
    let c = rect.center();
    let p = ui.painter();

    if open {
        p.rect(
            rect.shrink(1.5),
            egui::Rounding::same(8.0),
            accent.soft_bg(pal.mode),
            egui::Stroke::new(1.0_f32, accent.border_tint(pal.mode)),
        );
    } else if eq_enabled {
        p.rect(
            rect.shrink(1.5),
            egui::Rounding::same(8.0),
            pal.hires_gold_bg,
            egui::Stroke::new(1.0_f32, pal.hires_gold.linear_multiply(0.55)),
        );
    } else if resp.hovered() {
        p.rect(
            rect.shrink(1.5),
            egui::Rounding::same(8.0),
            pal.glass_elevated,
            egui::Stroke::new(1.0_f32, pal.glass_border),
        );
    }

    let col = if open {
        accent.text_accent(pal.mode)
    } else if eq_enabled {
        pal.hires_gold
    } else if resp.hovered() {
        pal.text_primary
    } else {
        pal.text_secondary
    };

    // 3 garis fader vertikal + titik knob
    let st = egui::Stroke::new(1.6_f32, col);
    let cols = [(-5.0_f32, -2.5_f32), (0.0_f32, 2.5_f32), (5.0_f32, -1.0_f32)];
    for (dx, knob_y) in cols {
        p.line_segment(
            [egui::pos2(c.x + dx, c.y - 6.0), egui::pos2(c.x + dx, c.y + 6.0)],
            st,
        );
        p.circle_filled(egui::pos2(c.x + dx, c.y + knob_y), 2.1, col);
    }

    // Titik indikator aktif di kanan atas jika EQ menyala
    if eq_enabled {
        p.circle_filled(
            egui::pos2(rect.right() - 5.5, rect.top() + 5.5),
            2.4,
            pal.hires_gold,
        );
    }

    resp.on_hover_text(if eq_enabled {
        tr(
            lang,
            "RAMP DSP & Equalizer 10-Band • AKTIF (E)",
            "RAMP DSP & 10-Band Equalizer • ACTIVE (E)",
        )
    } else {
        tr(
            lang,
            "RAMP DSP & Equalizer 10-Band (E)",
            "RAMP DSP & 10-Band Equalizer (E)",
        )
    })
}

/// Tombol Toggle Mode Mini Player (Picture-in-Picture kompak)
pub fn ramp_mini_player_button(
    ui: &mut egui::Ui,
    is_mini: bool,
    accent: AccentTheme,
    pal: &ThemePalette,
    lang: AppLanguage,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::click());
    let c = rect.center();
    let p = ui.painter();

    if is_mini {
        p.rect(
            rect.shrink(1.5),
            egui::Rounding::same(8.0),
            accent.soft_bg(pal.mode),
            egui::Stroke::new(1.0_f32, accent.border_tint(pal.mode)),
        );
    } else if resp.hovered() {
        p.rect(
            rect.shrink(1.5),
            egui::Rounding::same(8.0),
            pal.glass_elevated,
            egui::Stroke::new(1.0_f32, pal.glass_border),
        );
    }

    let col = if is_mini {
        accent.text_accent(pal.mode)
    } else if resp.hovered() {
        pal.text_primary
    } else {
        pal.text_secondary
    };

    let outer = egui::Rect::from_center_size(c, egui::vec2(15.0, 12.0));
    p.rect_stroke(outer, egui::Rounding::same(2.5), egui::Stroke::new(1.5_f32, col));
    if is_mini {
        // Ikon expand ke jendela penuh (panah diagonal ke kiri-atas)
        let tip = egui::pos2(outer.left() + 3.0, outer.top() + 2.5);
        p.line_segment(
            [egui::pos2(outer.right() - 3.0, outer.bottom() - 2.5), tip],
            egui::Stroke::new(1.5_f32, col),
        );
        p.line_segment([tip, egui::pos2(tip.x + 4.0, tip.y)], egui::Stroke::new(1.5_f32, col));
        p.line_segment([tip, egui::pos2(tip.x, tip.y + 4.0)], egui::Stroke::new(1.5_f32, col));
    } else {
        // Ikon kotak mini di sudut kanan bawah (PiP)
        let pip = egui::Rect::from_min_max(
            egui::pos2(c.x + 0.5, c.y + 0.0),
            egui::pos2(outer.right() - 2.0, outer.bottom() - 2.0),
        );
        p.rect_filled(pip, egui::Rounding::same(1.2), col);
    }

    resp.on_hover_text(if is_mini {
        tr(
            lang,
            "Kembali ke Jendela Penuh (Ctrl+M)",
            "Restore Full Window (Ctrl+M)",
        )
    } else {
        tr(
            lang,
            "Mode Mini Player Kompak (Ctrl+M)",
            "Mini Player Mode (Ctrl+M)",
        )
    })
}

/// Kanvas Kurva Respons Frekuensi EQ 10-Band real-time RAMP DSP
pub fn ramp_eq_curve_display(
    ui: &mut egui::Ui,
    dsp: &DspConfig,
    width: f32,
    height: f32,
    accent: AccentTheme,
    pal: &ThemePalette,
) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let p = ui.painter();

    let bg = match pal.mode {
        ThemeMode::Dark => egui::Color32::from_rgba_unmultiplied(8, 12, 22, 210),
        ThemeMode::Light => egui::Color32::from_rgba_unmultiplied(238, 244, 252, 215),
    };
    p.rect(
        rect,
        egui::Rounding::same(12.0),
        bg,
        egui::Stroke::new(1.0_f32, pal.glass_border_strong),
    );
    paint_glass_specular_top(p, rect, 12.0, pal);

    let plot = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 34.0, rect.top() + 12.0),
        egui::pos2(rect.right() - 14.0, rect.bottom() - 12.0),
    );
    let min_f_log = 20.0_f32.ln();
    let max_f_log = 20000.0_f32.ln();
    let span_f = max_f_log - min_f_log;

    let freq_to_x = |f: f32| -> f32 {
        let t = ((f.ln() - min_f_log) / span_f).clamp(0.0, 1.0);
        plot.left() + t * plot.width()
    };
    let db_to_y = |db: f32| -> f32 {
        let clamped = db.clamp(EQ_MIN_DB - 2.0, EQ_MAX_DB + 2.0);
        let t = (clamped - (EQ_MIN_DB - 2.0)) / ((EQ_MAX_DB + 2.0) - (EQ_MIN_DB - 2.0));
        plot.bottom() - t * plot.height()
    };

    // Grid horizontal dB (+12, +6, 0, -6, -12)
    for &db in &[12.0_f32, 6.0, 0.0, -6.0, -12.0] {
        let y = db_to_y(db);
        let is_zero = db.abs() < 0.01;
        let stroke_col = if is_zero {
            pal.glass_border_strong
        } else {
            pal.glass_divider
        };
        p.line_segment(
            [egui::pos2(plot.left(), y), egui::pos2(plot.right(), y)],
            egui::Stroke::new(if is_zero { 1.1_f32 } else { 0.7_f32 }, stroke_col),
        );
        let lbl = if db > 0.0 {
            format!("+{:.0}", db)
        } else {
            format!("{:.0}", db)
        };
        p.text(
            egui::pos2(plot.left() - 6.0, y),
            egui::Align2::RIGHT_CENTER,
            lbl,
            egui::FontId::monospace(9.0),
            if is_zero {
                pal.text_secondary
            } else {
                pal.text_muted
            },
        );
    }

    // Grid vertikal di setiap band ISO
    for &f in &EQ_FREQS {
        let x = freq_to_x(f);
        p.line_segment(
            [egui::pos2(x, plot.top()), egui::pos2(x, plot.bottom())],
            egui::Stroke::new(0.6_f32, pal.glass_divider),
        );
    }

    // Evaluasi kurva respons magnitudo analitik (120 titik logaritmik)
    let samples = 120usize;
    let mut curve_pts = Vec::with_capacity(samples);
    let zero_y = db_to_y(0.0);
    for i in 0..samples {
        let t = i as f32 / (samples - 1) as f32;
        let freq = (min_f_log + t * span_f).exp();
        let db = dsp.magnitude_db_at(freq, 48000.0);
        curve_pts.push(egui::pos2(plot.left() + t * plot.width(), db_to_y(db)));
    }

    let line_col = if dsp.enabled {
        accent.fill_accent(pal.mode)
    } else {
        pal.text_muted
    };

    // Pita isi bercahaya antara kurva dan garis 0 dB
    if dsp.enabled {
        let fill_col = egui::Color32::from_rgba_unmultiplied(
            line_col.r(),
            line_col.g(),
            line_col.b(),
            match pal.mode {
                ThemeMode::Dark => 42,
                ThemeMode::Light => 32,
            },
        );
        for w in curve_pts.windows(2) {
            let a = w[0];
            let b = w[1];
            let quad = vec![
                egui::pos2(a.x, zero_y),
                a,
                b,
                egui::pos2(b.x, zero_y),
            ];
            p.add(egui::Shape::convex_polygon(quad, fill_col, egui::Stroke::NONE));
        }

        // Glow luar lembut di belakang kurva
        let glow_col = egui::Color32::from_rgba_unmultiplied(
            line_col.r(),
            line_col.g(),
            line_col.b(),
            60,
        );
        p.add(egui::Shape::line(
            curve_pts.clone(),
            egui::Stroke::new(5.5_f32, glow_col),
        ));
    }

    // Garis kurva utama
    p.add(egui::Shape::line(
        curve_pts,
        egui::Stroke::new(if dsp.enabled { 2.2_f32 } else { 1.4_f32 }, line_col),
    ));

    // Titik node di 10 frekuensi tengah
    for i in 0..EQ_BANDS {
        let x = freq_to_x(EQ_FREQS[i]);
        let db = dsp.magnitude_db_at(EQ_FREQS[i], 48000.0);
        let y = db_to_y(db);
        if dsp.enabled {
            let boosted = dsp.bands_db[i].abs() > 0.1;
            let dot_col = if boosted {
                pal.hires_gold
            } else {
                line_col
            };
            p.circle_filled(
                egui::pos2(x, y),
                5.5,
                egui::Color32::from_rgba_unmultiplied(dot_col.r(), dot_col.g(), dot_col.b(), 44),
            );
            p.circle_filled(egui::pos2(x, y), 3.0, dot_col);
        } else {
            p.circle_filled(egui::pos2(x, zero_y), 2.2, pal.text_muted);
        }
    }
}

/// Fader EQ Vertikal Presisi (tengah = 0 dB, klik ganda = reset 0 dB, scroll = ±0.5 dB)
pub fn ramp_vertical_eq_slider(
    ui: &mut egui::Ui,
    value_db: &mut f32,
    height: f32,
    enabled: bool,
    accent: AccentTheme,
    pal: &ThemePalette,
) -> egui::Response {
    let (rect, mut resp) =
        ui.allocate_exact_size(egui::vec2(28.0, height), egui::Sense::click_and_drag());

    let pad_y = 9.0_f32;
    let rail_top = rect.top() + pad_y;
    let rail_bottom = rect.bottom() - pad_y;
    let rail_h = (rail_bottom - rail_top).max(20.0);
    let center_x = rect.center().x;

    let mut changed = false;
    if resp.double_clicked() {
        *value_db = 0.0;
        changed = true;
    } else if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let frac = ((rail_bottom - pos.y) / rail_h).clamp(0.0, 1.0);
            let raw = EQ_MIN_DB + frac * (EQ_MAX_DB - EQ_MIN_DB);
            // Snap halus ke 0.5 dB (dan magnet kuat dekat 0.0 dB)
            let snapped = (raw * 2.0).round() / 2.0;
            *value_db = if snapped.abs() < 0.35 { 0.0 } else { snapped };
            changed = true;
        }
    } else if resp.hovered() {
        let scroll = ui.input(|i| i.raw_scroll_delta.y);
        if scroll.abs() > 0.5 {
            let step = if scroll > 0.0 { 0.5 } else { -0.5 };
            *value_db = (*value_db + step).clamp(EQ_MIN_DB, EQ_MAX_DB);
            changed = true;
        }
    }
    if changed {
        resp.mark_changed();
    }

    let p = ui.painter();
    let frac = ((*value_db - EQ_MIN_DB) / (EQ_MAX_DB - EQ_MIN_DB)).clamp(0.0, 1.0);
    let zero_y = rail_bottom - 0.5 * rail_h;
    let thumb_y = rail_bottom - frac * rail_h;

    // Tanda garis tengah 0 dB
    p.line_segment(
        [egui::pos2(center_x - 8.5, zero_y), egui::pos2(center_x + 8.5, zero_y)],
        egui::Stroke::new(1.0_f32, pal.glass_border_strong),
    );

    // Rel vertikal kaca
    let rail_rect = egui::Rect::from_min_max(
        egui::pos2(center_x - 2.4, rail_top),
        egui::pos2(center_x + 2.4, rail_bottom),
    );
    p.rect_filled(rail_rect, egui::Rounding::same(2.4), pal.track_rail);

    // Isi aktif dari 0 dB ke posisi fader
    let fill_col = if enabled {
        if *value_db > 0.05 {
            accent.fill_accent(pal.mode)
        } else if *value_db < -0.05 {
            pal.sq_teal
        } else {
            accent.fill_accent(pal.mode)
        }
    } else {
        pal.text_muted
    };

    let fill_top = thumb_y.min(zero_y);
    let fill_bot = thumb_y.max(zero_y);
    if (fill_bot - fill_top) > 1.0 {
        let active_rect = egui::Rect::from_min_max(
            egui::pos2(center_x - 2.4, fill_top),
            egui::pos2(center_x + 2.4, fill_bot),
        );
        p.rect_filled(active_rect, egui::Rounding::same(2.4), fill_col);
    }

    // Thumb fader kaca + glow saat hover/drag
    let active = resp.hovered() || resp.dragged();
    if active && enabled {
        p.circle_filled(
            egui::pos2(center_x, thumb_y),
            11.0,
            egui::Color32::from_rgba_unmultiplied(fill_col.r(), fill_col.g(), fill_col.b(), 44),
        );
    }
    let knob_r = if active { 7.5 } else { 6.5 };
    let knob_fill = match pal.mode {
        ThemeMode::Dark => egui::Color32::from_rgb(242, 246, 255),
        ThemeMode::Light => egui::Color32::WHITE,
    };
    p.circle_filled(egui::pos2(center_x, thumb_y), knob_r, knob_fill);
    p.circle_stroke(
        egui::pos2(center_x, thumb_y),
        knob_r,
        egui::Stroke::new(1.5_f32, fill_col),
    );
    p.circle_filled(egui::pos2(center_x, thumb_y), 2.3, fill_col);

    resp.on_hover_text("Geser / Scroll: ±0.5 dB • Klik ganda: Reset 0.0 dB")
}

/// Tombol Sleep Timer (ikon bulan sabit / jam + titik indikator saat aktif)
pub fn ramp_sleep_timer_button(
    ui: &mut egui::Ui,
    active: bool,
    remaining_label: Option<&str>,
    accent: AccentTheme,
    pal: &ThemePalette,
    lang: AppLanguage,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::click());
    let c = rect.center();
    let p = ui.painter();

    if active {
        p.rect(
            rect.shrink(1.5),
            egui::Rounding::same(8.0),
            accent.soft_bg(pal.mode),
            egui::Stroke::new(1.0_f32, accent.border_tint(pal.mode)),
        );
    } else if resp.hovered() {
        p.rect(
            rect.shrink(1.5),
            egui::Rounding::same(8.0),
            pal.glass_elevated,
            egui::Stroke::new(1.0_f32, pal.glass_border),
        );
    }

    let col = if active {
        accent.text_accent(pal.mode)
    } else if resp.hovered() {
        pal.text_primary
    } else {
        pal.text_secondary
    };

    // Ikon jam / timer minimalis presisi
    p.circle_stroke(c, 6.8, egui::Stroke::new(1.5_f32, col));
    p.line_segment(
        [c, egui::pos2(c.x, c.y - 3.6)],
        egui::Stroke::new(1.5_f32, col),
    );
    p.line_segment(
        [c, egui::pos2(c.x + 2.8, c.y + 1.4)],
        egui::Stroke::new(1.5_f32, col),
    );
    if active {
        p.circle_filled(
            egui::pos2(rect.right() - 5.5, rect.top() + 5.5),
            2.4,
            pal.hires_gold,
        );
    }

    let tip = match remaining_label {
        Some(rem) => match lang {
            AppLanguage::Indonesian => {
                format!("Sleep Timer Aktif ({}) — klik untuk atur/matikan", rem)
            }
            AppLanguage::English => {
                format!("Sleep Timer Active ({}) — click to adjust/cancel", rem)
            }
        },
        None => tr(
            lang,
            "Sleep Timer (15/30/45/60m atau Akhir Lagu)",
            "Sleep Timer (15/30/45/60m or End of Track)",
        )
        .to_string(),
    };
    resp.on_hover_text(tip)
}

/// Tombol A-B Loop Repeat (klik 1: Set A, klik 2: Set B, klik 3: Hapus)
pub fn ramp_ab_loop_button(
    ui: &mut egui::Ui,
    a: Option<f32>,
    b: Option<f32>,
    accent: AccentTheme,
    pal: &ThemePalette,
    lang: AppLanguage,
) -> egui::Response {
    let active = a.is_some();
    let looping = a.is_some() && b.is_some();
    let (bg, border, col) = if looping {
        (
            pal.hires_gold_bg,
            pal.hires_gold.linear_multiply(0.6),
            pal.hires_gold,
        )
    } else if active {
        (
            accent.soft_bg(pal.mode),
            accent.border_tint(pal.mode),
            accent.text_accent(pal.mode),
        )
    } else {
        (pal.glass_card, pal.glass_border, pal.text_secondary)
    };

    let lbl = match (a, b) {
        (Some(_), Some(_)) => "A-B",
        (Some(_), None) => "A-?",
        _ => "A-B",
    };

    ui.add(
        egui::Button::new(egui::RichText::new(lbl).strong().size(10.0).color(col))
            .fill(bg)
            .stroke(egui::Stroke::new(1.0_f32, border))
            .rounding(egui::Rounding::same(8.0))
            .min_size(egui::vec2(32.0, 26.0)),
    )
    .on_hover_text(match (a, b) {
        (None, _) => tr(
            lang,
            "A-B Loop: Klik untuk tandai titik A",
            "A-B Loop: Click to mark point A",
        ),
        (Some(_), None) => tr(
            lang,
            "A-B Loop: Klik lagi untuk tandai titik B",
            "A-B Loop: Click again to mark point B",
        ),
        (Some(_), Some(_)) => tr(
            lang,
            "A-B Loop AKTIF: Klik untuk matikan",
            "A-B Loop ACTIVE: Click to disable",
        ),
    })
}

/// Tombol Toggle Mode Layar Penuh / Fullscreen (F11)
pub fn ramp_fullscreen_button(
    ui: &mut egui::Ui,
    is_fullscreen: bool,
    accent: AccentTheme,
    pal: &ThemePalette,
    lang: AppLanguage,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::click());
    let p = ui.painter();

    let bg = if is_fullscreen {
        accent.soft_bg(pal.mode)
    } else if resp.hovered() {
        pal.glass_card_hover
    } else {
        pal.glass_card
    };
    let border = if is_fullscreen {
        accent.border_tint(pal.mode)
    } else if resp.hovered() {
        pal.glass_border_strong
    } else {
        pal.glass_border
    };
    let col = if is_fullscreen {
        accent.text_accent(pal.mode)
    } else if resp.hovered() {
        pal.text_primary
    } else {
        pal.text_secondary
    };

    p.rect(
        rect,
        egui::Rounding::same(9.0),
        bg,
        egui::Stroke::new(1.0_f32, border),
    );

    let c = rect.center();
    let d = 6.2_f32;
    let arm = 3.8_f32;
    let st = egui::Stroke::new(1.6_f32, col);
    for (sx, sy) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        if !is_fullscreen {
            // 4 sudut mengarah keluar (Enter Fullscreen)
            let corner = egui::pos2(c.x + sx * d, c.y + sy * d);
            p.line_segment([corner, egui::pos2(corner.x - sx * arm, corner.y)], st);
            p.line_segment([corner, egui::pos2(corner.x, corner.y - sy * arm)], st);
        } else {
            // 4 sudut mengarah masuk (Exit Fullscreen)
            let corner = egui::pos2(c.x + sx * (d - 3.0), c.y + sy * (d - 3.0));
            p.line_segment([corner, egui::pos2(corner.x + sx * arm, corner.y)], st);
            p.line_segment([corner, egui::pos2(corner.x, corner.y + sy * arm)], st);
        }
    }

    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(if is_fullscreen {
        tr(lang, "Keluar Layar Penuh (F11)", "Exit Fullscreen (F11)")
    } else {
        tr(lang, "Layar Penuh (F11)", "Fullscreen (F11)")
    })
}
