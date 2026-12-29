use crate::i18n::{AppLanguage, tr};
use crate::library::ThumbCache;
use crate::models::{GroupCard, ListViewMode, QualityTier, Track};
use crate::theme::*;
use crate::widgets::*;
use eframe::egui;
use std::collections::HashSet;
use std::path::PathBuf;

pub struct TrackViewAction {
    pub play_track: Option<usize>,
    pub play_next: Option<usize>,
    pub add_to_queue: Option<usize>,
    pub toggle_fav: Option<PathBuf>,
    pub add_to_playlist: Option<usize>,
    pub open_in_explorer: Option<PathBuf>,
    pub edit_tags: Option<usize>,
}

/// Menu klik kanan standar desktop untuk baris/kartu lagu (Putar, Play Next, Antrean, Playlist, Favorit, Explorer)
pub fn attach_track_context_menu(
    resp: &egui::Response,
    track_idx: usize,
    track_path: &std::path::Path,
    is_fav: bool,
    lang: AppLanguage,
    action: &mut TrackViewAction,
) {
    resp.context_menu(|ui| {
        ui.set_min_width(196.0);
        if ui
            .button(tr(lang, "▶  Putar Sekarang", "▶  Play Now"))
            .clicked()
        {
            action.play_track = Some(track_idx);
            ui.close_menu();
        }
        if ui
            .button(tr(lang, "⏭  Putar Berikutnya", "⏭  Play Next"))
            .clicked()
        {
            action.play_next = Some(track_idx);
            ui.close_menu();
        }
        if ui
            .button(tr(lang, "+  Tambah ke Antrean", "+  Add to Queue"))
            .clicked()
        {
            action.add_to_queue = Some(track_idx);
            ui.close_menu();
        }
        ui.separator();
        if ui
            .button(tr(
                lang,
                "+  Tambahkan ke Playlist...",
                "+  Add to Playlist...",
            ))
            .clicked()
        {
            action.add_to_playlist = Some(track_idx);
            ui.close_menu();
        }
        let fav_lbl = if is_fav {
            tr(lang, "♥  Hapus dari Favorit", "♥  Remove from Favorites")
        } else {
            tr(lang, "♡  Tambah ke Favorit", "♡  Add to Favorites")
        };
        if ui.button(fav_lbl).clicked() {
            action.toggle_fav = Some(track_path.to_path_buf());
            ui.close_menu();
        }
        ui.separator();
        if ui
            .button(tr(lang, "🏷  Edit Tag & Cover...", "🏷  Edit Tags & Cover..."))
            .clicked()
        {
            action.edit_tags = Some(track_idx);
            ui.close_menu();
        }
        if ui
            .button(tr(
                lang,
                "📂  Buka Lokasi File di Explorer",
                "📂  Open in File Explorer",
            ))
            .clicked()
        {
            action.open_in_explorer = Some(track_path.to_path_buf());
            ui.close_menu();
        }
    });
}

/// Render tampilan daftar lagu untuk mode:
/// CompactColumns, CompactList, CoverList, SmallGrid, LargeGrid
/// (DetailList tetap ditangani oleh daftar bergrup + rel A-Z di app.rs)
#[allow(clippy::too_many_arguments)]
pub fn render_library_tracks(
    ui: &mut egui::Ui,
    mode: ListViewMode,
    zoom_visual: f32,
    visible_indices: &[usize],
    playlist: &[Track],
    active_index: Option<usize>,
    is_playing: bool,
    favorites: &HashSet<PathBuf>,
    thumb_cache: &mut ThumbCache,
    accent: AccentTheme,
    pal: &ThemePalette,
    time_now: f64,
    lang: AppLanguage,
) -> TrackViewAction {
    let mut action = TrackViewAction {
        play_track: None,
        play_next: None,
        add_to_queue: None,
        toggle_fav: None,
        add_to_playlist: None,
        open_in_explorer: None,
        edit_tags: None,
    };
    let acc_fill = accent.fill_accent(pal.mode);
    let acc_txt = accent.text_accent(pal.mode);

    match mode {
        // === LEVEL 1: MULTI-KOLOM PADAT (2-3 KOLOM) ===
        ListViewMode::CompactColumns => {
            let gap_x = 10.0;
            let gap_y = 4.0;
            let row_h = 34.0;
            let avail_w = (ui.available_width() - 12.0).max(240.0);
            let cols = if avail_w >= 1060.0 {
                3usize
            } else if avail_w >= 540.0 {
                2usize
            } else {
                1usize
            };
            let cell_w = ((avail_w - gap_x * (cols as f32 - 1.0)) / cols as f32)
                .floor()
                .max(160.0);
            let total_rows = visible_indices.len().div_ceil(cols);

            ui.spacing_mut().item_spacing.y = gap_y;
            egui::ScrollArea::vertical()
                .id_salt("ramp_compact_cols_scroll")
                .auto_shrink([false, false])
                .show_rows(ui, row_h, total_rows, |ui, row_range| {
                    ui.spacing_mut().item_spacing.y = gap_y;
                    for r_i in row_range {
                        let start = r_i * cols;
                        let end = (start + cols).min(visible_indices.len());
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = gap_x;
                            for &track_idx in &visible_indices[start..end] {
                                let Some(track) = playlist.get(track_idx) else {
                                    continue;
                                };
                                let active = active_index == Some(track_idx);
                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(cell_w, row_h),
                                    egui::Sense::click(),
                                );

                                if active {
                                    ui.painter().rect(
                                        rect,
                                        egui::Rounding::same(8.0),
                                        accent.soft_bg(pal.mode),
                                        egui::Stroke::new(1.0_f32, accent.border_tint(pal.mode)),
                                    );
                                } else if resp.hovered() {
                                    ui.painter().rect(
                                        rect,
                                        egui::Rounding::same(8.0),
                                        pal.glass_card_hover,
                                        egui::Stroke::new(1.0_f32, pal.glass_border),
                                    );
                                } else {
                                    // Garis pembatas tipis di bawah baris
                                    ui.painter().line_segment(
                                        [
                                            egui::pos2(rect.left() + 8.0, rect.bottom()),
                                            egui::pos2(rect.right() - 8.0, rect.bottom()),
                                        ],
                                        egui::Stroke::new(1.0_f32, pal.glass_divider),
                                    );
                                }

                                let inner = rect.shrink2(egui::vec2(10.0, 4.0));
                                let mut child = ui.new_child(
                                    egui::UiBuilder::new()
                                        .max_rect(inner)
                                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                                );
                                child.set_clip_rect(inner.intersect(ui.clip_rect()));
                                child.spacing_mut().item_spacing.x = 6.0;

                                if active {
                                    ramp_animated_eq(&mut child, is_playing, time_now, accent, pal);
                                }

                                let meta_w = 78.0;
                                let title_w = (child.available_width() - meta_w - 6.0).max(60.0);
                                child.allocate_ui(egui::vec2(title_w, 20.0), |ui| {
                                    ui.set_min_width(title_w);
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&track.judul)
                                                .strong()
                                                .size(12.5)
                                                .color(if active { acc_txt } else { pal.text_primary }),
                                        )
                                        .truncate(),
                                    );
                                });

                                child.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{} | {}",
                                                track.durasi_str,
                                                track.format_audio.to_lowercase()
                                            ))
                                            .monospace()
                                            .size(10.0)
                                            .color(pal.text_muted),
                                        );
                                    },
                                );

                                attach_track_context_menu(
                                    &resp,
                                    track_idx,
                                    &track.path,
                                    favorites.contains(&track.path),
                                    lang,
                                    &mut action,
                                );
                                if resp.clicked() {
                                    action.play_track = Some(track_idx);
                                }
                            }
                        });
                    }
                });
        }

        // === LEVEL 2: DAFTAR 1 BARIS RINGKAS ===
        ListViewMode::CompactList => {
            let row_h = 34.0;
            let gap_y = 4.0;
            let total = visible_indices.len();

            ui.spacing_mut().item_spacing.y = gap_y;
            egui::ScrollArea::vertical()
                .id_salt("ramp_compact_list_scroll")
                .auto_shrink([false, false])
                .show_rows(ui, row_h, total, |ui, range| {
                    ui.spacing_mut().item_spacing.y = gap_y;
                    let full_w = (ui.available_width() - 10.0).max(200.0);

                    for pos in range {
                        let track_idx = visible_indices[pos];
                        let Some(track) = playlist.get(track_idx) else {
                            continue;
                        };
                        let active = active_index == Some(track_idx);
                        let is_fav = favorites.contains(&track.path);

                        let (rect, resp) = ui
                            .allocate_exact_size(egui::vec2(full_w, row_h), egui::Sense::click());
                        if active {
                            ui.painter().rect(
                                rect,
                                egui::Rounding::same(8.0),
                                accent.soft_bg(pal.mode),
                                egui::Stroke::new(1.0_f32, accent.border_tint(pal.mode)),
                            );
                        } else if resp.hovered() {
                            ui.painter().rect(
                                rect,
                                egui::Rounding::same(8.0),
                                pal.glass_card_hover,
                                egui::Stroke::new(1.0_f32, pal.glass_border),
                            );
                        }

                        let mut heart_clicked = false;
                        let mut add_pl_clicked = false;
                        let inner = rect.shrink2(egui::vec2(12.0, 2.0));
                        let mut child = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(inner)
                                .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        );
                        child.set_clip_rect(inner.intersect(ui.clip_rect()));
                        child.spacing_mut().item_spacing.x = SPACE_SM;

                        child.allocate_ui(egui::vec2(26.0, 20.0), |ui| {
                            ui.centered_and_justified(|ui| {
                                if active {
                                    ramp_animated_eq(ui, is_playing, time_now, accent, pal);
                                } else {
                                    ui.label(
                                        egui::RichText::new(format!("{:02}", pos + 1))
                                            .monospace()
                                            .size(10.5)
                                            .color(pal.text_muted),
                                    );
                                }
                            });
                        });

                        let right_w = 158.0;
                        let title_w = (child.available_width() - right_w).max(80.0);
                        child.allocate_ui(egui::vec2(title_w, 20.0), |ui| {
                            ui.set_min_width(title_w);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&track.judul)
                                        .size(13.0)
                                        .color(if active { acc_txt } else { pal.text_primary }),
                                )
                                .truncate(),
                            );
                        });

                        child.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} | {}",
                                        track.durasi_str,
                                        track.format_audio.to_lowercase()
                                    ))
                                    .monospace()
                                    .size(10.5)
                                    .color(pal.text_secondary),
                                );
                                ui.add_space(4.0);
                                if ramp_heart_button(ui, is_fav, 20.0, pal, lang).clicked() {
                                    heart_clicked = true;
                                }
                                if ramp_add_playlist_button(ui, 20.0, accent, pal, lang).clicked() {
                                    add_pl_clicked = true;
                                }
                            },
                        );

                        attach_track_context_menu(
                            &resp,
                            track_idx,
                            &track.path,
                            is_fav,
                            lang,
                            &mut action,
                        );
                        if heart_clicked {
                            action.toggle_fav = Some(track.path.clone());
                        } else if add_pl_clicked {
                            action.add_to_playlist = Some(track_idx);
                        } else if resp.clicked() {
                            action.play_track = Some(track_idx);
                        }
                    }
                });
        }

        // === LEVEL 4: DAFTAR + THUMBNAIL COVER 56x56 ===
        ListViewMode::CoverList => {
            let z_offset = (zoom_visual - 3.0).clamp(-0.6, 0.6);
            let row_h = (68.0 + z_offset * 12.0).round();
            let gap_y = 6.0;
            let art_d = (52.0 + z_offset * 8.0).round().clamp(44.0, 60.0);
            let total = visible_indices.len();

            ui.spacing_mut().item_spacing.y = gap_y;
            egui::ScrollArea::vertical()
                .id_salt("ramp_cover_list_scroll")
                .auto_shrink([false, false])
                .show_rows(ui, row_h, total, |ui, range| {
                    ui.spacing_mut().item_spacing.y = gap_y;
                    let full_w = (ui.available_width() - 10.0).max(240.0);

                    for pos in range {
                        let track_idx = visible_indices[pos];
                        let Some(track) = playlist.get(track_idx) else {
                            continue;
                        };
                        let active = active_index == Some(track_idx);
                        let is_fav = favorites.contains(&track.path);

                        let (rect, resp) = ui
                            .allocate_exact_size(egui::vec2(full_w, row_h), egui::Sense::click());
                        let fill = if active {
                            accent.soft_bg(pal.mode)
                        } else if resp.hovered() {
                            pal.glass_card_hover
                        } else {
                            pal.glass_card
                        };
                        let border = if active {
                            accent.border_tint(pal.mode)
                        } else {
                            pal.glass_border
                        };
                        ui.painter().rect(
                            rect,
                            egui::Rounding::same(11.0),
                            fill,
                            egui::Stroke::new(1.0_f32, border),
                        );
                        paint_glass_specular_top(ui.painter(), rect, 11.0, pal);

                        // Cover persegi dinamis di kiri
                        let art_rect = egui::Rect::from_min_size(
                            egui::pos2(rect.left() + 8.0, rect.center().y - art_d * 0.5),
                            egui::vec2(art_d, art_d),
                        );
                        if let Some(tex) = thumb_cache.get_or_request(&track.path) {
                            paint_cover_in_rect(ui, art_rect, tex, 8.0);
                            ui.painter().rect_stroke(
                                art_rect,
                                egui::Rounding::same(8.0),
                                egui::Stroke::new(
                                    1.0_f32,
                                    if active { acc_fill } else { pal.glass_divider },
                                ),
                            );
                        } else {
                            paint_empty_cover_placeholder(
                                ui.painter(),
                                art_rect,
                                false,
                                accent,
                                pal,
                                8.0,
                            );
                        }

                        // Teks 3 baris (Judul, Artis - Album, Durasi | Format | Badge)
                        let mut heart_clicked = false;
                        let mut add_pl_clicked = false;
                        let content_rect = egui::Rect::from_min_max(
                            egui::pos2(art_rect.right() + 12.0, rect.top() + 7.0),
                            egui::pos2(rect.right() - 12.0, rect.bottom() - 7.0),
                        );
                        let mut child = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(content_rect)
                                .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        );
                        child.set_clip_rect(content_rect.intersect(ui.clip_rect()));

                        let text_w = (content_rect.width() - 68.0).max(90.0);
                        child.allocate_ui_with_layout(
                            egui::vec2(text_w, content_rect.height()),
                            egui::Layout::top_down(egui::Align::LEFT),
                            |ui| {
                                ui.set_min_width(text_w);
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.horizontal(|ui| {
                                    if active {
                                        ramp_animated_eq(ui, is_playing, time_now, accent, pal);
                                        ui.add_space(4.0);
                                    }
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&track.judul)
                                                .strong()
                                                .size(14.0)
                                                .color(if active {
                                                    acc_txt
                                                } else {
                                                    pal.text_primary
                                                }),
                                        )
                                        .truncate(),
                                    );
                                });
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(format!(
                                            "{} — {}",
                                            track.artis, track.album
                                        ))
                                        .size(11.5)
                                        .color(pal.text_secondary),
                                    )
                                    .truncate(),
                                );
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ramp_quality_badge(ui, track.quality, pal, true);
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{}  |  {}",
                                            track.durasi_str, track.tech_spec_short
                                        ))
                                        .monospace()
                                        .size(10.0)
                                        .color(pal.text_muted),
                                    );
                                });
                            },
                        );

                        child.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ramp_heart_button(ui, is_fav, 24.0, pal, lang).clicked() {
                                    heart_clicked = true;
                                }
                                if ramp_add_playlist_button(ui, 24.0, accent, pal, lang).clicked() {
                                    add_pl_clicked = true;
                                }
                            },
                        );

                        attach_track_context_menu(
                            &resp,
                            track_idx,
                            &track.path,
                            is_fav,
                            lang,
                            &mut action,
                        );
                        if heart_clicked {
                            action.toggle_fav = Some(track.path.clone());
                        } else if add_pl_clicked {
                            action.add_to_playlist = Some(track_idx);
                        } else if resp.clicked() {
                            action.play_track = Some(track_idx);
                        }
                    }
                });
        }

        // === LEVEL 5 & 6: GRID COVER KECIL (00:05) & GRID COVER BESAR (00:06-00:08) ===
        ListViewMode::SmallGrid | ListViewMode::LargeGrid => {
            let is_large = mode == ListViewMode::LargeGrid;
            let gap = SPACE_MD;
            let avail_w = (ui.available_width() - 14.0).max(200.0);
            // Ukuran kartu berinterpolasi mulus mengikuti zoom_visual (4.0 .. 5.0)!
            let grid_t = (zoom_visual - 4.0).clamp(0.0, 1.0);
            let min_card_w = 138.0 + (214.0 - 138.0) * grid_t;
            let cols = ((avail_w + gap) / (min_card_w + gap)).floor().max(1.0) as usize;
            let card_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32)
                .floor()
                .max(120.0);
            let extra_h = 52.0 + 12.0 * grid_t;
            let card_h = card_w + extra_h;
            let total_rows = visible_indices.len().div_ceil(cols);

            ui.spacing_mut().item_spacing.y = gap;
            egui::ScrollArea::vertical()
                .id_salt("ramp_track_grid_scroll")
                .auto_shrink([false, false])
                .show_rows(ui, card_h, total_rows, |ui, row_range| {
                    ui.spacing_mut().item_spacing.y = gap;
                    for r_i in row_range {
                        let start = r_i * cols;
                        let end = (start + cols).min(visible_indices.len());
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for &track_idx in &visible_indices[start..end] {
                                let Some(track) = playlist.get(track_idx) else {
                                    continue;
                                };
                                let active = active_index == Some(track_idx);
                                let is_fav = favorites.contains(&track.path);

                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(card_w, card_h),
                                    egui::Sense::click(),
                                );
                                let hovered = resp.hovered();
                                let fill = if active {
                                    accent.soft_bg(pal.mode)
                                } else if hovered {
                                    pal.glass_card_hover
                                } else {
                                    pal.glass_card
                                };
                                let border = if active || hovered {
                                    accent.border_tint(pal.mode)
                                } else {
                                    pal.glass_border
                                };
                                ui.painter().rect(
                                    rect,
                                    egui::Rounding::same(12.0),
                                    fill,
                                    egui::Stroke::new(1.0_f32, border),
                                );
                                paint_glass_specular_top(ui.painter(), rect, 12.0, pal);

                                let pad = if is_large { 10.0 } else { 8.0 };
                                let art_size = card_w - pad * 2.0;
                                let art_rect = egui::Rect::from_min_size(
                                    rect.min + egui::vec2(pad, pad),
                                    egui::vec2(art_size, art_size),
                                );

                                if let Some(tex) = thumb_cache.get_or_request(&track.path) {
                                    paint_cover_in_rect(ui, art_rect, tex, 9.0);
                                    ui.painter().rect_stroke(
                                        art_rect,
                                        egui::Rounding::same(9.0),
                                        egui::Stroke::new(
                                            if active { 1.8_f32 } else { 1.0_f32 },
                                            if active { acc_fill } else { pal.glass_divider },
                                        ),
                                    );
                                } else {
                                    paint_empty_cover_placeholder(
                                        ui.painter(),
                                        art_rect,
                                        false,
                                        accent,
                                        pal,
                                        9.0,
                                    );
                                }

                                // Overlay badge HI-RES di pojok kanan atas cover
                                if track.quality == QualityTier::HiRes {
                                    let b_rect = egui::Rect::from_min_size(
                                        egui::pos2(art_rect.right() - 42.0, art_rect.top() + 6.0),
                                        egui::vec2(36.0, 15.0),
                                    );
                                    let gold = egui::Color32::from_rgb(240, 194, 88);
                                    ui.painter().rect(
                                        b_rect,
                                        egui::Rounding::same(4.0),
                                        egui::Color32::from_rgba_unmultiplied(16, 13, 6, 218),
                                        egui::Stroke::new(1.0_f32, gold),
                                    );
                                    ui.painter().text(
                                        b_rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "HI-RES",
                                        egui::FontId::proportional(8.0),
                                        gold,
                                    );
                                }

                                // Di Grid Besar, tampilkan pill durasi & format kaca di pojok kanan bawah cover
                                if is_large {
                                    let pill_txt = format!(
                                        "{} • {}",
                                        track.durasi_str, track.format_audio
                                    );
                                    let pill_w = 78.0;
                                    let pill_r = egui::Rect::from_min_size(
                                        egui::pos2(
                                            art_rect.right() - pill_w - 6.0,
                                            art_rect.bottom() - 22.0,
                                        ),
                                        egui::vec2(pill_w, 16.0),
                                    );
                                    ui.painter().rect(
                                        pill_r,
                                        egui::Rounding::same(6.0),
                                        egui::Color32::from_rgba_unmultiplied(10, 14, 22, 200),
                                        egui::Stroke::new(
                                            1.0_f32,
                                            egui::Color32::from_rgba_unmultiplied(
                                                255, 255, 255, 40,
                                            ),
                                        ),
                                    );
                                    ui.painter().text(
                                        pill_r.center(),
                                        egui::Align2::CENTER_CENTER,
                                        pill_txt,
                                        egui::FontId::monospace(8.5),
                                        egui::Color32::from_rgb(242, 246, 255),
                                    );
                                }

                                let mut heart_clicked = false;
                                let text_area = egui::Rect::from_min_max(
                                    egui::pos2(rect.left() + pad, art_rect.bottom() + 7.0),
                                    rect.max - egui::vec2(pad, 6.0),
                                );
                                let mut child = ui.new_child(
                                    egui::UiBuilder::new()
                                        .max_rect(text_area)
                                        .layout(egui::Layout::top_down(egui::Align::LEFT)),
                                );
                                child.set_clip_rect(text_area.intersect(ui.clip_rect()));
                                child.spacing_mut().item_spacing.y = 2.0;

                                child.horizontal(|ui| {
                                    if active {
                                        ramp_animated_eq(ui, is_playing, time_now, accent, pal);
                                        ui.add_space(4.0);
                                    }
                                    let title_w = if is_large {
                                        (ui.available_width() - 24.0).max(40.0)
                                    } else {
                                        ui.available_width()
                                    };
                                    ui.allocate_ui(egui::vec2(title_w, 18.0), |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&track.judul)
                                                    .strong()
                                                    .size(if is_large { 13.5 } else { 12.0 })
                                                    .color(if active {
                                                        acc_txt
                                                    } else {
                                                        pal.text_primary
                                                    }),
                                            )
                                            .truncate(),
                                        );
                                    });
                                    if is_large && ramp_heart_button(ui, is_fav, 20.0, pal, lang).clicked()
                                    {
                                        heart_clicked = true;
                                    }
                                });

                                child.add(
                                    egui::Label::new(
                                        egui::RichText::new(if is_large {
                                            format!("{} — {}", track.artis, track.album)
                                        } else {
                                            track.artis.clone()
                                        })
                                        .size(if is_large { 11.0 } else { 10.5 })
                                        .color(if hovered { acc_txt } else { pal.text_secondary }),
                                    )
                                    .truncate(),
                                );

                                attach_track_context_menu(
                                    &resp,
                                    track_idx,
                                    &track.path,
                                    is_fav,
                                    lang,
                                    &mut action,
                                );
                                if heart_clicked {
                                    action.toggle_fav = Some(track.path.clone());
                                } else if resp.clicked() {
                                    action.play_track = Some(track_idx);
                                }
                            }
                        });
                    }
                });
        }

        ListViewMode::DetailList => {}
    }

    action
}

/// Render tampilan kategori (Folder / Artis / Album / Genre) yang ikut zoom
#[allow(clippy::too_many_arguments)]
pub fn render_library_categories(
    ui: &mut egui::Ui,
    mode: ListViewMode,
    zoom_visual: f32,
    groups: &[GroupCard],
    show_cover_cards: bool,
    is_artist_tab: bool,
    thumb_cache: &mut ThumbCache,
    accent: AccentTheme,
    pal: &ThemePalette,
    lang: AppLanguage,
) -> Option<String> {
    if groups.is_empty() {
        ui.label(
            egui::RichText::new(tr(
                lang,
                "Tidak ada kategori yang cocok.",
                "No matching categories.",
            ))
            .color(pal.text_secondary),
        );
        return None;
    }

    let mut selected: Option<String> = None;
    let acc_txt = accent.text_accent(pal.mode);

    match mode {
        // Daftar ringkas 2 kolom atau 1 kolom
        ListViewMode::CompactColumns | ListViewMode::CompactList => {
            let cols = if mode == ListViewMode::CompactColumns && ui.available_width() >= 600.0 {
                2usize
            } else {
                1usize
            };
            let gap = 10.0;
            let gap_y = 4.0;
            let row_h = 36.0;
            let avail_w = (ui.available_width() - 12.0).max(220.0);
            let cell_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).floor();
            let total_rows = groups.len().div_ceil(cols);

            ui.spacing_mut().item_spacing.y = gap_y;
            egui::ScrollArea::vertical()
                .id_salt("ramp_cat_compact_scroll")
                .auto_shrink([false, false])
                .show_rows(ui, row_h, total_rows, |ui, row_range| {
                    ui.spacing_mut().item_spacing.y = gap_y;
                    for r_i in row_range {
                        let start = r_i * cols;
                        let end = (start + cols).min(groups.len());
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for card in &groups[start..end] {
                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(cell_w, row_h),
                                    egui::Sense::click(),
                                );
                                let hovered = resp.hovered();
                                ui.painter().rect(
                                    rect,
                                    egui::Rounding::same(8.0),
                                    if hovered { pal.glass_card_hover } else { pal.glass_card },
                                    egui::Stroke::new(
                                        1.0_f32,
                                        if hovered {
                                            accent.border_tint(pal.mode)
                                        } else {
                                            pal.glass_border
                                        },
                                    ),
                                );

                                let inner = rect.shrink2(egui::vec2(12.0, 4.0));
                                let mut child = ui.new_child(
                                    egui::UiBuilder::new()
                                        .max_rect(inner)
                                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                                );
                                child.set_clip_rect(inner.intersect(ui.clip_rect()));

                                let sub_w = 136.0;
                                let name_w = (inner.width() - sub_w).max(80.0);
                                child.allocate_ui(egui::vec2(name_w, 20.0), |ui| {
                                    ui.set_min_width(name_w);
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&card.name)
                                                .strong()
                                                .size(13.0)
                                                .color(pal.text_primary),
                                        )
                                        .truncate(),
                                    );
                                });
                                child.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if card.hi_res_count > 0 {
                                            ramp_quality_badge(ui, QualityTier::HiRes, pal, true);
                                            ui.add_space(6.0);
                                        }
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&card.subtitle)
                                                    .size(11.0)
                                                    .color(if hovered {
                                                        acc_txt
                                                    } else {
                                                        pal.text_secondary
                                                    }),
                                            )
                                            .truncate(),
                                        );
                                    },
                                );

                                if resp.clicked() {
                                    selected = Some(card.name.clone());
                                }
                            }
                        });
                    }
                });
        }

        // Daftar Kategori + Thumbnail Cover 52x52
        ListViewMode::CoverList => {
            let row_h = 64.0;
            let gap_y = 6.0;
            let total = groups.len();
            ui.spacing_mut().item_spacing.y = gap_y;
            egui::ScrollArea::vertical()
                .id_salt("ramp_cat_cover_list_scroll")
                .auto_shrink([false, false])
                .show_rows(ui, row_h, total, |ui, range| {
                    ui.spacing_mut().item_spacing.y = gap_y;
                    let full_w = (ui.available_width() - 10.0).max(220.0);
                    for i in range {
                        let card = &groups[i];
                        let (rect, resp) = ui
                            .allocate_exact_size(egui::vec2(full_w, row_h), egui::Sense::click());
                        let hovered = resp.hovered();
                        ui.painter().rect(
                            rect,
                            egui::Rounding::same(11.0),
                            if hovered { pal.glass_card_hover } else { pal.glass_card },
                            egui::Stroke::new(
                                1.0_f32,
                                if hovered {
                                    accent.border_tint(pal.mode)
                                } else {
                                    pal.glass_border
                                },
                            ),
                        );
                        paint_glass_specular_top(ui.painter(), rect, 11.0, pal);

                        let text_left = if show_cover_cards {
                            let art_rect = egui::Rect::from_min_size(
                                egui::pos2(rect.left() + 8.0, rect.center().y - 24.0),
                                egui::vec2(48.0, 48.0),
                            );
                            if let Some(tex) = thumb_cache.get_or_request(&card.sample_track_path) {
                                paint_cover_in_rect(ui, art_rect, tex, 7.0);
                            } else {
                                paint_empty_cover_placeholder(
                                    ui.painter(),
                                    art_rect,
                                    is_artist_tab,
                                    accent,
                                    pal,
                                    7.0,
                                );
                            }
                            art_rect.right() + 12.0
                        } else {
                            rect.left() + 14.0
                        };

                        let inner = egui::Rect::from_min_max(
                            egui::pos2(text_left, rect.top() + 10.0),
                            egui::pos2(rect.right() - 14.0, rect.bottom() - 10.0),
                        );
                        let mut child = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(inner)
                                .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        );
                        child.set_clip_rect(inner.intersect(ui.clip_rect()));

                        let title_w = (inner.width() - 64.0).max(80.0);
                        child.allocate_ui_with_layout(
                            egui::vec2(title_w, inner.height()),
                            egui::Layout::top_down(egui::Align::LEFT),
                            |ui| {
                                ui.set_min_width(title_w);
                                ui.spacing_mut().item_spacing.y = 3.0;
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&card.name)
                                            .strong()
                                            .size(14.0)
                                            .color(pal.text_primary),
                                    )
                                    .truncate(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&card.subtitle)
                                            .size(11.5)
                                            .color(if hovered { acc_txt } else { pal.text_secondary }),
                                    )
                                    .truncate(),
                                );
                            },
                        );

                        if card.hi_res_count > 0 {
                            child.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ramp_quality_badge(ui, QualityTier::HiRes, pal, true);
                                },
                            );
                        }

                        if resp.clicked() {
                            selected = Some(card.name.clone());
                        }
                    }
                });
        }

        // Grid Kartu (DetailList = standar, SmallGrid = padat, LargeGrid = besar — ukuran smooth!)
        ListViewMode::DetailList | ListViewMode::SmallGrid | ListViewMode::LargeGrid => {
            let gap = SPACE_MD;
            let avail_w = (ui.available_width() - 14.0).max(200.0);
            let grid_t = (zoom_visual - 4.0).clamp(0.0, 1.0);
            let min_card_w = match (show_cover_cards, mode) {
                (true, ListViewMode::DetailList) => 164.0,
                (true, _) => 136.0 + (216.0 - 136.0) * grid_t,
                (false, ListViewMode::DetailList) => 212.0,
                (false, _) => 180.0 + (260.0 - 180.0) * grid_t,
            };
            let cols = ((avail_w + gap) / (min_card_w + gap)).floor().max(1.0) as usize;
            let card_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32)
                .floor()
                .max(120.0);
            let card_h = if show_cover_cards {
                card_w + 54.0 + 6.0 * grid_t
            } else {
                78.0 + 14.0 * grid_t
            };

            let total_grid_rows = groups.len().div_ceil(cols);

            egui::ScrollArea::vertical()
                .id_salt("ramp_grid_scroll")
                .auto_shrink([false, false])
                .show_rows(ui, card_h, total_grid_rows, |ui, row_range| {
                    ui.spacing_mut().item_spacing.y = gap;
                    for row_i in row_range {
                        let start = row_i * cols;
                        let end = (start + cols).min(groups.len());
                        let chunk = &groups[start..end];

                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for card in chunk {
                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(card_w, card_h),
                                    egui::Sense::click(),
                                );
                                let hovered = resp.hovered();
                                ui.painter().rect(
                                    rect,
                                    egui::Rounding::same(12.0),
                                    if hovered { pal.glass_card_hover } else { pal.glass_card },
                                    egui::Stroke::new(
                                        1.0_f32,
                                        if hovered {
                                            accent.border_tint(pal.mode)
                                        } else {
                                            pal.glass_border
                                        },
                                    ),
                                );
                                paint_glass_specular_top(ui.painter(), rect, 12.0, pal);

                                if show_cover_cards {
                                    let pad = if mode == ListViewMode::SmallGrid { 8.0 } else { 10.0 };
                                    let art_size = card_w - pad * 2.0;
                                    let art_rect = egui::Rect::from_min_size(
                                        rect.min + egui::vec2(pad, pad),
                                        egui::vec2(art_size, art_size),
                                    );
                                    if let Some(tex) =
                                        thumb_cache.get_or_request(&card.sample_track_path)
                                    {
                                        paint_cover_in_rect(ui, art_rect, tex, 8.0);
                                        ui.painter().rect_stroke(
                                            art_rect,
                                            egui::Rounding::same(8.0),
                                            egui::Stroke::new(1.0_f32, pal.glass_divider),
                                        );
                                    } else {
                                        paint_empty_cover_placeholder(
                                            ui.painter(),
                                            art_rect,
                                            is_artist_tab,
                                            accent,
                                            pal,
                                            8.0,
                                        );
                                    }

                                    if card.hi_res_count > 0 {
                                        let b_rect = egui::Rect::from_min_size(
                                            egui::pos2(art_rect.right() - 44.0, art_rect.top() + 6.0),
                                            egui::vec2(38.0, 16.0),
                                        );
                                        let badge_gold = egui::Color32::from_rgb(240, 194, 88);
                                        ui.painter().rect(
                                            b_rect,
                                            egui::Rounding::same(4.0),
                                            egui::Color32::from_rgba_unmultiplied(16, 13, 6, 218),
                                            egui::Stroke::new(1.0_f32, badge_gold),
                                        );
                                        ui.painter().text(
                                            b_rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            "HI-RES",
                                            egui::FontId::proportional(8.5),
                                            badge_gold,
                                        );
                                    }

                                    let text_area = egui::Rect::from_min_max(
                                        egui::pos2(rect.left() + pad, art_rect.bottom() + 8.0),
                                        rect.max - egui::vec2(pad, 8.0),
                                    );
                                    let mut child = ui.new_child(
                                        egui::UiBuilder::new()
                                            .max_rect(text_area)
                                            .layout(egui::Layout::top_down(egui::Align::LEFT)),
                                    );
                                    child.set_clip_rect(text_area.intersect(ui.clip_rect()));
                                    child.spacing_mut().item_spacing.y = 2.0;

                                    child.add(
                                        egui::Label::new(
                                            egui::RichText::new(&card.name)
                                                .strong()
                                                .size(if mode == ListViewMode::SmallGrid {
                                                    12.0
                                                } else {
                                                    13.0
                                                })
                                                .color(pal.text_primary),
                                        )
                                        .truncate(),
                                    );
                                    child.add(
                                        egui::Label::new(
                                            egui::RichText::new(&card.subtitle)
                                                .size(11.0)
                                                .color(if hovered {
                                                    acc_txt
                                                } else {
                                                    pal.text_secondary
                                                }),
                                        )
                                        .truncate(),
                                    );
                                } else {
                                    let text_area = rect.shrink2(egui::vec2(14.0, 12.0));
                                    let mut child = ui.new_child(
                                        egui::UiBuilder::new()
                                            .max_rect(text_area)
                                            .layout(egui::Layout::top_down(egui::Align::LEFT)),
                                    );
                                    child.set_clip_rect(text_area.intersect(ui.clip_rect()));

                                    child.add(
                                        egui::Label::new(
                                            egui::RichText::new(&card.name)
                                                .strong()
                                                .size(14.0)
                                                .color(pal.text_primary),
                                        )
                                        .truncate(),
                                    );

                                    child.with_layout(
                                        egui::Layout::bottom_up(egui::Align::LEFT),
                                        |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    egui::RichText::new(&card.subtitle)
                                                        .size(11.5)
                                                        .color(if hovered {
                                                            acc_txt
                                                        } else {
                                                            pal.text_secondary
                                                        }),
                                                );
                                                if card.hi_res_count > 0 {
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            ramp_quality_badge(
                                                                ui,
                                                                QualityTier::HiRes,
                                                                pal,
                                                                true,
                                                            );
                                                        },
                                                    );
                                                }
                                            });
                                        },
                                    );
                                }

                                if resp.clicked() {
                                    selected = Some(card.name.clone());
                                }
                            }
                        });
                    }
                });
        }
    }

    selected
}

/// Overlay Glass Toast singkat dengan fade halus & indikator geser saat zoom berubah
pub fn paint_zoom_toast(
    ctx: &egui::Context,
    panel_rect: egui::Rect,
    mode: ListViewMode,
    zoom_visual: f32,
    toast_alpha: f32,
    accent: AccentTheme,
    pal: &ThemePalette,
    lang: AppLanguage,
) {
    let a = toast_alpha.clamp(0.0, 1.0);
    if a <= 0.01 {
        return;
    }

    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("ramp_zoom_toast"),
    ));
    let w = 224.0;
    let h = 42.0;
    // Sedikit slide-down masuk saat muncul
    let slide_y = (1.0 - a) * -8.0;
    let toast_rect = egui::Rect::from_center_size(
        egui::pos2(panel_rect.center().x, panel_rect.top() + 42.0 + slide_y),
        egui::vec2(w, h),
    );

    let bg = pal.glass_modal.linear_multiply(a);
    let border = accent.border_tint(pal.mode).linear_multiply(a);
    let txt_col = pal.text_primary.linear_multiply(a);

    painter.rect(
        toast_rect,
        egui::Rounding::same(21.0),
        bg,
        egui::Stroke::new(1.2_f32, border),
    );

    painter.text(
        egui::pos2(toast_rect.center().x, toast_rect.top() + 15.0),
        egui::Align2::CENTER_CENTER,
        format!("{}: {}", tr(lang, "Tampilan", "View"), mode.label_lang(lang)),
        egui::FontId::proportional(12.0),
        txt_col,
    );

    // 6 titik + kapsul indikator yang meluncur mulus mengikuti zoom_visual!
    let total_dots = ListViewMode::ALL.len();
    let dot_gap = 12.0;
    let start_x = toast_rect.center().x - ((total_dots as f32 - 1.0) * dot_gap) * 0.5;
    let dot_y = toast_rect.bottom() - 10.0;
    for i in 0..total_dots {
        painter.circle_filled(
            egui::pos2(start_x + i as f32 * dot_gap, dot_y),
            2.2,
            pal.text_muted.linear_multiply(a * 0.7),
        );
    }

    let active_x = start_x + zoom_visual.clamp(0.0, (total_dots - 1) as f32) * dot_gap;
    let active_pill = egui::Rect::from_center_size(
        egui::pos2(active_x, dot_y),
        egui::vec2(12.0, 5.5),
    );
    painter.rect_filled(
        active_pill,
        egui::Rounding::same(3.0),
        accent.fill_accent(pal.mode).linear_multiply(a),
    );
}
