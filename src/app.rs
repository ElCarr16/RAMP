use crate::audio::{AudioMeter, MeterSource, SPECTRUM_BANDS, SymphoniaFileSource};
use crate::dsp::{
    CustomEqProfile, DspConfig, DspHandle, EQ_BANDS, EQ_LABELS, EQ_MAX_DB, EQ_MIN_DB, EqPreset,
    ReplayGainMode, parse_autoeq_txt,
};
use crate::i18n::{AppLanguage, tr};
use crate::library::{
    DecodedArt, ScanEvent, ThumbCache, is_supported_audio_file, load_library_cache,
    save_library_cache_async, save_track_tags, spawn_library_scan, spawn_now_playing_art,
};
use crate::library_views::{
    TrackViewAction, attach_track_context_menu, paint_zoom_toast, render_library_categories,
    render_library_tracks,
};
use crate::lyrics::{
    LrcCandidate, LrcSearchResult, LyricsData, contains_japanese, convert_lyrics_to_romaji,
    embed_lyrics_to_track, load_lyrics_for_track, lyrics_cache_key, parse_lyrics_text,
    spawn_lrclib_search, spawn_translate_lyrics,
};
use crate::media_controls::OsMediaControls;
use crate::models::{
    Config, DisplayRow, GroupCard, ListViewMode, LyricsDisplayMode, LyricsTranslateLang,
    MAX_VOLUME_STEPS, NavTab, NowPlayingMode, PlaylistSortBy, QualityTier, RepeatMode, SortBy,
    Track, config_file_path, format_durasi, library_cache_path, steps_to_volume, volume_to_steps,
};
use crate::online_lookup::{
    OnlineCoverCandidate, OnlineMetadataCandidate, spawn_cover_search, spawn_listenbrainz_submit,
    spawn_metadata_search,
};
use crate::playlist::{
    LibraryMatcher, PlaylistEntry, UserPlaylist, export_playlist_json, export_playlist_m3u8,
    import_playlist_file,
};
use crate::theme::*;
use crate::tray::{RampTray, TrayAction};
use crate::widgets::*;
use eframe::egui;
use rfd::FileDialog;
use rodio::{OutputStream, Sink};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

const ROW_HEIGHT: f32 = 44.0;
const APP_ICON_PNG: &[u8] = include_bytes!("../assets/ramp_icon.png");

#[derive(Clone, Copy, PartialEq, Eq)]
enum CoverGesture {
    None,
    TogglePlay,
    Next,
    Prev,
}

struct TagEditorState {
    track_idx: usize,
    path: PathBuf,
    title: String,
    artist: String,
    album: String,
    genre: String,
    year_str: String,
    track_str: String,
    new_cover_path: Option<PathBuf>,
    new_cover_bytes: Option<(Vec<u8>, u32, u32, String, egui::TextureHandle)>,
    active_picker_tab: u8, // 0 = None, 1 = Cover Online, 2 = Metadata Online
    cover_search_query: String,
    cover_rx: Option<Receiver<Result<Vec<OnlineCoverCandidate>, String>>>,
    cover_results: Vec<(OnlineCoverCandidate, egui::TextureHandle)>,
    cover_error: Option<String>,
    meta_search_query: String,
    meta_rx: Option<Receiver<Result<Vec<OnlineMetadataCandidate>, String>>>,
    meta_results: Vec<OnlineMetadataCandidate>,
    meta_error: Option<String>,
}

pub struct RampApp {
    _stream: OutputStream,
    stream_handle: rodio::OutputStreamHandle,
    sink: Sink,
    fade_out_sink: Option<(Sink, f64, f64)>,
    meter: AudioMeter,
    dsp_handle: DspHandle,
    dsp_config: DspConfig,
    eq_profile_name_buf: String,
    config_tx: Sender<(PathBuf, Config)>,
    os_media: Option<OsMediaControls>,
    tray: Option<RampTray>,
    last_smtc_sync: f64,
    smtc_cover_url: Option<String>,
    sleep_until: Option<f64>,
    sleep_end_of_track: bool,
    playback_speed: f32,
    ab_loop_a: Option<f32>,
    ab_loop_b: Option<f32>,
    show_eq_window: bool,
    mini_player_mode: bool,
    mini_always_on_top: bool,
    saved_window_size: egui::Vec2,

    // Pustaka & scan async
    daftar_folder: Vec<PathBuf>,
    extra_files: Vec<PathBuf>,
    playlist: Vec<Track>,
    scan_rx: Option<Receiver<ScanEvent>>,
    scan_progress: usize,
    buka_kelola_folder: bool,

    // Playback & Queue berbasis konteks
    index_aktif: Option<usize>,
    play_queue: Vec<usize>,
    queue_pos: Option<usize>,
    play_history: Vec<usize>,
    show_queue_drawer: bool,
    queue_drag_src: Option<usize>,

    // Artwork, Cross-Fade Background & Lirik bergerak ala Spotify
    album_art: Option<egui::TextureHandle>,
    album_art_prev: Option<egui::TextureHandle>,
    bg_blur: Option<egui::TextureHandle>,
    bg_blur_prev: Option<egui::TextureHandle>,
    art_color_curr: Option<egui::Color32>,
    art_color_prev: Option<egui::Color32>,
    bg_fade: f32,
    art_fade: f32,
    tex_slot_toggle: bool,
    art_rx: Option<Receiver<DecodedArt>>,
    lrc_rx: Option<Receiver<LrcSearchResult>>,
    lyrics_picker_open: bool,
    lyrics_picker_path: Option<PathBuf>,
    lyrics_picker_query: String,
    lyrics_candidates: Vec<LrcCandidate>,
    lyrics_search_error: Option<String>,
    thumb_cache: ThumbCache,
    lyrics: LyricsData,
    lyrics_scroll_y: f32,
    lyrics_target_y: f32,
    lyrics_manual_until: f64,
    lyrics_offsets: HashMap<PathBuf, f32>,
    lyrics_display_mode: LyricsDisplayMode,
    lyrics_translate_lang: LyricsTranslateLang,
    lyrics_romaji_default: bool,
    lyrics_show_romaji: bool,
    lyrics_romaji_lines: Vec<String>,
    lyrics_show_translation: bool,
    lyrics_translated_lines: Vec<String>,
    lyrics_translate_rx: Option<Receiver<Result<Vec<String>, String>>>,
    lyrics_translated_key: String,
    lyric_anim_active: Option<usize>,
    lyric_anim_prev: Option<usize>,
    lyric_slide_t: f32,
    lyric_slide_dir: f32,
    lyric_focus_smooth: f32,

    // Kontrol Audio & Preferensi Tema (Dark / Light + Aksen)
    volume: f32,
    muted: bool,
    sedang_seek: Option<f32>,
    shuffle: bool,
    repeat: RepeatMode,
    accent: AccentTheme,
    theme_mode: ThemeMode,
    now_playing_mode: NowPlayingMode,
    list_view_mode: ListViewMode,
    view_zoom_visual: f32,
    view_transition: f32,
    zoom_toast_until: f64,
    zoom_toast_alpha: f32,
    last_zoom_step_time: f64,

    // Favorit, Riwayat, Statistik & Playlist Pengguna
    favorites: HashSet<PathBuf>,
    recently_played: Vec<PathBuf>,
    play_counts: HashMap<PathBuf, u32>,
    total_listening_secs: u64,
    listen_acc_sec: f32,
    user_playlists: Vec<UserPlaylist>,
    playlist_sort_by: PlaylistSortBy,
    playlist_sort_asc: bool,
    playlist_search: String,
    cached_playlist_resolved: Vec<Vec<Option<usize>>>,
    playlist_cache_dirty: bool,
    selected_playlist: Option<usize>,
    pl_track_order_label: &'static str,
    pl_drag_src: Option<usize>,
    new_playlist_name: String,
    renaming_playlist: bool,
    rename_buffer: String,
    add_to_playlist_track: Option<usize>,
    tag_editor: Option<TagEditorState>,
    notice_toast: Option<(String, f64)>,
    audio_output_device: Option<String>,
    available_output_devices: Vec<String>,
    enable_bg_blur: bool,
    enable_seek_wave: bool,
    micro_fade_in: bool,
    language: AppLanguage,
    settings_cat: u8,
    last_listen_save_secs: u64,
    pending_restore_track: Option<(PathBuf, f32)>,
    shuffle_bag: Vec<usize>,
    ui_scale: f32,
    auto_watch_folders: bool,
    last_watch_check: f64,
    last_watch_sig: u64,
    listenbrainz_enabled: bool,
    listenbrainz_token: String,
    scrobbled_current_track: bool,
    smart_playlist_view: Option<u8>,
    batch_editor_open: bool,
    batch_indices: Vec<usize>,
    batch_artist: String,
    batch_album: String,
    batch_genre: String,
    batch_year: String,
    batch_cover_path: Option<PathBuf>,
    library_health_report: Option<(usize, usize, Vec<usize>, Vec<usize>)>,

    // Navigasi & Pencarian
    tab_aktif: NavTab,
    grup_dipilih: Option<String>,
    folder_tree_mode: bool,
    folder_tree_dir: Option<PathBuf>,
    prev_tab_before_np: NavTab,
    prev_grup_before_np: Option<String>,
    prev_playlist_before_np: Option<usize>,
    playing_source_tab: Option<NavTab>,
    playing_source_group: Option<String>,
    playing_source_playlist: Option<usize>,
    playing_source_folder_tree_mode: bool,
    playing_source_folder_tree_dir: Option<PathBuf>,
    is_fullscreen: bool,
    cari: String,
    focus_search_next: bool,
    sort_by: SortBy,
    sort_asc: bool,
    grup_tersembunyi: HashSet<String>,

    // Cache tampilan tervirtualisasi
    cache_dirty: bool,
    cached_rows: Vec<DisplayRow>,
    cached_groups: Vec<GroupCard>,
    cached_visible_tracks: Vec<usize>,
    cached_visible_total_secs: u64,
    scroll_to_row: Option<usize>,
    hires_total: usize,
    sq_total: usize,
    stats_cache_dirty: bool,
    cached_stats_size_gb: f64,
    cached_stats_tiers: [usize; 4],
    cached_top_tracks: Vec<(usize, u32)>,
    cached_top_artists: Vec<(String, u32)>,

    // State animasi VU Meter, Spectrum, Vinyl, dan gelombang One UI
    vu_left: f32,
    vu_right: f32,
    spec_smooth: [f32; SPECTRUM_BANDS],
    spec_peaks: [f32; SPECTRUM_BANDS],
    vinyl_angle: f32,
    vinyl_arm_pos: f32,
    vinyl_swap_anim: f32,
    np_swipe_dx: f32,
    np_slide_t: f32,
    np_slide_dir: f32,
    seek_wave_amp: f32,
    last_frame_time: f64,

    status: String,
}

impl RampApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = &cc.egui_ctx;
        let mut cfg = Config::default();
        if let Ok(isi) = fs::read_to_string(config_file_path()) {
            if let Ok(parsed) = serde_json::from_str::<Config>(&isi) {
                cfg = parsed;
            }
        }

        let available_output_devices = Self::enumerate_output_devices();
        let ((_stream, stream_handle), used_cfg_dev) =
            Self::open_output_stream_for(cfg.audio_output_device.as_deref());
        let active_output_device = if used_cfg_dev {
            cfg.audio_output_device
        } else {
            None
        };
        let sink = Sink::try_new(&stream_handle).expect("Gagal membuat audio sink");
        let meter = AudioMeter::new();
        let os_media = OsMediaControls::new(cc, ctx);
        let tray = RampTray::new(APP_ICON_PNG);

        let volume = cfg.volume.clamp(0.0, 1.5);
        sink.set_volume(volume);
        let playback_speed = cfg.playback_speed.clamp(0.5, 2.0);
        sink.set_speed(playback_speed);
        let dsp_config = cfg.dsp.clone();
        let dsp_handle = DspHandle::new(dsp_config.clone());
        let mini_always_on_top = cfg.mini_always_on_top;

        // Thread penulis config.json asinkron agar simpan_config() tidak pernah memblokir UI/audio
        let (config_tx, config_rx) = mpsc::channel::<(PathBuf, Config)>();
        thread::spawn(move || {
            while let Ok(mut pending) = config_rx.recv() {
                // Coalesce penulisan beruntun (mis. saat geser volume/EQ cepat) -> cukup tulis versi terbaru
                while let Ok(newer) = config_rx.try_recv() {
                    pending = newer;
                }
                let (path, cfg_data) = pending;
                if let Ok(json) = serde_json::to_string_pretty(&cfg_data) {
                    if let Some(parent) = path.parent() {
                        if !parent.as_os_str().is_empty() {
                            let _ = fs::create_dir_all(parent);
                        }
                    }
                    let _ = fs::write(path, json);
                }
            }
        });

        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        apply_ramp_theme(ctx, cfg.theme_mode, cfg.accent);

        let daftar_folder: Vec<PathBuf> = cfg
            .daftar_folder
            .into_iter()
            .filter(|p| p.is_dir())
            .collect();

        let pending_restore_track = cfg
            .last_played_path
            .clone()
            .map(|p| (p, cfg.last_played_pos_secs))
            .or_else(|| cfg.recently_played.first().cloned().map(|p| (p, 0.0)));

        let mut app = Self {
            _stream,
            stream_handle,
            sink,
            fade_out_sink: None,
            meter,
            dsp_handle,
            dsp_config,
            eq_profile_name_buf: String::new(),
            config_tx,
            os_media,
            tray,
            last_smtc_sync: 0.0,
            smtc_cover_url: None,
            sleep_until: None,
            sleep_end_of_track: false,
            playback_speed,
            ab_loop_a: None,
            ab_loop_b: None,
            show_eq_window: false,
            mini_player_mode: false,
            mini_always_on_top,
            saved_window_size: egui::vec2(1180.0, 740.0),
            daftar_folder,
            extra_files: Vec::new(),
            playlist: Vec::new(),
            scan_rx: None,
            scan_progress: 0,
            buka_kelola_folder: false,
            index_aktif: None,
            play_queue: Vec::new(),
            queue_pos: None,
            play_history: Vec::new(),
            show_queue_drawer: false,
            queue_drag_src: None,
            album_art: None,
            album_art_prev: None,
            bg_blur: None,
            bg_blur_prev: None,
            art_color_curr: None,
            art_color_prev: None,
            bg_fade: 1.0,
            art_fade: 1.0,
            tex_slot_toggle: false,
            art_rx: None,
            lrc_rx: None,
            lyrics_picker_open: false,
            lyrics_picker_path: None,
            lyrics_picker_query: String::new(),
            lyrics_candidates: Vec::new(),
            lyrics_search_error: None,
            thumb_cache: ThumbCache::new(ctx.clone(), 420),
            lyrics: LyricsData::default(),
            lyrics_scroll_y: 0.0,
            lyrics_target_y: 0.0,
            lyrics_manual_until: 0.0,
            lyrics_offsets: cfg.lyrics_offsets,
            lyrics_display_mode: cfg.lyrics_display_mode,
            lyrics_translate_lang: cfg.lyrics_translate_lang,
            lyrics_romaji_default: cfg.lyrics_romaji_default,
            lyrics_show_romaji: cfg.lyrics_romaji_default,
            lyrics_romaji_lines: Vec::new(),
            lyrics_show_translation: false,
            lyrics_translated_lines: Vec::new(),
            lyrics_translate_rx: None,
            lyrics_translated_key: String::new(),
            lyric_anim_active: None,
            lyric_anim_prev: None,
            lyric_slide_t: 1.0,
            lyric_slide_dir: 1.0,
            lyric_focus_smooth: -1.0,
            volume,
            muted: false,
            sedang_seek: None,
            shuffle: cfg.shuffle,
            repeat: cfg.repeat,
            accent: cfg.accent,
            theme_mode: cfg.theme_mode,
            now_playing_mode: cfg.now_playing_mode,
            list_view_mode: cfg.list_view_mode,
            view_zoom_visual: cfg.list_view_mode.index() as f32,
            view_transition: 1.0,
            zoom_toast_until: 0.0,
            zoom_toast_alpha: 0.0,
            last_zoom_step_time: 0.0,
            favorites: cfg.favorites,
            recently_played: cfg.recently_played,
            play_counts: cfg.play_counts,
            total_listening_secs: cfg.total_listening_secs,
            listen_acc_sec: 0.0,
            user_playlists: cfg.user_playlists,
            playlist_sort_by: cfg.playlist_sort_by,
            playlist_sort_asc: cfg.playlist_sort_asc,
            playlist_search: String::new(),
            cached_playlist_resolved: Vec::new(),
            playlist_cache_dirty: true,
            selected_playlist: None,
            pl_track_order_label: "Urutan Kustom",
            pl_drag_src: None,
            new_playlist_name: String::new(),
            renaming_playlist: false,
            rename_buffer: String::new(),
            add_to_playlist_track: None,
            tag_editor: None,
            notice_toast: None,
            audio_output_device: active_output_device,
            available_output_devices,
            enable_bg_blur: cfg.enable_bg_blur,
            enable_seek_wave: cfg.enable_seek_wave,
            micro_fade_in: cfg.micro_fade_in,
            language: cfg.language,
            settings_cat: 0,
            last_listen_save_secs: cfg.total_listening_secs,
            pending_restore_track,
            shuffle_bag: Vec::new(),
            ui_scale: cfg.ui_scale.clamp(0.85, 1.25),
            auto_watch_folders: cfg.auto_watch_folders,
            last_watch_check: 0.0,
            last_watch_sig: 0,
            listenbrainz_enabled: cfg.listenbrainz_enabled,
            listenbrainz_token: cfg.listenbrainz_token,
            scrobbled_current_track: false,
            smart_playlist_view: None,
            batch_editor_open: false,
            batch_indices: Vec::new(),
            batch_artist: String::new(),
            batch_album: String::new(),
            batch_genre: String::new(),
            batch_year: String::new(),
            batch_cover_path: None,
            library_health_report: None,
            tab_aktif: NavTab::SemuaLagu,
            grup_dipilih: None,
            folder_tree_mode: false,
            folder_tree_dir: None,
            prev_tab_before_np: NavTab::SemuaLagu,
            prev_grup_before_np: None,
            prev_playlist_before_np: None,
            playing_source_tab: None,
            playing_source_group: None,
            playing_source_playlist: None,
            playing_source_folder_tree_mode: false,
            playing_source_folder_tree_dir: None,
            is_fullscreen: false,
            cari: String::new(),
            focus_search_next: false,
            sort_by: cfg.sort_by,
            sort_asc: cfg.sort_asc,
            grup_tersembunyi: HashSet::new(),
            cache_dirty: true,
            cached_rows: Vec::new(),
            cached_groups: Vec::new(),
            cached_visible_tracks: Vec::new(),
            cached_visible_total_secs: 0,
            scroll_to_row: None,
            hires_total: 0,
            sq_total: 0,
            stats_cache_dirty: true,
            cached_stats_size_gb: 0.0,
            cached_stats_tiers: [0; 4],
            cached_top_tracks: Vec::new(),
            cached_top_artists: Vec::new(),
            vu_left: 0.0,
            vu_right: 0.0,
            spec_smooth: [0.0; SPECTRUM_BANDS],
            spec_peaks: [0.0; SPECTRUM_BANDS],
            vinyl_angle: 0.0,
            vinyl_arm_pos: 0.0,
            vinyl_swap_anim: 1.0,
            np_swipe_dx: 0.0,
            np_slide_t: 1.0,
            np_slide_dir: 1.0,
            seek_wave_amp: 0.0,
            last_frame_time: 0.0,
            status: "Siap — Pilih lagu atau Drag & Drop folder/file audio".to_string(),
        };

        if !app.daftar_folder.is_empty() {
            app.last_watch_sig = Self::compute_folders_watch_sig(&app.daftar_folder);
            if let Some(cached_tracks) =
                load_library_cache(&library_cache_path(), &app.daftar_folder)
            {
                app.terapkan_hasil_scan(cached_tracks, false);
                app.try_restore_last_played(ctx);
                app.status = format!(
                    "{} lagu dimuat instan ({} Hi-Res, {} SQ) • Klik ↻ untuk pindai ulang",
                    app.playlist.len(),
                    app.hires_total,
                    app.sq_total
                );
            } else {
                app.mulai_scan_async(ctx);
            }
        }

        app
    }

    fn build_config(&self) -> Config {
        let last_played_path = self
            .index_aktif
            .and_then(|i| self.playlist.get(i))
            .map(|t| t.path.clone())
            .or_else(|| {
                self.pending_restore_track
                    .as_ref()
                    .map(|(p, _)| p.clone())
            });
        let last_played_pos_secs = if self.index_aktif.is_some() {
            self.sedang_seek
                .unwrap_or_else(|| self.sink.get_pos().as_secs_f32())
        } else {
            self.pending_restore_track
                .as_ref()
                .map(|(_, s)| *s)
                .unwrap_or(0.0)
        };

        Config {
            daftar_folder: self.daftar_folder.clone(),
            volume: self.volume,
            shuffle: self.shuffle,
            repeat: self.repeat,
            sort_by: self.sort_by,
            sort_asc: self.sort_asc,
            accent: self.accent,
            theme_mode: self.theme_mode,
            now_playing_mode: self.now_playing_mode,
            list_view_mode: self.list_view_mode,
            favorites: self.favorites.clone(),
            recently_played: self.recently_played.clone(),
            user_playlists: self.user_playlists.clone(),
            playlist_sort_by: self.playlist_sort_by,
            playlist_sort_asc: self.playlist_sort_asc,
            playback_speed: self.playback_speed,
            play_counts: self.play_counts.clone(),
            total_listening_secs: self.total_listening_secs,
            dsp: self.dsp_config.clone(),
            mini_always_on_top: self.mini_always_on_top,
            audio_output_device: self.audio_output_device.clone(),
            enable_bg_blur: self.enable_bg_blur,
            enable_seek_wave: self.enable_seek_wave,
            micro_fade_in: self.micro_fade_in,
            language: self.language,
            last_played_path,
            last_played_pos_secs,
            ui_scale: self.ui_scale,
            auto_watch_folders: self.auto_watch_folders,
            listenbrainz_enabled: self.listenbrainz_enabled,
            listenbrainz_token: self.listenbrainz_token.clone(),
            lyrics_offsets: self.lyrics_offsets.clone(),
            lyrics_display_mode: self.lyrics_display_mode,
            lyrics_translate_lang: self.lyrics_translate_lang,
            lyrics_romaji_default: self.lyrics_romaji_default,
        }
    }

    fn lyrics_has_japanese(&self) -> bool {
        self.lyrics
            .lines
            .iter()
            .any(|l| contains_japanese(&l.text))
    }

    fn ensure_romaji_computed(&mut self) {
        if self.lyrics_romaji_lines.len() != self.lyrics.lines.len() {
            self.lyrics_romaji_lines = convert_lyrics_to_romaji(&self.lyrics.lines);
        }
    }

    fn reset_lyrics_overlays(&mut self) {
        self.lyrics_romaji_lines.clear();
        self.lyrics_translated_lines.clear();
        self.lyrics_translate_rx = None;
        self.lyrics_translated_key.clear();
        self.lyrics_show_translation = false;
        self.lyrics_show_romaji = self.lyrics_romaji_default && self.lyrics_has_japanese();
        if self.lyrics_show_romaji {
            self.ensure_romaji_computed();
        }
    }

    fn trigger_lyrics_translation(&mut self, ctx: &egui::Context, now: f64) {
        if self.lyrics.is_empty() {
            return;
        }
        let key = lyrics_cache_key(&self.lyrics.lines);
        let target = self.lyrics_translate_lang.resolve_code(self.language);
        let full_key = format!("{}_{}", key, target);
        if self.lyrics_translated_key == full_key
            && self.lyrics_translated_lines.len() == self.lyrics.lines.len()
        {
            self.lyrics_show_translation = true;
            return;
        }
        let raw_lines: Vec<String> = self.lyrics.lines.iter().map(|l| l.text.clone()).collect();
        self.lyrics_translated_key = full_key;
        self.lyrics_translate_rx = Some(spawn_translate_lyrics(
            raw_lines,
            target.to_string(),
            key,
            ctx.clone(),
        ));
        self.show_notice(
            tr(
                self.language,
                "Menerjemahkan lirik...",
                "Translating lyrics...",
            )
            .to_string(),
            now,
        );
    }

    fn resolve_lyric_line_display(&self, idx: usize) -> (&str, Option<&str>) {
        let orig = self
            .lyrics
            .lines
            .get(idx)
            .map(|l| l.text.as_str())
            .unwrap_or("");
        let primary = if self.lyrics_show_romaji {
            self.lyrics_romaji_lines
                .get(idx)
                .map(|s| s.as_str())
                .unwrap_or(orig)
        } else {
            orig
        };
        let trans = if self.lyrics_show_translation {
            self.lyrics_translated_lines
                .get(idx)
                .map(|s| s.as_str())
                .filter(|s| !s.is_empty())
        } else {
            None
        };
        if self.lyrics_display_mode == LyricsDisplayMode::Replace {
            if let Some(t) = trans {
                return (t, None);
            }
        }
        (primary, trans)
    }

    fn current_lyrics_offset(&self) -> f32 {
        self.index_aktif
            .and_then(|i| self.playlist.get(i))
            .and_then(|t| self.lyrics_offsets.get(&t.path).copied())
            .unwrap_or(0.0)
    }

    fn set_current_lyrics_offset(&mut self, offset: f32) {
        if let Some(path) = self
            .index_aktif
            .and_then(|i| self.playlist.get(i))
            .map(|t| t.path.clone())
        {
            let clamped = offset.clamp(-30.0, 30.0);
            if clamped.abs() < 0.01 {
                self.lyrics_offsets.remove(&path);
            } else {
                self.lyrics_offsets.insert(path, clamped);
            }
            self.simpan_config();
        }
    }

    fn compute_folders_watch_sig(folders: &[PathBuf]) -> u64 {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        for f in folders {
            f.hash(&mut hasher);
            if let Ok(meta) = fs::metadata(f) {
                if let Ok(m) = meta.modified() {
                    if let Ok(dur) = m.duration_since(std::time::UNIX_EPOCH) {
                        dur.as_secs().hash(&mut hasher);
                    }
                }
            }
            if let Ok(rd) = fs::read_dir(f) {
                rd.count().hash(&mut hasher);
            }
        }
        hasher.finish()
    }

    fn simpan_config(&self) {
        let cfg = self.build_config();
        let _ = self.config_tx.send((config_file_path(), cfg));
    }

    fn try_restore_last_played(&mut self, ctx: &egui::Context) {
        if self.index_aktif.is_some() || self.playlist.is_empty() {
            return;
        }
        let Some((path, pos_secs)) = self.pending_restore_track.take() else {
            return;
        };
        let Some(index) = self.playlist.iter().position(|t| t.path == path) else {
            return;
        };
        let track = self.playlist[index].clone();
        if let Ok(source) = SymphoniaFileSource::open(&track.path) {
            self.sink.clear();
            self.meter.reset();
            self.apply_effective_volume();
            self.sink.set_speed(self.playback_speed);
            let metered = MeterSource::new_with_fade(
                source,
                self.meter.clone(),
                self.dsp_handle.clone(),
                self.micro_fade_in,
            );
            self.sink.append(metered);
            self.sink.pause();
            let dur_s = track.durasi.as_secs_f32();
            if pos_secs > 0.5 && (dur_s <= 0.0 || pos_secs < dur_s - 1.0) {
                let _ = self.sink.try_seek(Duration::from_secs_f32(pos_secs));
            }
            self.index_aktif = Some(index);
            self.sedang_seek = None;
            if let Some(pos) = self.play_queue.iter().position(|&i| i == index) {
                self.queue_pos = Some(pos);
            }
            self.sync_replay_gain_for_active();
            if let Some(om) = self.os_media.as_mut() {
                om.update_metadata(&track.judul, &track.artis, &track.album, track.durasi, None);
                om.update_playback(false, true, Duration::from_secs_f32(pos_secs.max(0.0)));
            }
            self.art_rx = Some(spawn_now_playing_art(track.path.clone(), ctx.clone()));
            self.status = format!(
                "{} — {} [{}]",
                track.artis, track.judul, track.tech_spec_short
            );
        }
    }

    fn apply_dsp_change(&mut self, save: bool) {
        self.dsp_handle.update(self.dsp_config.clone());
        self.sync_replay_gain_for_active();
        if save {
            self.simpan_config();
        }
    }

    fn enumerate_output_devices() -> Vec<String> {
        use rodio::cpal::traits::{DeviceTrait, HostTrait};
        let host = rodio::cpal::default_host();
        let mut names = Vec::new();
        if let Ok(devs) = host.output_devices() {
            for d in devs {
                if let Ok(name) = d.name() {
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
        }
        names
    }

    fn open_output_stream_for(
        device_name: Option<&str>,
    ) -> ((OutputStream, rodio::OutputStreamHandle), bool) {
        use rodio::cpal::traits::{DeviceTrait, HostTrait};
        if let Some(target) = device_name {
            let host = rodio::cpal::default_host();
            if let Ok(devs) = host.output_devices() {
                for d in devs {
                    if d.name().ok().as_deref() == Some(target) {
                        if let Ok(pair) = OutputStream::try_from_device(&d) {
                            return (pair, true);
                        }
                    }
                }
            }
            return (
                OutputStream::try_default().expect("Gagal mengakses perangkat audio"),
                false,
            );
        }
        (
            OutputStream::try_default().expect("Gagal mengakses perangkat audio"),
            true,
        )
    }

    fn switch_audio_output_device(
        &mut self,
        ctx: &egui::Context,
        device_name: Option<String>,
        now: f64,
    ) {
        let was_active = self.index_aktif;
        let was_playing = was_active.is_some() && !self.sink.is_paused();
        let cur_pos = self.sink.get_pos();

        self.sink.stop();
        let ((new_stream, new_handle), matched) =
            Self::open_output_stream_for(device_name.as_deref());
        if let Ok(new_sink) = Sink::try_new(&new_handle) {
            self._stream = new_stream;
            self.stream_handle = new_handle;
            self.fade_out_sink = None;
            self.sink = new_sink;
            self.apply_effective_volume();
            self.sink.set_speed(self.playback_speed);
            self.audio_output_device = if matched { device_name.clone() } else { None };
            self.simpan_config();

            if let Some(idx) = was_active {
                self.putar_lagu_internal(ctx, idx, false);
                if cur_pos.as_secs_f32() > 0.2 {
                    let _ = self.sink.try_seek(cur_pos);
                }
                if !was_playing {
                    self.sink.pause();
                }
            }
            if matched {
                let label = device_name.unwrap_or_else(|| "Default Sistem".to_string());
                self.show_notice(format!("Output audio dialihkan ke: {}", label), now);
            } else {
                self.show_notice(
                    "Perangkat tidak tersedia — kembali ke Default Sistem.".to_string(),
                    now,
                );
            }
        } else {
            self.show_notice("Gagal membuka perangkat output audio tersebut.".to_string(), now);
        }
    }

    fn sync_replay_gain_for_active(&self) {
        let rg_db = self
            .index_aktif
            .and_then(|i| self.playlist.get(i))
            .map(|t| t.effective_replay_gain_db(self.dsp_config.replay_gain))
            .unwrap_or(0.0);
        self.dsp_handle.set_track_replay_gain_db(rg_db);
    }

    fn open_track_in_explorer(&mut self, path: &std::path::Path, now: f64) {
        #[cfg(target_os = "windows")]
        {
            let _ = std::process::Command::new("explorer")
                .arg(format!("/select,{}", path.display()))
                .spawn();
        }
        #[cfg(not(target_os = "windows"))]
        if let Some(parent) = path.parent() {
            let _ = std::process::Command::new("xdg-open").arg(parent).spawn();
        }
        self.show_notice("Membuka lokasi file di Explorer...".to_string(), now);
    }

    fn queue_play_next(&mut self, ti: usize, now: f64) {
        let insert_at = self
            .queue_pos
            .map(|p| p + 1)
            .unwrap_or(0)
            .min(self.play_queue.len());
        self.play_queue.insert(insert_at, ti);
        if let Some(t) = self.playlist.get(ti) {
            self.show_notice(format!("Akan diputar berikutnya: {}", t.judul), now);
        }
    }

    fn queue_append_track(&mut self, ti: usize, now: f64) {
        self.play_queue.push(ti);
        if let Some(t) = self.playlist.get(ti) {
            self.show_notice(format!("Ditambahkan ke antrean: {}", t.judul), now);
        }
    }

    fn trigger_lrclib_fetch(&mut self, ctx: &egui::Context, now: f64) {
        let Some(track) = self.index_aktif.and_then(|i| self.playlist.get(i)).cloned() else {
            return;
        };
        if self.lrc_rx.is_some() {
            return;
        }
        let clean_artist = if track.artis == "Unknown Artist" {
            String::new()
        } else {
            track.artis.clone()
        };
        let q = if clean_artist.is_empty() {
            track.judul.clone()
        } else {
            format!("{} {}", track.judul, clean_artist)
        };
        self.lyrics_picker_open = true;
        self.lyrics_picker_path = Some(track.path.clone());
        self.lyrics_picker_query = q.clone();
        self.lyrics_candidates.clear();
        self.lyrics_search_error = None;
        self.lrc_rx = Some(spawn_lrclib_search(track.path, q, ctx.clone()));
        self.show_notice(format!("Mencari pilihan lirik untuk \"{}\"...", track.judul), now);
    }

    fn set_fullscreen(&mut self, ctx: &egui::Context, enabled: bool, now: f64) {
        if self.is_fullscreen == enabled {
            return;
        }
        if enabled && self.mini_player_mode {
            self.set_mini_player_mode(ctx, false);
        }
        self.is_fullscreen = enabled;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(enabled));
        let msg = if enabled {
            tr(
                self.language,
                "Mode Layar Penuh aktif (F11)",
                "Fullscreen mode enabled (F11)",
            )
        } else {
            tr(
                self.language,
                "Keluar dari Layar Penuh",
                "Exited Fullscreen",
            )
        };
        self.show_notice(msg.to_string(), now);
    }

    fn set_mini_player_mode(&mut self, ctx: &egui::Context, enabled: bool) {
        if self.mini_player_mode == enabled {
            return;
        }
        if enabled {
            if self.is_fullscreen {
                self.is_fullscreen = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            }
            if let Some(rect) = ctx.input(|i| i.viewport().inner_rect) {
                let sz = rect.size();
                if sz.x >= 680.0 && sz.y >= 420.0 {
                    self.saved_window_size = sz;
                }
            }
            self.show_eq_window = false;
            self.show_queue_drawer = false;
            self.buka_kelola_folder = false;
            self.add_to_playlist_track = None;
            self.mini_player_mode = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(egui::vec2(
                380.0, 168.0,
            )));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(452.0, 182.0)));
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                if self.mini_always_on_top {
                    egui::WindowLevel::AlwaysOnTop
                } else {
                    egui::WindowLevel::Normal
                },
            ));
        } else {
            self.mini_player_mode = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                egui::WindowLevel::Normal,
            ));
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(egui::vec2(
                900.0, 560.0,
            )));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(self.saved_window_size));
        }
    }

    fn toggle_mini_always_on_top(&mut self, ctx: &egui::Context) {
        self.mini_always_on_top = !self.mini_always_on_top;
        if self.mini_player_mode {
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                if self.mini_always_on_top {
                    egui::WindowLevel::AlwaysOnTop
                } else {
                    egui::WindowLevel::Normal
                },
            ));
        }
        self.simpan_config();
    }

    /// Simpan asal tab/playlist/album/folder tempat lagu mulai diputar
    fn capture_playing_source(&mut self) {
        if self.tab_aktif != NavTab::NowPlaying && self.tab_aktif != NavTab::Pengaturan {
            self.playing_source_tab = Some(self.tab_aktif);
            self.playing_source_group = self.grup_dipilih.clone();
            self.playing_source_playlist = self.selected_playlist;
            self.playing_source_folder_tree_mode = self.folder_tree_mode;
            self.playing_source_folder_tree_dir = self.folder_tree_dir.clone();
        }
    }

    /// Buka layar Now Playing sambil mengingat tab, playlist, atau grup/album asal
    fn enter_now_playing(&mut self) {
        if self.tab_aktif != NavTab::NowPlaying {
            self.prev_tab_before_np = self.tab_aktif;
            self.prev_grup_before_np = self.grup_dipilih.clone();
            self.prev_playlist_before_np = self.selected_playlist;
            self.tab_aktif = NavTab::NowPlaying;
            self.view_transition = 0.0;
            self.cache_dirty = true;
        }
    }

    /// Kembali dari Now Playing persis ke asal pemutaran (Playlist, Favorit, Album, Folder, Semua Lagu)
    fn exit_now_playing_to_previous(&mut self) {
        if self.index_aktif.is_some() {
            if let Some(src_tab) = self.playing_source_tab {
                self.tab_aktif = if src_tab == NavTab::NowPlaying {
                    NavTab::SemuaLagu
                } else {
                    src_tab
                };
                self.grup_dipilih = self.playing_source_group.clone();
                self.selected_playlist = self
                    .playing_source_playlist
                    .filter(|&idx| idx < self.user_playlists.len());
                self.folder_tree_mode = self.playing_source_folder_tree_mode;
                self.folder_tree_dir = self.playing_source_folder_tree_dir.clone();
                self.renaming_playlist = false;
                self.view_transition = 0.0;
                self.cache_dirty = true;
                return;
            }
        }
        let target_tab = if self.prev_tab_before_np == NavTab::NowPlaying {
            NavTab::SemuaLagu
        } else {
            self.prev_tab_before_np
        };
        self.tab_aktif = target_tab;
        self.grup_dipilih = self.prev_grup_before_np.clone();
        self.selected_playlist = self
            .prev_playlist_before_np
            .filter(|&idx| idx < self.user_playlists.len());
        self.renaming_playlist = false;
        self.view_transition = 0.0;
        self.cache_dirty = true;
    }

    /// Toggle buka/tutup Now Playing saat klik cover album di pojok kiri bawah
    fn toggle_now_playing(&mut self) {
        if self.tab_aktif == NavTab::NowPlaying {
            self.exit_now_playing_to_previous();
        } else {
            self.enter_now_playing();
        }
    }

    fn set_theme_mode(&mut self, ctx: &egui::Context, mode: ThemeMode) {
        if self.theme_mode != mode {
            self.theme_mode = mode;
            apply_ramp_theme(ctx, self.theme_mode, self.accent);
            self.simpan_config();
        }
    }

    fn set_list_view_mode(&mut self, mode: ListViewMode, now: f64) {
        if self.list_view_mode != mode {
            let prev = self.list_view_mode;
            self.list_view_mode = mode;
            // Transisi halus saat struktur tampilan berubah (mis. List <-> Grid)
            let same_grid_family = matches!(
                (prev, mode),
                (ListViewMode::SmallGrid, ListViewMode::LargeGrid)
                    | (ListViewMode::LargeGrid, ListViewMode::SmallGrid)
            );
            if !same_grid_family {
                self.view_transition = 0.0;
            }
            self.zoom_toast_until = now + 1.35;
            self.last_zoom_step_time = now;
            self.simpan_config();
        }
    }

    fn mulai_scan_async(&mut self, ctx: &egui::Context) {
        self.scan_progress = 0;
        self.status = "Memindai pustaka musik di latar belakang...".to_string();
        self.scan_rx = Some(spawn_library_scan(
            self.daftar_folder.clone(),
            self.extra_files.clone(),
            self.playlist.clone(),
            ctx.clone(),
        ));
    }

    fn poll_background_tasks(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.scan_rx {
            let mut finished_tracks = None;
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    ScanEvent::Progress(n) => {
                        self.scan_progress = n;
                        self.status = format!("Memindai pustaka... {} lagu ditemukan", n);
                    }
                    ScanEvent::Finished(tracks) => {
                        finished_tracks = Some(tracks);
                    }
                }
            }
            if let Some(tracks) = finished_tracks {
                self.scan_rx = None;
                self.terapkan_hasil_scan(tracks, true);
                self.try_restore_last_played(ctx);
                self.last_watch_sig = Self::compute_folders_watch_sig(&self.daftar_folder);
            }
        }

        // Live Folder Watcher: cek perubahan folder setiap 6 detik
        let now_watch = ctx.input(|i| i.time);
        if self.auto_watch_folders
            && self.scan_rx.is_none()
            && !self.daftar_folder.is_empty()
            && now_watch - self.last_watch_check >= 6.0
        {
            self.last_watch_check = now_watch;
            let sig = Self::compute_folders_watch_sig(&self.daftar_folder);
            if sig != self.last_watch_sig {
                self.last_watch_sig = sig;
                self.mulai_scan_async(ctx);
            }
        }

        if let Some(rx) = &self.art_rx {
            if let Ok(decoded) = rx.try_recv() {
                self.art_rx = None;
                let still_active = self
                    .index_aktif
                    .and_then(|i| self.playlist.get(i))
                    .map(|t| t.path == decoded.path)
                    .unwrap_or(false);
                if still_active {
                    // Alternasi slot tekstur A/B agar tekstur lama tetap utuh selama cross-fade
                    self.tex_slot_toggle = !self.tex_slot_toggle;
                    let art_key = if self.tex_slot_toggle {
                        "ramp_album_art_a"
                    } else {
                        "ramp_album_art_b"
                    };
                    let bg_key = if self.tex_slot_toggle {
                        "ramp_bg_blur_a"
                    } else {
                        "ramp_bg_blur_b"
                    };

                    self.album_art_prev = self.album_art.take();
                    self.bg_blur_prev = self.bg_blur.take();
                    self.art_color_prev = self.art_color_curr.take();

                    self.album_art = decoded
                        .cover
                        .map(|img| ctx.load_texture(art_key, img, egui::TextureOptions::LINEAR));
                    self.bg_blur = decoded
                        .bg_blur
                        .map(|img| ctx.load_texture(bg_key, img, egui::TextureOptions::LINEAR));
                    self.art_color_curr = decoded.dominant_color;
                    self.smtc_cover_url = decoded.smtc_cover_url;
                    self.lyrics = decoded.lyrics;
                    self.reset_lyrics_overlays();
                    self.lyrics_scroll_y = 0.0;
                    self.lyrics_target_y = 0.0;
                    self.lyrics_manual_until = 0.0;
                    self.lyric_anim_active = None;
                    self.lyric_anim_prev = None;
                    self.lyric_slide_t = 1.0;
                    self.lyric_slide_dir = 1.0;
                    self.lyric_focus_smooth = -1.0;

                    if let (Some(om), Some(tr)) = (
                        self.os_media.as_mut(),
                        self.index_aktif.and_then(|i| self.playlist.get(i)),
                    ) {
                        om.update_metadata(
                            &tr.judul,
                            &tr.artis,
                            &tr.album,
                            tr.durasi,
                            self.smtc_cover_url.as_deref(),
                        );
                    }

                    self.bg_fade = 0.0;
                    self.art_fade = 0.0;
                }
            }
        }

        if let Some(rx) = &self.lrc_rx {
            if let Ok(res) = rx.try_recv() {
                self.lrc_rx = None;
                let still_target = self.lyrics_picker_path.as_ref() == Some(&res.path);
                if still_target {
                    match res.result {
                        Ok(list) => {
                            self.lyrics_candidates = list;
                            self.lyrics_search_error = None;
                            self.lyrics_picker_open = true;
                        }
                        Err(e) => {
                            self.lyrics_candidates.clear();
                            self.lyrics_search_error = Some(e);
                            self.lyrics_picker_open = true;
                        }
                    }
                }
            }
        }

        if let Some(rx) = &self.lyrics_translate_rx {
            if let Ok(res) = rx.try_recv() {
                self.lyrics_translate_rx = None;
                match res {
                    Ok(lines) => {
                        self.lyrics_translated_lines = lines;
                        self.lyrics_show_translation = true;
                    }
                    Err(e) => {
                        self.lyrics_translated_key.clear();
                        let now = ctx.input(|i| i.time);
                        self.show_notice(e, now);
                    }
                }
            }
        }

        self.thumb_cache.poll(ctx);
    }

    fn terapkan_hasil_scan(&mut self, tracks: Vec<Track>, save_cache: bool) {
        let active_path = self
            .index_aktif
            .and_then(|i| self.playlist.get(i))
            .map(|t| t.path.clone());

        self.playlist = tracks;
        self.terapkan_sortir();
        self.hitung_statistik_kualitas();
        self.stats_cache_dirty = true;

        if save_cache {
            save_library_cache_async(
                library_cache_path(),
                self.daftar_folder.clone(),
                self.playlist.clone(),
            );
        }

        self.index_aktif = active_path.and_then(|p| self.playlist.iter().position(|t| t.path == p));

        self.play_queue = (0..self.playlist.len()).collect();
        self.queue_pos = self.index_aktif;
        self.play_history.clear();
        self.shuffle_bag.clear();

        if self.index_aktif.is_none() {
            self.sink.clear();
            self.meter.reset();
            if self.bg_blur.is_some() {
                self.bg_blur_prev = self.bg_blur.take();
                self.art_color_prev = self.art_color_curr.take();
                self.bg_fade = 0.0;
            }
            if self.album_art.is_some() {
                self.album_art_prev = self.album_art.take();
                self.art_fade = 0.0;
            }
            self.sedang_seek = None;
            self.status = format!(
                "{} lagu siap ({} Hi-Res, {} SQ) dari {} folder",
                self.playlist.len(),
                self.hires_total,
                self.sq_total,
                self.daftar_folder.len()
            );
        }
        self.cache_dirty = true;
        self.playlist_cache_dirty = true;
    }

    fn hitung_statistik_kualitas(&mut self) {
        self.hires_total = self
            .playlist
            .iter()
            .filter(|t| t.quality == QualityTier::HiRes)
            .count();
        self.sq_total = self
            .playlist
            .iter()
            .filter(|t| t.quality == QualityTier::Lossless)
            .count();
    }

    fn tambah_folder(&mut self, ctx: &egui::Context, folder: PathBuf) {
        if !self.daftar_folder.contains(&folder) {
            self.daftar_folder.push(folder);
            self.simpan_config();
            self.mulai_scan_async(ctx);
        } else {
            self.status = "Folder tersebut sudah terdaftar di pustaka.".to_string();
        }
    }

    fn terapkan_sortir(&mut self) {
        let path_aktif = self
            .index_aktif
            .and_then(|i| self.playlist.get(i))
            .map(|t| t.path.clone());

        let sort_by = self.sort_by;
        let sort_asc = self.sort_asc;

        self.playlist.sort_by(|a, b| {
            let cmp = match sort_by {
                SortBy::Judul => a.judul_low.cmp(&b.judul_low),
                SortBy::Artis => a
                    .artis_low
                    .cmp(&b.artis_low)
                    .then_with(|| a.album_low.cmp(&b.album_low))
                    .then_with(|| {
                        a.track_number
                            .unwrap_or(9999)
                            .cmp(&b.track_number.unwrap_or(9999))
                    })
                    .then_with(|| a.judul_low.cmp(&b.judul_low)),
                SortBy::ArtisAlbum => a
                    .artis_low
                    .cmp(&b.artis_low)
                    .then_with(|| a.album_low.cmp(&b.album_low))
                    .then_with(|| {
                        a.track_number
                            .unwrap_or(9999)
                            .cmp(&b.track_number.unwrap_or(9999))
                    })
                    .then_with(|| a.judul_low.cmp(&b.judul_low)),
                SortBy::Album => a
                    .album_low
                    .cmp(&b.album_low)
                    .then_with(|| {
                        a.track_number
                            .unwrap_or(9999)
                            .cmp(&b.track_number.unwrap_or(9999))
                    })
                    .then_with(|| a.judul_low.cmp(&b.judul_low)),
                SortBy::BaruDitambahkan => b
                    .date_added
                    .cmp(&a.date_added)
                    .then_with(|| a.judul_low.cmp(&b.judul_low)),
                SortBy::Durasi => a.durasi.cmp(&b.durasi),
                SortBy::Kualitas => b
                    .quality
                    .cmp(&a.quality)
                    .then_with(|| b.sample_rate.unwrap_or(0).cmp(&a.sample_rate.unwrap_or(0)))
                    .then_with(|| a.judul_low.cmp(&b.judul_low)),
                SortBy::NamaFile => a.nama_file_low.cmp(&b.nama_file_low),
            };
            if sort_asc { cmp } else { cmp.reverse() }
        });

        if let Some(p) = path_aktif {
            self.index_aktif = self.playlist.iter().position(|t| t.path == p);
        }
        self.cache_dirty = true;
        self.playlist_cache_dirty = true;
    }

    fn show_notice(&mut self, msg: String, now: f64) {
        self.status = msg.clone();
        self.notice_toast = Some((msg, now + 3.2));
    }

    fn rebuild_playlist_resolution_if_needed(&mut self) {
        if !self.playlist_cache_dirty {
            return;
        }
        self.playlist_cache_dirty = false;
        let matcher = LibraryMatcher::build(&self.playlist);
        self.cached_playlist_resolved = self
            .user_playlists
            .iter()
            .map(|pl| {
                pl.entries
                    .iter()
                    .map(|e| matcher.resolve(e, &self.playlist, None))
                    .collect()
            })
            .collect();
    }

    fn add_track_to_playlist(&mut self, pl_idx: usize, track_idx: usize, now: f64) {
        let Some(track) = self.playlist.get(track_idx).cloned() else {
            return;
        };
        let Some(pl) = self.user_playlists.get_mut(pl_idx) else {
            return;
        };
        let already = pl.entries.iter().any(|e| {
            e.path == track.path
                || (!e.file_name.is_empty()
                    && e.file_name.eq_ignore_ascii_case(
                        track
                            .path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or(""),
                    ))
        });
        if already {
            let name = pl.name.clone();
            self.show_notice(
                format!("\"{}\" sudah ada di playlist \"{}\"", track.judul, name),
                now,
            );
            return;
        }
        pl.entries.push(PlaylistEntry::from_track(&track));
        let name = pl.name.clone();
        self.playlist_cache_dirty = true;
        self.simpan_config();
        self.show_notice(format!("Ditambahkan ke playlist \"{}\"", name), now);
    }

    fn import_playlist_from_path(&mut self, path: &std::path::Path, now: f64) {
        match import_playlist_file(path, &self.playlist) {
            Ok(res) => {
                let name = res.playlist.name.clone();
                let missing = res.total_in_file.saturating_sub(res.matched_count);
                self.user_playlists.push(res.playlist);
                self.selected_playlist = Some(self.user_playlists.len() - 1);
                self.tab_aktif = NavTab::Playlist;
                self.playlist_cache_dirty = true;
                self.view_transition = 0.0;
                self.simpan_config();
                let msg = if missing == 0 {
                    format!(
                        "Impor \"{}\": semua {} lagu cocok lintas-path!",
                        name, res.matched_count
                    )
                } else {
                    format!(
                        "Impor \"{}\": {}/{} lagu cocok ({} belum ditemukan di pustaka)",
                        name, res.matched_count, res.total_in_file, missing
                    )
                };
                self.show_notice(msg, now);
            }
            Err(err) => {
                self.show_notice(err, now);
            }
        }
    }

    fn render_add_to_playlist_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette, now: f64) {
        let Some(track_idx) = self.add_to_playlist_track else {
            return;
        };
        let Some(track) = self.playlist.get(track_idx).cloned() else {
            self.add_to_playlist_track = None;
            return;
        };

        let mut open = true;
        let mut add_to_pl: Option<usize> = None;
        let mut create_and_add = false;
        let acc_fill = self.accent.fill_accent(pal.mode);
        let acc_txt = self.accent.text_accent(pal.mode);

        let lang = self.language;
        egui::Window::new(tr(lang, "Tambahkan ke Playlist", "Add to Playlist"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(360.0)
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(pal.glass_modal)
                    .stroke(egui::Stroke::new(1.0_f32, pal.glass_border_strong))
                    .rounding(egui::Rounding::same(14.0)),
            )
            .show(ctx, |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&track.judul)
                            .strong()
                            .size(13.5)
                            .color(pal.text_primary),
                    )
                    .truncate(),
                );
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("{} • {}", track.artis, track.album))
                            .size(11.5)
                            .color(pal.text_secondary),
                    )
                    .truncate(),
                );
                ui.add_space(SPACE_SM);
                ui.separator();
                ui.add_space(SPACE_SM);

                ui.horizontal(|ui| {
                    let te = ui.add(
                        egui::TextEdit::singleline(&mut self.new_playlist_name)
                            .hint_text(tr(lang, "Nama playlist baru...", "New playlist name..."))
                            .desired_width(220.0),
                    );
                    if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        create_and_add = true;
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(tr(lang, "+ Buat", "+ Create"))
                                    .strong()
                                    .size(11.5)
                                    .color(pal.text_on_accent),
                            )
                            .fill(acc_fill)
                            .rounding(egui::Rounding::same(10.0)),
                        )
                        .clicked()
                    {
                        create_and_add = true;
                    }
                });

                ui.add_space(SPACE_SM);

                if self.user_playlists.is_empty() {
                    ui.label(
                        egui::RichText::new(tr(
                            lang,
                            "Belum ada playlist. Ketik nama di atas untuk membuat.",
                            "No playlists yet. Type a name above to create one.",
                        ))
                        .size(12.0)
                        .color(pal.text_muted),
                    );
                } else {
                    egui::ScrollArea::vertical()
                        .max_height(210.0)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            for (i, pl) in self.user_playlists.iter().enumerate() {
                                let resolved = self
                                    .cached_playlist_resolved
                                    .get(i)
                                    .map(|v| v.iter().any(|&opt| opt == Some(track_idx)))
                                    .unwrap_or(false);

                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), 36.0),
                                    egui::Sense::click(),
                                );
                                ui.painter().rect(
                                    rect,
                                    egui::Rounding::same(8.0),
                                    if resolved {
                                        self.accent.soft_bg(pal.mode)
                                    } else if resp.hovered() {
                                        pal.glass_card_hover
                                    } else {
                                        pal.glass_card
                                    },
                                    egui::Stroke::new(
                                        1.0_f32,
                                        if resolved {
                                            self.accent.border_tint(pal.mode)
                                        } else {
                                            pal.glass_border
                                        },
                                    ),
                                );

                                let inner = rect.shrink2(egui::vec2(10.0, 4.0));
                                let mut child = ui.new_child(
                                    egui::UiBuilder::new()
                                        .max_rect(inner)
                                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                                );
                                child.set_clip_rect(inner.intersect(ui.clip_rect()));
                                child.add(
                                    egui::Label::new(
                                        egui::RichText::new(&pl.name)
                                            .strong()
                                            .size(12.5)
                                            .color(pal.text_primary),
                                    )
                                    .truncate(),
                                );
                                child.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(if resolved {
                                                tr(lang, "✓ Sudah ada", "✓ Added").to_string()
                                            } else {
                                                format!(
                                                    "{} {}",
                                                    pl.entries.len(),
                                                    tr(lang, "lagu", "tracks")
                                                )
                                            })
                                            .size(11.0)
                                            .color(if resolved { acc_txt } else { pal.text_muted }),
                                        );
                                    },
                                );

                                if resp.clicked() {
                                    add_to_pl = Some(i);
                                }
                            }
                        });
                }
            });

        if create_and_add {
            let trimmed = self.new_playlist_name.trim().to_string();
            if !trimmed.is_empty() {
                self.user_playlists.push(UserPlaylist::new(trimmed));
                let new_idx = self.user_playlists.len() - 1;
                self.new_playlist_name.clear();
                self.add_track_to_playlist(new_idx, track_idx, now);
                open = false;
            }
        } else if let Some(pl_idx) = add_to_pl {
            self.add_track_to_playlist(pl_idx, track_idx, now);
            open = false;
        }

        if !open {
            self.add_to_playlist_track = None;
        }
    }

    fn render_playlist_tab(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        is_playing: bool,
        pal: &ThemePalette,
        now: f64,
    ) {
        let lang = self.language;
        let acc_fill = self.accent.fill_accent(pal.mode);
        let acc_txt = self.accent.text_accent(pal.mode);

        if let Some(sel) = self.selected_playlist {
            if sel >= self.user_playlists.len() {
                self.selected_playlist = None;
            }
        }

        // === SUB-VIEW S: SMART PLAYLIST DINAMIS ===
        if let Some(sp_kind) = self.smart_playlist_view {
            let sp_title = match sp_kind {
                0 => tr(lang, "🔥 Paling Sering Diputar", "🔥 Most Played"),
                1 => tr(lang, "🆕 Baru Ditambahkan", "🆕 Recently Added"),
                2 => tr(lang, "✨ Koleksi Hi-Res (24-bit+)", "✨ Hi-Res Collection (24-bit+)"),
                _ => tr(lang, "🎧 Belum Pernah Diputar", "🎧 Never Played"),
            };
            let mut sp_tracks: Vec<usize> = match sp_kind {
                0 => {
                    let mut v: Vec<(usize, u32)> = self
                        .playlist
                        .iter()
                        .enumerate()
                        .filter_map(|(i, t)| {
                            let c = self.play_counts.get(&t.path).copied().unwrap_or(0);
                            if c > 0 { Some((i, c)) } else { None }
                        })
                        .collect();
                    v.sort_by(|a, b| b.1.cmp(&a.1));
                    v.into_iter().take(100).map(|(i, _)| i).collect()
                }
                1 => {
                    let mut v: Vec<(usize, u64)> = self
                        .playlist
                        .iter()
                        .enumerate()
                        .map(|(i, t)| (i, t.date_added))
                        .collect();
                    v.sort_by(|a, b| b.1.cmp(&a.1));
                    v.into_iter().take(100).map(|(i, _)| i).collect()
                }
                2 => self
                    .playlist
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.quality == QualityTier::HiRes)
                    .map(|(i, _)| i)
                    .collect(),
                _ => self
                    .playlist
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| self.play_counts.get(&t.path).copied().unwrap_or(0) == 0)
                    .map(|(i, _)| i)
                    .collect(),
            };
            let sp_q = self.cari.trim().to_lowercase();
            if !sp_q.is_empty() {
                sp_tracks.retain(|&i| {
                    self.playlist
                        .get(i)
                        .map(|t| t.search_key.contains(&sp_q))
                        .unwrap_or(false)
                });
            }

            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 34.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = SPACE_SM;
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(tr(lang, "< Kembali", "< Back"))
                                    .size(12.0)
                                    .color(pal.text_primary),
                            )
                            .fill(pal.glass_elevated)
                            .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                            .rounding(egui::Rounding::same(14.0)),
                        )
                        .clicked()
                    {
                        self.smart_playlist_view = None;
                        self.view_transition = 0.0;
                    }
                    ui.label(
                        egui::RichText::new(sp_title)
                            .strong()
                            .size(18.0)
                            .color(pal.text_primary),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "({} {})",
                            sp_tracks.len(),
                            tr(lang, "lagu", "tracks")
                        ))
                        .size(12.0)
                        .color(pal.text_muted),
                    );
                    if !sp_tracks.is_empty() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = SPACE_SM;
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(tr(lang, "Acak Semua", "Shuffle All"))
                                            .strong()
                                            .size(12.0)
                                            .color(pal.text_on_accent),
                                    )
                                    .fill(acc_fill)
                                    .rounding(egui::Rounding::same(15.0)),
                                )
                                .clicked()
                            {
                                self.shuffle = true;
                                let pick = sp_tracks[fastrand::usize(0..sp_tracks.len())];
                                self.putar_dengan_konteks(ctx, pick, sp_tracks.clone());
                                self.simpan_config();
                            }
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(tr(lang, "Putar Semua", "Play All"))
                                            .size(12.0)
                                            .color(pal.text_primary),
                                    )
                                    .fill(pal.glass_elevated)
                                    .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                    .rounding(egui::Rounding::same(15.0)),
                                )
                                .clicked()
                            {
                                self.shuffle = false;
                                self.putar_dengan_konteks(ctx, sp_tracks[0], sp_tracks.clone());
                                self.simpan_config();
                            }
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(tr(
                                            lang,
                                            "🏷 Edit Tag Massal",
                                            "🏷 Batch Edit Tags",
                                        ))
                                        .size(11.5)
                                        .color(acc_txt),
                                    )
                                    .fill(self.accent.soft_bg(pal.mode))
                                    .stroke(egui::Stroke::new(
                                        1.0_f32,
                                        self.accent.border_tint(pal.mode),
                                    ))
                                    .rounding(egui::Rounding::same(14.0)),
                                )
                                .clicked()
                            {
                                self.open_batch_tag_editor(sp_tracks.clone());
                            }
                        });
                    }
                },
            );
            ui.add_space(SPACE_SM);

            if sp_tracks.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        egui::RichText::new(tr(
                            lang,
                            "Belum ada lagu di Smart Playlist ini.",
                            "No tracks in this Smart Playlist yet.",
                        ))
                        .size(13.0)
                        .color(pal.text_secondary),
                    );
                });
                return;
            }
            let mode = if self.list_view_mode == ListViewMode::DetailList {
                ListViewMode::CoverList
            } else {
                self.list_view_mode
            };
            let act = render_library_tracks(
                ui,
                mode,
                self.view_zoom_visual,
                &sp_tracks,
                &self.playlist,
                self.index_aktif,
                is_playing,
                &self.favorites,
                &mut self.thumb_cache,
                self.accent,
                pal,
                now,
                lang,
            );
            if let Some(path) = act.toggle_fav {
                self.toggle_favorite_path(path);
            }
            if let Some(ti) = act.add_to_playlist {
                self.add_to_playlist_track = Some(ti);
            }
            if let Some(ti) = act.play_next {
                self.queue_play_next(ti, now);
            }
            if let Some(ti) = act.add_to_queue {
                self.queue_append_track(ti, now);
            }
            if let Some(p) = act.open_in_explorer {
                self.open_track_in_explorer(&p, now);
            }
            if let Some(ti) = act.edit_tags {
                self.open_tag_editor(ti);
            }
            if let Some(idx) = act.play_track {
                self.putar_dengan_konteks(ctx, idx, sp_tracks);
            }
            return;
        }

        // === SUB-VIEW A: DAFTAR SEMUA PLAYLIST ===
        if self.selected_playlist.is_none() {
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 34.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = SPACE_SM;
                    ui.label(
                        egui::RichText::new(tr(lang, "Playlist Saya", "My Playlists"))
                            .strong()
                            .size(19.0)
                            .color(pal.text_primary),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "({} {})",
                            self.user_playlists.len(),
                            tr(lang, "playlist", "playlists")
                        ))
                        .size(12.0)
                        .color(pal.text_muted),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = SPACE_SM;

                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(tr(
                                        lang,
                                        "Impor (.m3u8 / .json)",
                                        "Import (.m3u8 / .json)",
                                    ))
                                    .size(12.0)
                                    .color(pal.text_primary),
                                )
                                .fill(pal.glass_elevated)
                                .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                .rounding(egui::Rounding::same(15.0)),
                            )
                            .on_hover_text(tr(
                                lang,
                                "Impor playlist .m3u8, .m3u, atau .json meskipun path penyimpanan berbeda",
                                "Import .m3u8, .m3u, or .json playlists even across different storage paths",
                            ))
                            .clicked()
                        {
                            if let Some(file) = FileDialog::new()
                                .set_title(tr(
                                    lang,
                                    "Impor Playlist (.m3u8 / .m3u / .json)",
                                    "Import Playlist (.m3u8 / .m3u / .json)",
                                ))
                                .add_filter("Playlist", &["m3u8", "m3u", "json"])
                                .pick_file()
                            {
                                self.import_playlist_from_path(&file, now);
                            }
                        }

                        let mut do_create = false;
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(tr(lang, "+ Buat", "+ Create"))
                                        .strong()
                                        .size(12.0)
                                        .color(pal.text_on_accent),
                                )
                                .fill(acc_fill)
                                .rounding(egui::Rounding::same(15.0)),
                            )
                            .clicked()
                        {
                            do_create = true;
                        }

                        egui::Frame::none()
                            .fill(pal.glass_pill)
                            .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                            .rounding(egui::Rounding::same(15.0))
                            .inner_margin(egui::Margin::symmetric(12.0, 4.0))
                            .show(ui, |ui| {
                                let te = ui.add(
                                    egui::TextEdit::singleline(&mut self.new_playlist_name)
                                        .frame(false)
                                        .hint_text(tr(
                                            lang,
                                            "Nama playlist baru...",
                                            "New playlist name...",
                                        ))
                                        .desired_width(160.0),
                                );
                                if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                    do_create = true;
                                }
                            });

                        if do_create {
                            let name = self.new_playlist_name.trim().to_string();
                            if !name.is_empty() {
                                self.user_playlists.push(UserPlaylist::new(name.clone()));
                                self.new_playlist_name.clear();
                                self.playlist_cache_dirty = true;
                                self.simpan_config();
                                self.show_notice(
                                    format!(
                                        "{} \"{}\"",
                                        tr(lang, "Playlist dibuat:", "Playlist created:"),
                                        name
                                    ),
                                    now,
                                );
                            }
                        }
                    });
                },
            );

            ui.add_space(SPACE_SM);

            // === SMART PLAYLISTS (ATURAN OTOMATIS) ===
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(SPACE_SM, 4.0);
                ui.label(
                    egui::RichText::new("SMART:")
                        .strong()
                        .size(10.5)
                        .color(pal.text_muted),
                );
                for (id, lbl) in [
                    (0u8, tr(lang, "🔥 Paling Sering Diputar", "🔥 Most Played")),
                    (1u8, tr(lang, "🆕 Baru Ditambahkan", "🆕 Recently Added")),
                    (2u8, tr(lang, "✨ Hi-Res 24-bit+", "✨ Hi-Res 24-bit+")),
                    (3u8, tr(lang, "🎧 Belum Diputar", "🎧 Never Played")),
                ] {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(lbl)
                                    .size(11.5)
                                    .strong()
                                    .color(pal.text_primary),
                            )
                            .fill(pal.glass_card)
                            .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                            .rounding(egui::Rounding::same(13.0)),
                        )
                        .clicked()
                    {
                        self.smart_playlist_view = Some(id);
                        self.view_transition = 0.0;
                    }
                }
            });
            ui.add_space(SPACE_SM);

            // === TOOLBAR PENCARIAN & PENGURUTAN PLAYLIST (KUSTOM / A-Z / BARU DIBUAT / JUMLAH LAGU) ===
            let acc_soft = self.accent.soft_bg(pal.mode);
            let acc_border = self.accent.border_tint(pal.mode);
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 32.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = SPACE_SM;

                    // Pencarian instan playlist
                    egui::Frame::none()
                        .fill(pal.glass_pill)
                        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                        .rounding(egui::Rounding::same(14.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 3.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                let te = ui.add(
                                    egui::TextEdit::singleline(&mut self.playlist_search)
                                        .frame(false)
                                        .hint_text(tr(
                                            lang,
                                            "Cari playlist...",
                                            "Search playlists...",
                                        ))
                                        .desired_width(148.0),
                                );
                                if self.focus_search_next {
                                    te.request_focus();
                                    self.focus_search_next = false;
                                }
                                if !self.playlist_search.is_empty()
                                    && ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("×")
                                                    .size(12.0)
                                                    .color(pal.text_muted),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                {
                                    self.playlist_search.clear();
                                }
                            });
                        });

                    // Pilihan mode pengurutan di kanan
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;

                        if self.playlist_sort_by != PlaylistSortBy::Custom {
                            let dir_lbl = match (self.playlist_sort_by, self.playlist_sort_asc) {
                                (PlaylistSortBy::Name, true) => "↑ A–Z",
                                (PlaylistSortBy::Name, false) => "↓ Z–A",
                                (PlaylistSortBy::CreatedAt, false) => {
                                    tr(lang, "↓ Terbaru", "↓ Newest")
                                }
                                (PlaylistSortBy::CreatedAt, true) => {
                                    tr(lang, "↑ Terlama", "↑ Oldest")
                                }
                                (PlaylistSortBy::TrackCount, false) => {
                                    tr(lang, "↓ Terbanyak", "↓ Most Tracks")
                                }
                                (PlaylistSortBy::TrackCount, true) => {
                                    tr(lang, "↑ Tersedikit", "↑ Fewest Tracks")
                                }
                                _ => "↑",
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(dir_lbl)
                                            .strong()
                                            .size(11.0)
                                            .color(acc_txt),
                                    )
                                    .fill(acc_soft)
                                    .stroke(egui::Stroke::new(1.0_f32, acc_border))
                                    .rounding(egui::Rounding::same(12.0)),
                                )
                                .on_hover_text(tr(
                                    lang,
                                    "Balik arah pengurutan",
                                    "Reverse sort direction",
                                ))
                                .clicked()
                            {
                                self.playlist_sort_asc = !self.playlist_sort_asc;
                                self.simpan_config();
                            }
                        }

                        for &mode in PlaylistSortBy::ALL.iter().rev() {
                            let active = self.playlist_sort_by == mode;
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(mode.label_lang(lang))
                                            .size(11.0)
                                            .strong()
                                            .color(if active {
                                                acc_txt
                                            } else {
                                                pal.text_secondary
                                            }),
                                    )
                                    .fill(if active { acc_soft } else { pal.glass_card })
                                    .stroke(egui::Stroke::new(
                                        1.0_f32,
                                        if active { acc_border } else { pal.glass_border },
                                    ))
                                    .rounding(egui::Rounding::same(12.0)),
                                )
                                .clicked()
                            {
                                if self.playlist_sort_by == mode {
                                    if mode != PlaylistSortBy::Custom {
                                        self.playlist_sort_asc = !self.playlist_sort_asc;
                                    }
                                } else {
                                    self.playlist_sort_by = mode;
                                    self.playlist_sort_asc = matches!(
                                        mode,
                                        PlaylistSortBy::Name | PlaylistSortBy::Custom
                                    );
                                }
                                self.simpan_config();
                            }
                        }

                        ui.label(
                            egui::RichText::new(tr(lang, "Urutkan:", "Sort:"))
                                .size(11.0)
                                .color(pal.text_muted),
                        );
                    });
                },
            );

            ui.add_space(SPACE_MD);

            if self.user_playlists.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new(tr(lang, "Belum Ada Playlist", "No Playlists Yet"))
                                .strong()
                                .size(18.0)
                                .color(pal.text_primary),
                        );
                        ui.add_space(SPACE_XS);
                        ui.label(
                            egui::RichText::new(tr(
                                lang,
                                "Buat playlist baru di atas, klik '+' pada lagu mana saja,\natau impor file .m3u8 / .json (atau Drag & Drop langsung ke jendela).",
                                "Create a new playlist above, click '+' on any track,\nor import a .m3u8 / .json file (or Drag & Drop into this window).",
                            ))
                            .size(13.0)
                            .color(pal.text_secondary),
                        );
                    });
                });
                return;
            }

            // Susun urutan indeks playlist sesuai pencarian, status Pin, dan mode sortir aktif
            let query = self.playlist_search.trim().to_lowercase();
            let mut visible_indices: Vec<usize> = (0..self.user_playlists.len())
                .filter(|&i| {
                    query.is_empty() || self.user_playlists[i].name.to_lowercase().contains(&query)
                })
                .collect();

            let sort_mode = self.playlist_sort_by;
            let sort_asc = self.playlist_sort_asc;
            visible_indices.sort_by(|&a, &b| {
                let pa = &self.user_playlists[a];
                let pb = &self.user_playlists[b];
                // Playlist yang disematkan (Pin ★) selalu di urutan paling depan
                let pin_ord = pb.pinned.cmp(&pa.pinned);
                if pin_ord != std::cmp::Ordering::Equal {
                    return pin_ord;
                }
                let ord = match sort_mode {
                    PlaylistSortBy::Custom => a.cmp(&b),
                    PlaylistSortBy::Name => pa
                        .name
                        .to_lowercase()
                        .cmp(&pb.name.to_lowercase())
                        .then_with(|| a.cmp(&b)),
                    PlaylistSortBy::CreatedAt => pa
                        .created_at
                        .cmp(&pb.created_at)
                        .then_with(|| a.cmp(&b)),
                    PlaylistSortBy::TrackCount => pa
                        .entries
                        .len()
                        .cmp(&pb.entries.len())
                        .then_with(|| pa.name.to_lowercase().cmp(&pb.name.to_lowercase())),
                };
                if sort_mode == PlaylistSortBy::Custom || sort_asc {
                    ord
                } else {
                    ord.reverse()
                }
            });

            if visible_indices.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "{} \"{}\"",
                            tr(
                                lang,
                                "Tidak ada playlist yang cocok dengan",
                                "No playlists matching",
                            ),
                            self.playlist_search.trim()
                        ))
                        .size(13.5)
                        .color(pal.text_secondary),
                    );
                });
                return;
            }

            let can_custom_reorder =
                self.playlist_sort_by == PlaylistSortBy::Custom && query.is_empty();

            let gap = SPACE_MD;
            let avail_w = (ui.available_width() - 14.0).max(200.0);
            let min_card_w = 196.0;
            let cols = ((avail_w + gap) / (min_card_w + gap)).floor().max(1.0) as usize;
            let card_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32)
                .floor()
                .max(150.0);
            let card_h = card_w + 64.0;

            let mut open_idx: Option<usize> = None;
            let mut delete_idx: Option<usize> = None;
            let mut quick_play_idx: Option<usize> = None;
            let mut toggle_pin_idx: Option<usize> = None;
            let mut reorder_swap: Option<(usize, usize)> = None;
            let total_rows = visible_indices.len().div_ceil(cols);

            ui.spacing_mut().item_spacing.y = gap;
            egui::ScrollArea::vertical()
                .id_salt("ramp_playlists_grid_scroll")
                .auto_shrink([false, false])
                .show_rows(ui, card_h, total_rows, |ui, row_range| {
                    ui.spacing_mut().item_spacing.y = gap;
                    for r_i in row_range {
                        let start = r_i * cols;
                        let end = (start + cols).min(visible_indices.len());
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for vis_pos in start..end {
                                let pl_idx = visible_indices[vis_pos];
                                let pl = &self.user_playlists[pl_idx];
                                let is_pinned = pl.pinned;
                                let resolved_slice = self
                                    .cached_playlist_resolved
                                    .get(pl_idx)
                                    .map(|v| v.as_slice())
                                    .unwrap_or(&[]);

                                let mut matched = 0usize;
                                let mut total_secs: u64 = 0;
                                let mut mosaic_paths: [Option<&PathBuf>; 4] = [None; 4];
                                let mut mosaic_albums: [&str; 4] = [""; 4];
                                let mut mosaic_len = 0usize;
                                let mut first_track_path: Option<PathBuf> = None;

                                for (ei, &opt) in resolved_slice.iter().enumerate() {
                                    if let Some(ti) = opt {
                                        matched += 1;
                                        if let Some(t) = self.playlist.get(ti) {
                                            total_secs += t.durasi.as_secs();
                                            if first_track_path.is_none() {
                                                first_track_path = Some(t.path.clone());
                                            }
                                            if mosaic_len < 4 && ei < 24 {
                                                let alb_key: &str = if t.album_low.is_empty() {
                                                    t.judul_low.as_str()
                                                } else {
                                                    t.album_low.as_str()
                                                };
                                                let mut dup = false;
                                                for k in 0..mosaic_len {
                                                    if mosaic_albums[k] == alb_key {
                                                        dup = true;
                                                        break;
                                                    }
                                                }
                                                if !dup {
                                                    mosaic_albums[mosaic_len] = alb_key;
                                                    mosaic_paths[mosaic_len] = Some(&t.path);
                                                    mosaic_len += 1;
                                                }
                                            }
                                        }
                                    } else if let Some(ent) = pl.entries.get(ei) {
                                        total_secs += ent.durasi_secs;
                                    }
                                }
                                let mosaic_owned: [Option<PathBuf>; 4] = [
                                    mosaic_paths[0].cloned(),
                                    mosaic_paths[1].cloned(),
                                    mosaic_paths[2].cloned(),
                                    mosaic_paths[3].cloned(),
                                ];

                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(card_w, card_h),
                                    egui::Sense::click(),
                                );
                                let hovered = resp.hovered()
                                    || ui
                                        .input(|i| i.pointer.hover_pos())
                                        .map(|p| rect.contains(p))
                                        .unwrap_or(false);
                                ui.painter().rect(
                                    rect,
                                    egui::Rounding::same(12.0),
                                    if hovered {
                                        pal.glass_card_hover
                                    } else {
                                        pal.glass_card
                                    },
                                    egui::Stroke::new(
                                        1.0_f32,
                                        if hovered {
                                            self.accent.border_tint(pal.mode)
                                        } else if is_pinned {
                                            pal.hires_gold.linear_multiply(0.45)
                                        } else {
                                            pal.glass_border
                                        },
                                    ),
                                );
                                paint_glass_specular_top(ui.painter(), rect, 12.0, pal);

                                let art_size = card_w - 20.0;
                                let art_rect = egui::Rect::from_min_size(
                                    rect.min + egui::vec2(10.0, 10.0),
                                    egui::vec2(art_size, art_size),
                                );

                                // Render 2x2 Mosaic Cover (jika >= 4 album berbeda) atau Single Cover
                                if mosaic_len >= 4 {
                                    let q_gap = 2.0_f32;
                                    let q_sz = (art_size - q_gap) * 0.5;
                                    let quads = [
                                        egui::Rect::from_min_size(
                                            art_rect.min,
                                            egui::vec2(q_sz, q_sz),
                                        ),
                                        egui::Rect::from_min_size(
                                            art_rect.min + egui::vec2(q_sz + q_gap, 0.0),
                                            egui::vec2(q_sz, q_sz),
                                        ),
                                        egui::Rect::from_min_size(
                                            art_rect.min + egui::vec2(0.0, q_sz + q_gap),
                                            egui::vec2(q_sz, q_sz),
                                        ),
                                        egui::Rect::from_min_size(
                                            art_rect.min + egui::vec2(q_sz + q_gap, q_sz + q_gap),
                                            egui::vec2(q_sz, q_sz),
                                        ),
                                    ];
                                    for (qi, qr) in quads.iter().enumerate() {
                                        if let Some(ref mp) = mosaic_owned[qi] {
                                            if let Some(tex) = self.thumb_cache.get_or_request(mp) {
                                                paint_cover_in_rect(ui, *qr, tex, 4.0);
                                            } else {
                                                paint_empty_cover_placeholder(
                                                    ui.painter(),
                                                    *qr,
                                                    false,
                                                    self.accent,
                                                    pal,
                                                    4.0,
                                                );
                                            }
                                        }
                                    }
                                    ui.painter().rect_stroke(
                                        art_rect,
                                        egui::Rounding::same(9.0),
                                        egui::Stroke::new(1.0_f32, pal.glass_divider),
                                    );
                                } else if let Some(tp) = first_track_path {
                                    if let Some(tex) = self.thumb_cache.get_or_request(&tp) {
                                        paint_cover_in_rect(ui, art_rect, tex, 9.0);
                                        ui.painter().rect_stroke(
                                            art_rect,
                                            egui::Rounding::same(9.0),
                                            egui::Stroke::new(1.0_f32, pal.glass_divider),
                                        );
                                    } else {
                                        paint_empty_cover_placeholder(
                                            ui.painter(),
                                            art_rect,
                                            false,
                                            self.accent,
                                            pal,
                                            9.0,
                                        );
                                    }
                                } else {
                                    paint_empty_cover_placeholder(
                                        ui.painter(),
                                        art_rect,
                                        false,
                                        self.accent,
                                        pal,
                                        9.0,
                                    );
                                }

                                // === OVERLAY AKSI CEPAT DI ATAS COVER ===
                                let mut overlay_clicked = false;

                                // Pin ★ (selalu tampil jika pinned, atau saat hover)
                                if is_pinned || hovered {
                                    let pin_rect = egui::Rect::from_min_size(
                                        egui::pos2(art_rect.right() - 28.0, art_rect.top() + 6.0),
                                        egui::vec2(22.0, 22.0),
                                    );
                                    let pin_resp = ui.interact(
                                        pin_rect,
                                        ui.id().with(("pl_pin", pl_idx)),
                                        egui::Sense::click(),
                                    );
                                    ui.painter().rect(
                                        pin_rect,
                                        egui::Rounding::same(11.0),
                                        if is_pinned {
                                            egui::Color32::from_rgba_unmultiplied(16, 20, 30, 215)
                                        } else {
                                            egui::Color32::from_rgba_unmultiplied(12, 16, 26, 175)
                                        },
                                        egui::Stroke::new(
                                            1.0_f32,
                                            if is_pinned {
                                                pal.hires_gold
                                            } else {
                                                pal.glass_border_strong
                                            },
                                        ),
                                    );
                                    ui.painter().text(
                                        pin_rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        if is_pinned { "★" } else { "☆" },
                                        egui::FontId::proportional(12.0),
                                        if is_pinned {
                                            pal.hires_gold
                                        } else {
                                            egui::Color32::WHITE
                                        },
                                    );
                                    if pin_resp
                                        .on_hover_text(if is_pinned {
                                            tr(
                                                lang,
                                                "Lepas sematan playlist",
                                                "Unpin playlist",
                                            )
                                        } else {
                                            tr(
                                                lang,
                                                "Sematkan playlist di urutan paling depan",
                                                "Pin playlist to top",
                                            )
                                        })
                                        .clicked()
                                    {
                                        toggle_pin_idx = Some(pl_idx);
                                        overlay_clicked = true;
                                    }
                                }

                                // Tombol Geser Urutan Kustom (‹ / ›) saat mode Urutan Kustom & hover
                                if can_custom_reorder && hovered {
                                    let can_left = vis_pos > 0
                                        && self.user_playlists[visible_indices[vis_pos - 1]].pinned
                                            == is_pinned;
                                    let can_right = vis_pos + 1 < visible_indices.len()
                                        && self.user_playlists[visible_indices[vis_pos + 1]].pinned
                                            == is_pinned;

                                    if can_left {
                                        let lr = egui::Rect::from_min_size(
                                            egui::pos2(
                                                art_rect.left() + 6.0,
                                                art_rect.top() + 6.0,
                                            ),
                                            egui::vec2(22.0, 22.0),
                                        );
                                        let l_resp = ui.interact(
                                            lr,
                                            ui.id().with(("pl_left", pl_idx)),
                                            egui::Sense::click(),
                                        );
                                        ui.painter().rect(
                                            lr,
                                            egui::Rounding::same(11.0),
                                            egui::Color32::from_rgba_unmultiplied(12, 16, 26, 195),
                                            egui::Stroke::new(1.0_f32, pal.glass_border_strong),
                                        );
                                        ui.painter().text(
                                            lr.center(),
                                            egui::Align2::CENTER_CENTER,
                                            "‹",
                                            egui::FontId::proportional(14.0),
                                            egui::Color32::WHITE,
                                        );
                                        if l_resp
                                            .on_hover_text(tr(
                                                lang,
                                                "Geser playlist ke kiri (Urutan Kustom)",
                                                "Move playlist left (Custom Order)",
                                            ))
                                            .clicked()
                                        {
                                            reorder_swap =
                                                Some((pl_idx, visible_indices[vis_pos - 1]));
                                            overlay_clicked = true;
                                        }
                                    }

                                    if can_right {
                                        let rr = egui::Rect::from_min_size(
                                            egui::pos2(
                                                art_rect.left() + if can_left { 32.0 } else { 6.0 },
                                                art_rect.top() + 6.0,
                                            ),
                                            egui::vec2(22.0, 22.0),
                                        );
                                        let r_resp = ui.interact(
                                            rr,
                                            ui.id().with(("pl_right", pl_idx)),
                                            egui::Sense::click(),
                                        );
                                        ui.painter().rect(
                                            rr,
                                            egui::Rounding::same(11.0),
                                            egui::Color32::from_rgba_unmultiplied(12, 16, 26, 195),
                                            egui::Stroke::new(1.0_f32, pal.glass_border_strong),
                                        );
                                        ui.painter().text(
                                            rr.center(),
                                            egui::Align2::CENTER_CENTER,
                                            "›",
                                            egui::FontId::proportional(14.0),
                                            egui::Color32::WHITE,
                                        );
                                        if r_resp
                                            .on_hover_text(tr(
                                                lang,
                                                "Geser playlist ke kanan (Urutan Kustom)",
                                                "Move playlist right (Custom Order)",
                                            ))
                                            .clicked()
                                        {
                                            reorder_swap =
                                                Some((pl_idx, visible_indices[vis_pos + 1]));
                                            overlay_clicked = true;
                                        }
                                    }
                                }

                                // Tombol Quick Play ▶ di kanan bawah cover saat hover
                                if hovered && matched > 0 {
                                    let play_r = egui::Rect::from_min_size(
                                        egui::pos2(
                                            art_rect.right() - 40.0,
                                            art_rect.bottom() - 40.0,
                                        ),
                                        egui::vec2(32.0, 32.0),
                                    );
                                    let p_resp = ui.interact(
                                        play_r,
                                        ui.id().with(("pl_play", pl_idx)),
                                        egui::Sense::click(),
                                    );
                                    let c = play_r.center();
                                    ui.painter().circle_filled(
                                        c + egui::vec2(0.0, 2.0),
                                        16.0,
                                        egui::Color32::from_black_alpha(110),
                                    );
                                    ui.painter().circle_filled(
                                        c,
                                        if p_resp.hovered() { 16.5 } else { 15.5 },
                                        acc_fill,
                                    );
                                    let tri = vec![
                                        egui::pos2(c.x - 4.0, c.y - 6.0),
                                        egui::pos2(c.x + 6.5, c.y),
                                        egui::pos2(c.x - 4.0, c.y + 6.0),
                                    ];
                                    ui.painter().add(egui::Shape::convex_polygon(
                                        tri,
                                        pal.text_on_accent,
                                        egui::Stroke::NONE,
                                    ));
                                    if p_resp
                                        .on_hover_text(tr(
                                            lang,
                                            "Putar langsung playlist ini",
                                            "Play this playlist",
                                        ))
                                        .clicked()
                                    {
                                        quick_play_idx = Some(pl_idx);
                                        overlay_clicked = true;
                                    }
                                }

                                let mut del_clicked = false;
                                let text_area = egui::Rect::from_min_max(
                                    egui::pos2(rect.left() + 10.0, art_rect.bottom() + 8.0),
                                    rect.max - egui::vec2(10.0, 8.0),
                                );
                                let mut child = ui.new_child(
                                    egui::UiBuilder::new()
                                        .max_rect(text_area)
                                        .layout(egui::Layout::top_down(egui::Align::LEFT)),
                                );
                                child.set_clip_rect(text_area.intersect(ui.clip_rect()));
                                child.spacing_mut().item_spacing.y = 3.0;

                                child.horizontal(|ui| {
                                    let name_w = (text_area.width() - 28.0).max(60.0);
                                    ui.allocate_ui(egui::vec2(name_w, 18.0), |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&pl.name)
                                                    .strong()
                                                    .size(13.5)
                                                    .color(pal.text_primary),
                                            )
                                            .truncate(),
                                        );
                                    });
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("×")
                                                    .size(13.0)
                                                    .color(pal.text_muted),
                                            )
                                            .frame(false),
                                        )
                                        .on_hover_text(tr(
                                            lang,
                                            "Hapus Playlist",
                                            "Delete Playlist",
                                        ))
                                        .clicked()
                                    {
                                        del_clicked = true;
                                    }
                                });

                                let total_e = pl.entries.len();
                                let dur_tag = if total_secs > 0 {
                                    format!(" • {}", format_total_duration_short(total_secs, lang))
                                } else {
                                    String::new()
                                };
                                let sub = if matched == total_e {
                                    format!(
                                        "{} {}{}",
                                        total_e,
                                        tr(lang, "lagu", "tracks"),
                                        dur_tag
                                    )
                                } else {
                                    format!(
                                        "{}/{} {}{}",
                                        matched,
                                        total_e,
                                        tr(lang, "cocok", "matched"),
                                        dur_tag
                                    )
                                };
                                child.add(
                                    egui::Label::new(
                                        egui::RichText::new(sub).size(11.0).color(if hovered {
                                            acc_txt
                                        } else {
                                            pal.text_secondary
                                        }),
                                    )
                                    .truncate(),
                                );

                                resp.context_menu(|ui| {
                                    ui.set_min_width(172.0);
                                    if matched > 0 {
                                        if ui
                                            .button(tr(
                                                lang,
                                                "▶  Putar Playlist",
                                                "▶  Play Playlist",
                                            ))
                                            .clicked()
                                        {
                                            quick_play_idx = Some(pl_idx);
                                            ui.close_menu();
                                        }
                                        ui.separator();
                                    }
                                    if ui
                                        .button(if is_pinned {
                                            tr(lang, "☆  Lepas Sematan", "☆  Unpin")
                                        } else {
                                            tr(lang, "★  Sematkan di Atas", "★  Pin to Top")
                                        })
                                        .clicked()
                                    {
                                        toggle_pin_idx = Some(pl_idx);
                                        ui.close_menu();
                                    }
                                    ui.separator();
                                    if ui
                                        .button(
                                            egui::RichText::new(tr(
                                                lang,
                                                "🗑  Hapus Playlist",
                                                "🗑  Delete Playlist",
                                            ))
                                            .color(pal.danger_red),
                                        )
                                        .clicked()
                                    {
                                        delete_idx = Some(pl_idx);
                                        ui.close_menu();
                                    }
                                });

                                if del_clicked {
                                    delete_idx = Some(pl_idx);
                                } else if !overlay_clicked && resp.clicked() {
                                    open_idx = Some(pl_idx);
                                }
                            }
                        });
                    }
                });

            if let Some((a, b)) = reorder_swap {
                if a < self.user_playlists.len() && b < self.user_playlists.len() {
                    self.user_playlists.swap(a, b);
                    self.playlist_cache_dirty = true;
                    self.simpan_config();
                }
            } else if let Some(pi) = toggle_pin_idx {
                if let Some(pl) = self.user_playlists.get_mut(pi) {
                    pl.pinned = !pl.pinned;
                    let msg = if pl.pinned {
                        format!(
                            "{} \"{}\" ★",
                            tr(lang, "Playlist disematkan:", "Pinned playlist:"),
                            pl.name
                        )
                    } else {
                        format!(
                            "{} \"{}\"",
                            tr(lang, "Sematan dilepas:", "Unpinned playlist:"),
                            pl.name
                        )
                    };
                    self.simpan_config();
                    self.show_notice(msg, now);
                }
            } else if let Some(qp) = quick_play_idx {
                let playable: Vec<usize> = self
                    .cached_playlist_resolved
                    .get(qp)
                    .map(|v| v.iter().filter_map(|&o| o).collect())
                    .unwrap_or_default();
                if !playable.is_empty() {
                    let first = if self.shuffle {
                        playable[fastrand::usize(0..playable.len())]
                    } else {
                        playable[0]
                    };
                    self.putar_dengan_konteks(ctx, first, playable);
                    self.playing_source_tab = Some(NavTab::Playlist);
                    self.playing_source_playlist = Some(qp);
                    self.playing_source_group = None;
                }
            } else if let Some(di) = delete_idx {
                let removed = self.user_playlists.remove(di);
                self.playlist_cache_dirty = true;
                self.simpan_config();
                self.show_notice(
                    format!(
                        "{} \"{}\"",
                        tr(lang, "Playlist dihapus:", "Deleted playlist:"),
                        removed.name
                    ),
                    now,
                );
            } else if let Some(oi) = open_idx {
                self.selected_playlist = Some(oi);
                self.pl_track_order_label = "Urutan Kustom";
                self.pl_drag_src = None;
                self.renaming_playlist = false;
                self.view_transition = 0.0;
            }
            return;
        }

        // === SUB-VIEW B: DETAIL PLAYLIST TERBUKA ===
        let pl_idx = self.selected_playlist.unwrap();
        let resolved_vec: Vec<Option<usize>> = self
            .cached_playlist_resolved
            .get(pl_idx)
            .cloned()
            .unwrap_or_default();
        let playable_indices: Vec<usize> = resolved_vec.iter().filter_map(|&o| o).collect();
        let total_entries = self.user_playlists[pl_idx].entries.len();
        let missing_count = total_entries.saturating_sub(playable_indices.len());
        let pl_name_clone = self.user_playlists[pl_idx].name.clone();

        let mut go_back = false;
        let mut delete_this_pl = false;
        let mut do_export_m3u8 = false;
        let mut do_export_json = false;
        let mut do_rematch = false;
        let mut sort_entries_action: Option<&'static str> = None;

        let total_pl_secs: u64 = playable_indices
            .iter()
            .filter_map(|&ti| self.playlist.get(ti))
            .map(|t| t.durasi.as_secs())
            .sum();

        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 34.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = SPACE_SM;
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(tr(lang, "< Kembali", "< Back"))
                                .size(12.0)
                                .color(pal.text_primary),
                        )
                        .fill(pal.glass_elevated)
                        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                        .rounding(egui::Rounding::same(14.0)),
                    )
                    .clicked()
                {
                    go_back = true;
                }

                if self.renaming_playlist {
                    let te = ui.add(
                        egui::TextEdit::singleline(&mut self.rename_buffer).desired_width(200.0),
                    );
                    let enter = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if enter
                        || ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(tr(lang, "Simpan", "Save"))
                                        .size(11.5)
                                        .strong()
                                        .color(pal.text_on_accent),
                                )
                                .fill(acc_fill)
                                .rounding(egui::Rounding::same(12.0)),
                            )
                            .clicked()
                    {
                        let n = self.rename_buffer.trim().to_string();
                        if !n.is_empty() {
                            self.user_playlists[pl_idx].name = n;
                            self.simpan_config();
                        }
                        self.renaming_playlist = false;
                    }
                } else {
                    ui.label(
                        egui::RichText::new(&pl_name_clone)
                            .strong()
                            .size(18.5)
                            .color(pal.text_primary),
                    );
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(tr(lang, "Ubah Nama", "Rename"))
                                    .size(10.5)
                                    .color(pal.text_secondary),
                            )
                            .fill(pal.glass_elevated)
                            .rounding(egui::Rounding::same(10.0)),
                        )
                        .clicked()
                    {
                        self.rename_buffer = pl_name_clone.clone();
                        self.renaming_playlist = true;
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = SPACE_SM;
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(tr(lang, "Hapus", "Delete"))
                                    .size(11.5)
                                    .color(pal.danger_red),
                            )
                            .fill(pal.glass_elevated)
                            .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                            .rounding(egui::Rounding::same(14.0)),
                        )
                        .clicked()
                    {
                        delete_this_pl = true;
                    }

                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(tr(lang, "Ekspor .JSON", "Export .JSON"))
                                    .size(11.5)
                                    .color(pal.text_primary),
                            )
                            .fill(pal.glass_elevated)
                            .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                            .rounding(egui::Rounding::same(14.0)),
                        )
                        .on_hover_text(tr(
                            lang,
                            "Ekspor format portabel RAMP (.json) lengkap dengan metadata",
                            "Export portable RAMP (.json) format with full metadata",
                        ))
                        .clicked()
                    {
                        do_export_json = true;
                    }

                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(tr(lang, "Ekspor .M3U8", "Export .M3U8"))
                                    .size(11.5)
                                    .color(acc_txt),
                            )
                            .fill(self.accent.soft_bg(pal.mode))
                            .stroke(egui::Stroke::new(
                                1.0_f32,
                                self.accent.border_tint(pal.mode),
                            ))
                            .rounding(egui::Rounding::same(14.0)),
                        )
                        .on_hover_text(tr(
                            lang,
                            "Ekspor format universal .m3u8 (VLC, Foobar2000, Android, PC)",
                            "Export universal .m3u8 format (VLC, Foobar2000, Android, PC)",
                        ))
                        .clicked()
                    {
                        do_export_m3u8 = true;
                    }

                    if !playable_indices.is_empty()
                        && ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(tr(
                                        lang,
                                        "🏷 Tag Massal",
                                        "🏷 Batch Tags",
                                    ))
                                    .size(11.5)
                                    .color(pal.text_primary),
                                )
                                .fill(pal.glass_elevated)
                                .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                .rounding(egui::Rounding::same(14.0)),
                            )
                            .clicked()
                    {
                        self.open_batch_tag_editor(playable_indices.clone());
                    }
                });
            },
        );

        ui.add_space(SPACE_SM);

        // === TOOLBAR PENCARIAN & ZOOM TAMPILAN (KONSISTEN DENGAN SEMUA LAGU / FAVORIT) ===
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 34.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = SPACE_SM;
                let search_box_w = (ui.available_width() - 144.0).max(140.0);
                egui::Frame::none()
                    .fill(pal.glass_pill)
                    .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                    .rounding(egui::Rounding::same(17.0))
                    .inner_margin(egui::Margin::symmetric(14.0, 6.0))
                    .show(ui, |ui| {
                        ui.allocate_ui(egui::vec2(search_box_w - 28.0, 20.0), |ui| {
                            ui.horizontal_centered(|ui| {
                                let clear_w = if self.cari.is_empty() { 0.0 } else { 20.0 };
                                let te = ui.add(
                                    egui::TextEdit::singleline(&mut self.cari)
                                        .frame(false)
                                        .hint_text(tr(
                                            lang,
                                            "Cari judul, artis, album di playlist ini... (Ctrl+F)",
                                            "Search title, artist, album in this playlist... (Ctrl+F)",
                                        ))
                                        .desired_width((ui.available_width() - clear_w).max(90.0)),
                                );
                                if self.focus_search_next {
                                    te.request_focus();
                                    self.focus_search_next = false;
                                }
                                if !self.cari.is_empty()
                                    && ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("x").color(pal.text_secondary),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                {
                                    self.cari.clear();
                                }
                            });
                        });
                    });

                if let Some(new_view) =
                    ramp_view_mode_control(ui, self.list_view_mode, self.accent, pal, lang)
                {
                    self.set_list_view_mode(new_view, now);
                }
            },
        );

        ui.add_space(SPACE_SM);

        let pl_q_low = self.cari.trim().to_lowercase();
        let filtered_entry_indices: Vec<usize> = (0..total_entries)
            .filter(|&ei| {
                if pl_q_low.is_empty() {
                    return true;
                }
                if let Some(Some(ti)) = resolved_vec.get(ei) {
                    if let Some(t) = self.playlist.get(*ti) {
                        return t.judul_low.contains(&pl_q_low)
                            || t.artis_low.contains(&pl_q_low)
                            || t.album_low.contains(&pl_q_low);
                    }
                }
                let ent = &self.user_playlists[pl_idx].entries[ei];
                ent.judul.to_lowercase().contains(&pl_q_low)
                    || ent.artis.to_lowercase().contains(&pl_q_low)
                    || ent.file_name.to_lowercase().contains(&pl_q_low)
            })
            .collect();
        let filtered_playable: Vec<usize> = filtered_entry_indices
            .iter()
            .filter_map(|&ei| resolved_vec.get(ei).copied().flatten())
            .collect();

        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 28.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = SPACE_SM;
                let dur_info = if total_pl_secs > 0 {
                    format!("  •  {}", format_total_duration_short(total_pl_secs, lang))
                } else {
                    String::new()
                };
                ui.label(
                    egui::RichText::new(format!(
                        "{} {}{}",
                        playable_indices.len(),
                        tr(lang, "lagu siap diputar", "tracks ready"),
                        dur_info
                    ))
                    .size(12.0)
                    .color(pal.text_secondary),
                );
                if missing_count > 0 {
                    ui.label(
                        egui::RichText::new(format!(
                            "• {} {}",
                            missing_count,
                            tr(
                                lang,
                                "belum ditemukan di pustaka",
                                "missing from library",
                            )
                        ))
                        .size(11.5)
                        .color(pal.hires_gold),
                    );
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(tr(lang, "Cocokkan Ulang", "Rematch"))
                                    .size(10.5)
                                    .color(pal.text_primary),
                            )
                            .fill(pal.glass_elevated)
                            .rounding(egui::Rounding::same(10.0)),
                        )
                        .clicked()
                    {
                        do_rematch = true;
                    }
                }

                if !playable_indices.is_empty() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = SPACE_SM;
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(tr(lang, "Acak Semua", "Shuffle All"))
                                        .strong()
                                        .size(12.0)
                                        .color(pal.text_on_accent),
                                )
                                .fill(acc_fill)
                                .rounding(egui::Rounding::same(15.0)),
                            )
                            .clicked()
                        {
                            self.shuffle = true;
                            let pick = playable_indices[fastrand::usize(0..playable_indices.len())];
                            self.putar_dengan_konteks(ctx, pick, playable_indices.clone());
                            self.simpan_config();
                        }

                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(tr(lang, "Putar Semua", "Play All"))
                                        .size(12.0)
                                        .color(pal.text_primary),
                                )
                                .fill(pal.glass_elevated)
                                .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                .rounding(egui::Rounding::same(15.0)),
                            )
                            .clicked()
                        {
                            self.shuffle = false;
                            self.putar_dengan_konteks(
                                ctx,
                                playable_indices[0],
                                playable_indices.clone(),
                            );
                            self.simpan_config();
                        }

                        if total_entries > 1 {
                            let order_display = match self.pl_track_order_label {
                                "Urutan Kustom" => tr(lang, "Urutan Kustom", "Custom Order"),
                                "Judul A→Z" => tr(lang, "Judul A→Z", "Title A→Z"),
                                "Judul Z→A" => tr(lang, "Judul Z→A", "Title Z→A"),
                                "Artis A→Z" => tr(lang, "Artis A→Z", "Artist A→Z"),
                                "Durasi ↑" => tr(lang, "Durasi ↑", "Duration ↑"),
                                "Durasi ↓" => tr(lang, "Durasi ↓", "Duration ↓"),
                                other => other,
                            };
                            egui::ComboBox::from_id_salt("ramp_pl_entries_sort")
                                .selected_text(
                                    egui::RichText::new(format!(
                                        "{}: {}",
                                        tr(lang, "Urutan", "Order"),
                                        order_display
                                    ))
                                    .size(11.5)
                                    .color(pal.text_secondary),
                                )
                                .width(156.0)
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(
                                            self.pl_track_order_label == "Urutan Kustom",
                                            tr(lang, "Urutan Kustom (Drag)", "Custom Order (Drag)"),
                                        )
                                        .clicked()
                                    {
                                        sort_entries_action = Some("custom");
                                    }
                                    ui.separator();
                                    if ui
                                        .selectable_label(
                                            self.pl_track_order_label == "Judul A→Z",
                                            tr(lang, "Judul (A → Z)", "Title (A → Z)"),
                                        )
                                        .clicked()
                                    {
                                        sort_entries_action = Some("title_asc");
                                    }
                                    if ui
                                        .selectable_label(
                                            self.pl_track_order_label == "Judul Z→A",
                                            tr(lang, "Judul (Z → A)", "Title (Z → A)"),
                                        )
                                        .clicked()
                                    {
                                        sort_entries_action = Some("title_desc");
                                    }
                                    if ui
                                        .selectable_label(
                                            self.pl_track_order_label == "Artis A→Z",
                                            tr(lang, "Artis (A → Z)", "Artist (A → Z)"),
                                        )
                                        .clicked()
                                    {
                                        sort_entries_action = Some("artist_asc");
                                    }
                                    if ui
                                        .selectable_label(
                                            self.pl_track_order_label == "Durasi ↑",
                                            tr(lang, "Durasi (Terpendek)", "Duration (Shortest)"),
                                        )
                                        .clicked()
                                    {
                                        sort_entries_action = Some("dur_asc");
                                    }
                                    if ui
                                        .selectable_label(
                                            self.pl_track_order_label == "Durasi ↓",
                                            tr(lang, "Durasi (Terpanjang)", "Duration (Longest)"),
                                        )
                                        .clicked()
                                    {
                                        sort_entries_action = Some("dur_desc");
                                    }
                                    if ui
                                        .selectable_label(
                                            false,
                                            tr(lang, "Balik Urutan", "Reverse Order"),
                                        )
                                        .clicked()
                                    {
                                        sort_entries_action = Some("reverse");
                                    }
                                });
                        }
                    });
                }
            },
        );

        if let Some(act) = sort_entries_action {
            if act == "custom" {
                self.pl_track_order_label = "Urutan Kustom";
                self.show_notice(
                    tr(
                        lang,
                        "Mode Urutan Kustom aktif — seret pegangan ⋮⋮ di kiri lagu",
                        "Custom Order active — drag the ⋮⋮ handle on the left of any track",
                    )
                    .to_string(),
                    now,
                );
            } else {
                let entries = &mut self.user_playlists[pl_idx].entries;
                match act {
                    "title_asc" => {
                        entries.sort_by(|a, b| {
                            a.judul.to_lowercase().cmp(&b.judul.to_lowercase())
                        });
                        self.pl_track_order_label = "Judul A→Z";
                    }
                    "title_desc" => {
                        entries.sort_by(|a, b| {
                            b.judul.to_lowercase().cmp(&a.judul.to_lowercase())
                        });
                        self.pl_track_order_label = "Judul Z→A";
                    }
                    "artist_asc" => {
                        entries.sort_by(|a, b| {
                            a.artis
                                .to_lowercase()
                                .cmp(&b.artis.to_lowercase())
                                .then_with(|| a.judul.to_lowercase().cmp(&b.judul.to_lowercase()))
                        });
                        self.pl_track_order_label = "Artis A→Z";
                    }
                    "dur_asc" => {
                        entries.sort_by(|a, b| a.durasi_secs.cmp(&b.durasi_secs));
                        self.pl_track_order_label = "Durasi ↑";
                    }
                    "dur_desc" => {
                        entries.sort_by(|a, b| b.durasi_secs.cmp(&a.durasi_secs));
                        self.pl_track_order_label = "Durasi ↓";
                    }
                    "reverse" => {
                        entries.reverse();
                        self.pl_track_order_label = "Urutan Kustom";
                    }
                    _ => {}
                }
                self.playlist_cache_dirty = true;
                self.simpan_config();
                self.show_notice(
                    tr(
                        lang,
                        "Urutan lagu dalam playlist diperbarui",
                        "Playlist track order updated",
                    )
                    .to_string(),
                    now,
                );
            }
        }

        ui.add_space(SPACE_MD);

        if go_back {
            self.selected_playlist = None;
            self.pl_drag_src = None;
            self.renaming_playlist = false;
            self.view_transition = 0.0;
            return;
        }
        if delete_this_pl {
            let removed = self.user_playlists.remove(pl_idx);
            self.selected_playlist = None;
            self.playlist_cache_dirty = true;
            self.simpan_config();
            self.show_notice(
                format!(
                    "{} \"{}\"",
                    tr(lang, "Playlist dihapus:", "Deleted playlist:"),
                    removed.name
                ),
                now,
            );
            return;
        }
        if do_rematch {
            let matcher = LibraryMatcher::build(&self.playlist);
            let mut fixed = 0usize;
            for entry in &mut self.user_playlists[pl_idx].entries {
                if let Some(ti) = matcher.resolve(entry, &self.playlist, None) {
                    *entry = PlaylistEntry::from_track(&self.playlist[ti]);
                    fixed += 1;
                }
            }
            self.playlist_cache_dirty = true;
            self.simpan_config();
            self.show_notice(
                format!(
                    "{} {}/{} {}",
                    tr(lang, "Pencocokan selesai:", "Rematch complete:"),
                    fixed,
                    total_entries,
                    tr(lang, "lagu terhubung", "tracks linked")
                ),
                now,
            );
        }
        if do_export_m3u8 {
            let safe = sanitize_filename(&pl_name_clone);
            if let Some(dest) = FileDialog::new()
                .set_title(tr(lang, "Ekspor Playlist (.m3u8)", "Export Playlist (.m3u8)"))
                .set_file_name(format!("{}.m3u8", safe))
                .add_filter("Extended M3U8", &["m3u8"])
                .save_file()
            {
                match export_playlist_m3u8(&self.user_playlists[pl_idx], &dest, &self.playlist) {
                    Ok(n) => self.show_notice(
                        format!(
                            "{} {} ({} {})",
                            tr(lang, "Diekspor ke", "Exported to"),
                            dest.file_name().and_then(|s| s.to_str()).unwrap_or("file"),
                            n,
                            tr(lang, "lagu", "tracks")
                        ),
                        now,
                    ),
                    Err(e) => self.show_notice(e, now),
                }
            }
        }
        if do_export_json {
            let safe = sanitize_filename(&pl_name_clone);
            if let Some(dest) = FileDialog::new()
                .set_title(tr(
                    lang,
                    "Ekspor Playlist Portabel (.json)",
                    "Export Portable Playlist (.json)",
                ))
                .set_file_name(format!("{}.ramp.json", safe))
                .add_filter("RAMP Portable Playlist", &["json"])
                .save_file()
            {
                match export_playlist_json(&self.user_playlists[pl_idx], &dest, &self.playlist) {
                    Ok(n) => self.show_notice(
                        format!(
                            "{} {} ({} {})",
                            tr(lang, "Diekspor ke", "Exported to"),
                            dest.file_name().and_then(|s| s.to_str()).unwrap_or("file"),
                            n,
                            tr(lang, "lagu", "tracks")
                        ),
                        now,
                    ),
                    Err(e) => self.show_notice(e, now),
                }
            }
        }

        if total_entries == 0 {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new(tr(
                        lang,
                        "Playlist ini masih kosong.\nKlik tombol '+' pada lagu mana saja di Semua Lagu / Album / Folder untuk menambahkan.",
                        "This playlist is empty.\nClick '+' on any track in All Songs / Albums / Folders to add it.",
                    ))
                    .size(13.0)
                    .color(pal.text_secondary),
                );
            });
            return;
        }

        if matches!(
            self.list_view_mode,
            ListViewMode::SmallGrid | ListViewMode::LargeGrid
        ) {
            if filtered_entry_indices.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        egui::RichText::new(tr(
                            lang,
                            "Tidak ada lagu yang cocok.",
                            "No matching tracks.",
                        ))
                        .size(13.0)
                        .color(pal.text_secondary),
                    );
                });
                return;
            }

            let is_large = self.list_view_mode == ListViewMode::LargeGrid;
            let gap = SPACE_MD;
            let avail_w = (ui.available_width() - 14.0).max(200.0);
            let grid_t = (self.view_zoom_visual - 4.0).clamp(0.0, 1.0);
            let min_card_w = 138.0 + (214.0 - 138.0) * grid_t;
            let cols = ((avail_w + gap) / (min_card_w + gap)).floor().max(1.0) as usize;
            let card_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32)
                .floor()
                .max(120.0);
            let extra_h = 52.0 + 12.0 * grid_t;
            let card_h = card_w + extra_h;
            let total_rows = filtered_entry_indices.len().div_ceil(cols);

            let allow_drag = pl_q_low.is_empty();
            let pointer_pos = ui.input(|i| {
                i.pointer
                    .hover_pos()
                    .or_else(|| i.pointer.interact_pos())
                    .or_else(|| i.pointer.latest_pos())
            });
            if self.pl_drag_src.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.pl_drag_src = None;
                }
            }
            let drag_src = self.pl_drag_src;

            let mut play_idx: Option<usize> = None;
            let mut play_next_idx: Option<usize> = None;
            let mut add_queue_idx: Option<usize> = None;
            let mut toggle_fav_path: Option<PathBuf> = None;
            let mut add_to_pl_idx: Option<usize> = None;
            let mut edit_tag_idx: Option<usize> = None;
            let mut explorer_path: Option<PathBuf> = None;
            let mut move_to_top: Option<usize> = None;
            let mut move_to_bottom: Option<usize> = None;
            let mut remove_entry: Option<usize> = None;
            let mut drop_target_pos: Option<usize> = None;

            let scroll_out = {
                ui.spacing_mut().item_spacing.y = gap;
                egui::ScrollArea::vertical()
                    .id_salt("ramp_playlist_grid_scroll")
                    .auto_shrink([false, false])
                    .show_rows(ui, card_h, total_rows, |ui, row_range| {
                    ui.spacing_mut().item_spacing.y = gap;
                    for r_i in row_range {
                        let start = r_i * cols;
                        let end = (start + cols).min(filtered_entry_indices.len());
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for &entry_i in &filtered_entry_indices[start..end] {
                                let entry = &self.user_playlists[pl_idx].entries[entry_i];
                                let resolved = resolved_vec.get(entry_i).copied().flatten();
                                let active = resolved.is_some() && self.index_aktif == resolved;
                                let is_dragged_src = drag_src == Some(entry_i);

                                let card_sense = if allow_drag {
                                    egui::Sense::click_and_drag()
                                } else {
                                    egui::Sense::click()
                                };
                                let (rect, resp) =
                                    ui.allocate_exact_size(egui::vec2(card_w, card_h), card_sense);
                                let hovered = resp.hovered()
                                    || pointer_pos.map(|p| rect.contains(p)).unwrap_or(false);

                                if drag_src.is_some() {
                                    if let Some(pp) = pointer_pos {
                                        if pp.x >= rect.left() - gap * 0.5
                                            && pp.x <= rect.right() + gap * 0.5
                                            && pp.y >= rect.top() - gap * 0.5
                                            && pp.y <= rect.bottom() + gap * 0.5
                                        {
                                            let insert_after = pp.x > rect.center().x;
                                            drop_target_pos = Some(if insert_after {
                                                entry_i + 1
                                            } else {
                                                entry_i
                                            });
                                            let line_x = if insert_after {
                                                rect.right() + gap * 0.45
                                            } else {
                                                rect.left() - gap * 0.45
                                            };
                                            ui.painter().line_segment(
                                                [
                                                    egui::pos2(line_x, rect.top() + 6.0),
                                                    egui::pos2(line_x, rect.bottom() - 6.0),
                                                ],
                                                egui::Stroke::new(3.0_f32, acc_fill),
                                            );
                                            ui.painter().circle_filled(
                                                egui::pos2(line_x, rect.top() + 6.0),
                                                4.0,
                                                acc_fill,
                                            );
                                        }
                                    }
                                }

                                if allow_drag && resp.drag_started() {
                                    self.pl_drag_src = Some(entry_i);
                                    self.pl_track_order_label = "Urutan Kustom";
                                }

                                let fill = if is_dragged_src || active {
                                    self.accent.soft_bg(pal.mode)
                                } else if hovered && drag_src.is_none() {
                                    pal.glass_card_hover
                                } else {
                                    pal.glass_card
                                };
                                let border = if is_dragged_src {
                                    acc_fill
                                } else if active || hovered {
                                    self.accent.border_tint(pal.mode)
                                } else {
                                    pal.glass_border
                                };
                                ui.painter().rect(
                                    rect,
                                    egui::Rounding::same(12.0),
                                    fill,
                                    egui::Stroke::new(
                                        if is_dragged_src { 1.6_f32 } else { 1.0_f32 },
                                        border,
                                    ),
                                );
                                paint_glass_specular_top(ui.painter(), rect, 12.0, pal);

                                let pad = if is_large { 10.0 } else { 8.0 };
                                let art_size = card_w - pad * 2.0;
                                let art_rect = egui::Rect::from_min_size(
                                    rect.min + egui::vec2(pad, pad),
                                    egui::vec2(art_size, art_size),
                                );

                                let track_opt = resolved.and_then(|ti| self.playlist.get(ti));
                                let is_fav = track_opt
                                    .map(|t| self.favorites.contains(&t.path))
                                    .unwrap_or(false);

                                if let Some(t) = track_opt {
                                    if let Some(tex) = self.thumb_cache.get_or_request(&t.path) {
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
                                            self.accent,
                                            pal,
                                            9.0,
                                        );
                                    }

                                    if t.quality == QualityTier::HiRes {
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

                                    if is_large {
                                        let pill_txt =
                                            format!("{} • {}", t.durasi_str, t.format_audio);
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
                                } else {
                                    paint_empty_cover_placeholder(
                                        ui.painter(),
                                        art_rect,
                                        false,
                                        self.accent,
                                        pal,
                                        9.0,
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

                                let judul_str = track_opt
                                    .map(|t| t.judul.as_str())
                                    .unwrap_or_else(|| {
                                        if entry.judul.is_empty() {
                                            entry.file_name.as_str()
                                        } else {
                                            entry.judul.as_str()
                                        }
                                    });
                                let sub_str = if let Some(t) = track_opt {
                                    if is_large {
                                        format!("{} — {}", t.artis, t.album)
                                    } else {
                                        t.artis.clone()
                                    }
                                } else {
                                    tr(lang, "Tidak ditemukan", "Missing").to_string()
                                };

                                child.horizontal(|ui| {
                                    if active {
                                        ramp_animated_eq(ui, is_playing, now, self.accent, pal);
                                        ui.add_space(4.0);
                                    }
                                    let title_w = if is_large && track_opt.is_some() {
                                        (ui.available_width() - 24.0).max(40.0)
                                    } else {
                                        ui.available_width()
                                    };
                                    ui.allocate_ui(egui::vec2(title_w, 18.0), |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(judul_str)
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
                                    if is_large
                                        && track_opt.is_some()
                                        && ramp_heart_button(ui, is_fav, 20.0, pal, lang).clicked()
                                    {
                                        heart_clicked = true;
                                    }
                                });

                                child.add(
                                    egui::Label::new(
                                        egui::RichText::new(sub_str)
                                            .size(if is_large { 11.0 } else { 10.5 })
                                            .color(if hovered {
                                                acc_txt
                                            } else {
                                                pal.text_secondary
                                            }),
                                    )
                                    .truncate(),
                                );

                                resp.context_menu(|ui| {
                                    ui.set_min_width(196.0);
                                    if let Some(ti) = resolved {
                                        if let Some(t) = self.playlist.get(ti) {
                                            let is_fav_menu = self.favorites.contains(&t.path);
                                            if ui
                                                .button(tr(
                                                    lang,
                                                    "▶  Putar Sekarang",
                                                    "▶  Play Now",
                                                ))
                                                .clicked()
                                            {
                                                play_idx = Some(ti);
                                                ui.close_menu();
                                            }
                                            if ui
                                                .button(tr(
                                                    lang,
                                                    "⏭  Putar Berikutnya",
                                                    "⏭  Play Next",
                                                ))
                                                .clicked()
                                            {
                                                play_next_idx = Some(ti);
                                                ui.close_menu();
                                            }
                                            if ui
                                                .button(tr(
                                                    lang,
                                                    "+  Tambah ke Antrean",
                                                    "+  Add to Queue",
                                                ))
                                                .clicked()
                                            {
                                                add_queue_idx = Some(ti);
                                                ui.close_menu();
                                            }
                                            ui.separator();
                                            if ui
                                                .button(if is_fav_menu {
                                                    tr(
                                                        lang,
                                                        "♥  Hapus dari Favorit",
                                                        "♥  Remove from Favorites",
                                                    )
                                                } else {
                                                    tr(
                                                        lang,
                                                        "♡  Tambah ke Favorit",
                                                        "♡  Add to Favorites",
                                                    )
                                                })
                                                .clicked()
                                            {
                                                toggle_fav_path = Some(t.path.clone());
                                                ui.close_menu();
                                            }
                                            if ui
                                                .button(tr(
                                                    lang,
                                                    "⊕  Tambah ke Playlist Lain...",
                                                    "⊕  Add to Another Playlist...",
                                                ))
                                                .clicked()
                                            {
                                                add_to_pl_idx = Some(ti);
                                                ui.close_menu();
                                            }
                                            if ui
                                                .button(tr(
                                                    lang,
                                                    "🏷  Edit Tag & Cover...",
                                                    "🏷  Edit Tags & Cover...",
                                                ))
                                                .clicked()
                                            {
                                                edit_tag_idx = Some(ti);
                                                ui.close_menu();
                                            }
                                            if ui
                                                .button(tr(
                                                    lang,
                                                    "📂  Buka di File Explorer",
                                                    "📂  Open in File Explorer",
                                                ))
                                                .clicked()
                                            {
                                                explorer_path = Some(t.path.clone());
                                                ui.close_menu();
                                            }
                                            ui.separator();
                                        }
                                    }
                                    if entry_i > 0
                                        && ui
                                            .button(tr(
                                                lang,
                                                "⤒  Pindah ke Paling Atas",
                                                "⤒  Move to Top",
                                            ))
                                            .clicked()
                                    {
                                        move_to_top = Some(entry_i);
                                        ui.close_menu();
                                    }
                                    if entry_i + 1 < total_entries
                                        && ui
                                            .button(tr(
                                                lang,
                                                "⤓  Pindah ke Paling Bawah",
                                                "⤓  Move to Bottom",
                                            ))
                                            .clicked()
                                    {
                                        move_to_bottom = Some(entry_i);
                                        ui.close_menu();
                                    }
                                    ui.separator();
                                    if ui
                                        .button(
                                            egui::RichText::new(tr(
                                                lang,
                                                "🗑  Hapus dari Playlist",
                                                "🗑  Remove from Playlist",
                                            ))
                                            .color(pal.danger_red),
                                        )
                                        .clicked()
                                    {
                                        remove_entry = Some(entry_i);
                                        ui.close_menu();
                                    }
                                });

                                if heart_clicked {
                                    if let Some(t) = track_opt {
                                        toggle_fav_path = Some(t.path.clone());
                                    }
                                } else if drag_src.is_none() && resp.clicked() {
                                    if let Some(ti) = resolved {
                                        play_idx = Some(ti);
                                    }
                                }
                            }
                        });
                    }
                })
            };

            if drag_src.is_some() {
                if let Some(pp) = pointer_pos {
                    let vp = scroll_out.inner_rect;
                    let edge = 38.0_f32;
                    let speed = if pp.y < vp.top() + edge && pp.y >= vp.top() - 24.0 {
                        let k = ((vp.top() + edge - pp.y) / edge).clamp(0.0, 1.0);
                        Some(9.0 * k)
                    } else if pp.y > vp.bottom() - edge && pp.y <= vp.bottom() + 24.0 {
                        let k = ((pp.y - (vp.bottom() - edge)) / edge).clamp(0.0, 1.0);
                        Some(-9.0 * k)
                    } else {
                        None
                    };
                    if let Some(dy) = speed {
                        let mut st = scroll_out.state;
                        st.offset.y = (st.offset.y - dy).max(0.0);
                        st.store(ctx, scroll_out.id);
                    }
                }
            }

            if let Some(src) = self.pl_drag_src {
                if let Some(pp) = pointer_pos {
                    if let Some(ent) = self.user_playlists[pl_idx].entries.get(src) {
                        let label_txt = if !ent.judul.is_empty() {
                            ent.judul.as_str()
                        } else {
                            ent.file_name.as_str()
                        };
                        egui::Area::new(egui::Id::new("ramp_pl_grid_drag_ghost"))
                            .order(egui::Order::Tooltip)
                            .interactable(false)
                            .fixed_pos(pp + egui::vec2(14.0, -14.0))
                            .show(ctx, |ui| {
                                egui::Frame::none()
                                    .fill(pal.glass_modal)
                                    .stroke(egui::Stroke::new(1.2_f32, acc_fill))
                                    .rounding(egui::Rounding::same(10.0))
                                    .inner_margin(egui::Margin::symmetric(12.0, 6.0))
                                    .show(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(format!("⋮⋮  {}", label_txt))
                                                .strong()
                                                .size(12.0)
                                                .color(pal.text_primary),
                                        );
                                    });
                            });
                    }
                }

                if ui.input(|i| i.pointer.any_released()) {
                    let entries = &mut self.user_playlists[pl_idx].entries;
                    let resolved_drop = drop_target_pos.or_else(|| {
                        pointer_pos.map(|pp| {
                            if pp.y <= scroll_out.inner_rect.top() {
                                0
                            } else {
                                entries.len()
                            }
                        })
                    });
                    if let Some(target) = resolved_drop {
                        if src < entries.len() && target != src && target != src + 1 {
                            let item = entries.remove(src);
                            let dst = if target > src { target - 1 } else { target };
                            entries.insert(dst.min(entries.len()), item);
                            self.pl_track_order_label = "Urutan Kustom";
                            self.playlist_cache_dirty = true;
                            self.simpan_config();
                        }
                    }
                    self.pl_drag_src = None;
                }
            }

            if let Some(p) = toggle_fav_path {
                self.toggle_favorite_path(p);
            }
            if let Some(ti) = add_to_pl_idx {
                self.add_to_playlist_track = Some(ti);
            }
            if let Some(ti) = edit_tag_idx {
                self.open_tag_editor(ti);
            }
            if let Some(p) = explorer_path {
                self.open_track_in_explorer(&p, now);
            }
            if let Some(i) = move_to_top {
                if i > 0 && i < self.user_playlists[pl_idx].entries.len() {
                    let item = self.user_playlists[pl_idx].entries.remove(i);
                    self.user_playlists[pl_idx].entries.insert(0, item);
                    self.pl_track_order_label = "Urutan Kustom";
                    self.playlist_cache_dirty = true;
                    self.simpan_config();
                }
            } else if let Some(i) = move_to_bottom {
                let len = self.user_playlists[pl_idx].entries.len();
                if i + 1 < len {
                    let item = self.user_playlists[pl_idx].entries.remove(i);
                    self.user_playlists[pl_idx].entries.push(item);
                    self.pl_track_order_label = "Urutan Kustom";
                    self.playlist_cache_dirty = true;
                    self.simpan_config();
                }
            } else if let Some(re) = remove_entry {
                if re < self.user_playlists[pl_idx].entries.len() {
                    self.user_playlists[pl_idx].entries.remove(re);
                    self.playlist_cache_dirty = true;
                    self.simpan_config();
                }
            } else if let Some(ti) = play_next_idx {
                self.queue_play_next(ti, now);
            } else if let Some(ti) = add_queue_idx {
                self.queue_append_track(ti, now);
            } else if let Some(ti) = play_idx {
                self.putar_dengan_konteks(ctx, ti, filtered_playable);
                self.playing_source_tab = Some(NavTab::Playlist);
                self.playing_source_playlist = Some(pl_idx);
                self.playing_source_group = None;
            }
            return;
        }

        if self.list_view_mode == ListViewMode::CompactColumns {
            if filtered_playable.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        egui::RichText::new(tr(
                            lang,
                            "Tidak ada lagu yang cocok.",
                            "No matching tracks.",
                        ))
                        .size(13.0)
                        .color(pal.text_secondary),
                    );
                });
                return;
            }
            let act = render_library_tracks(
                ui,
                self.list_view_mode,
                self.view_zoom_visual,
                &filtered_playable,
                &self.playlist,
                self.index_aktif,
                is_playing,
                &self.favorites,
                &mut self.thumb_cache,
                self.accent,
                pal,
                now,
                self.language,
            );
            if let Some(path) = act.toggle_fav {
                self.toggle_favorite_path(path);
            }
            if let Some(ti) = act.add_to_playlist {
                self.add_to_playlist_track = Some(ti);
            }
            if let Some(ti) = act.play_next {
                self.queue_play_next(ti, now);
            }
            if let Some(ti) = act.add_to_queue {
                self.queue_append_track(ti, now);
            }
            if let Some(p) = act.open_in_explorer {
                self.open_track_in_explorer(&p, now);
            }
            if let Some(ti) = act.edit_tags {
                self.open_tag_editor(ti);
            }
            if let Some(idx) = act.play_track {
                self.putar_dengan_konteks(ctx, idx, filtered_playable);
            }
            return;
        }

        let mut play_idx: Option<usize> = None;
        let mut play_next_idx: Option<usize> = None;
        let mut add_queue_idx: Option<usize> = None;
        let mut toggle_fav_path: Option<PathBuf> = None;
        let mut add_to_pl_idx: Option<usize> = None;
        let mut edit_tag_idx: Option<usize> = None;
        let mut explorer_path: Option<PathBuf> = None;
        let mut move_to_top: Option<usize> = None;
        let mut move_to_bottom: Option<usize> = None;
        let mut remove_entry: Option<usize> = None;
        let mut drop_target_pos: Option<usize> = None;
        let row_h = match self.list_view_mode {
            ListViewMode::CompactList => 40.0,
            ListViewMode::CoverList => 60.0,
            _ => 50.0,
        };
        let row_gap = 6.0;

        let drag_src = self.pl_drag_src;
        let pointer_pos = ui.input(|i| {
            i.pointer
                .hover_pos()
                .or_else(|| i.pointer.interact_pos())
                .or_else(|| i.pointer.latest_pos())
        });
        if drag_src.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.pl_drag_src = None;
            }
        }
        let drag_src = self.pl_drag_src;

        let visible_len = filtered_entry_indices.len();
        let allow_drag = pl_q_low.is_empty();
        let scroll_out = {
            ui.spacing_mut().item_spacing.y = row_gap;
            egui::ScrollArea::vertical()
                .id_salt("ramp_playlist_detail_scroll")
                .auto_shrink([false, false])
                .show_rows(ui, row_h, visible_len, |ui, range| {
                    ui.spacing_mut().item_spacing.y = row_gap;
                    let full_w = (ui.available_width() - 10.0).max(240.0);

                    for vis_i in range {
                        let entry_i = filtered_entry_indices[vis_i];
                        let entry = &self.user_playlists[pl_idx].entries[entry_i];
                        let resolved = resolved_vec.get(entry_i).copied().flatten();
                        let active = resolved.is_some() && self.index_aktif == resolved;
                        let is_dragged_src = drag_src == Some(entry_i);

                        let row_sense = if allow_drag {
                            egui::Sense::click_and_drag()
                        } else {
                            egui::Sense::click()
                        };
                        let (rect, resp) =
                            ui.allocate_exact_size(egui::vec2(full_w, row_h), row_sense);
                    let row_hovered = resp.hovered()
                        || pointer_pos.map(|p| rect.contains(p)).unwrap_or(false);

                    // Hitung posisi sisipan saat drag berlangsung
                    if drag_src.is_some() {
                        if let Some(pp) = pointer_pos {
                            if pp.y >= rect.top() - 4.0 && pp.y <= rect.bottom() + 4.0 {
                                let insert_after = pp.y > rect.center().y;
                                drop_target_pos =
                                    Some(if insert_after { entry_i + 1 } else { entry_i });
                                let line_y = if insert_after {
                                    rect.bottom() + 2.0
                                } else {
                                    rect.top() - 2.0
                                };
                                ui.painter().line_segment(
                                    [
                                        egui::pos2(rect.left() + 8.0, line_y),
                                        egui::pos2(rect.right() - 8.0, line_y),
                                    ],
                                    egui::Stroke::new(2.5_f32, acc_fill),
                                );
                                ui.painter().circle_filled(
                                    egui::pos2(rect.left() + 8.0, line_y),
                                    4.0,
                                    acc_fill,
                                );
                            }
                        }
                    }

                    let fill = if is_dragged_src {
                        self.accent.soft_bg(pal.mode)
                    } else if active {
                        self.accent.soft_bg(pal.mode)
                    } else if row_hovered && drag_src.is_none() && resolved.is_some() {
                        pal.glass_card_hover
                    } else {
                        pal.glass_card
                    };
                    let border = if is_dragged_src || active {
                        acc_fill
                    } else {
                        pal.glass_border
                    };
                    ui.painter().rect(
                        rect,
                        egui::Rounding::same(10.0),
                        fill,
                        egui::Stroke::new(if is_dragged_src { 1.5_f32 } else { 1.0_f32 }, border),
                    );

                    let mut action_btn_clicked = false;
                    let inner = rect.shrink2(egui::vec2(10.0, 5.0));
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(inner)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    child.set_clip_rect(inner.intersect(ui.clip_rect()));
                    child.spacing_mut().item_spacing.x = SPACE_SM;

                    // Pegangan Drag 6-titik (⋮⋮)
                    if allow_drag {
                        let (grip_r, grip_resp) =
                            child.allocate_exact_size(egui::vec2(22.0, 34.0), egui::Sense::drag());
                        let grip_col = if is_dragged_src || grip_resp.hovered() {
                            acc_txt
                        } else if row_hovered {
                            pal.text_secondary
                        } else {
                            pal.text_muted
                        };
                        let gc = grip_r.center();
                        for dy in [-5.0_f32, 0.0, 5.0] {
                            for dx in [-2.6_f32, 2.6] {
                                child.painter().circle_filled(
                                    egui::pos2(gc.x + dx, gc.y + dy),
                                    1.35,
                                    grip_col,
                                );
                            }
                        }
                        if grip_resp.hovered() && drag_src.is_none() {
                            child.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                        }
                        if grip_resp.drag_started() || resp.drag_started() {
                            self.pl_drag_src = Some(entry_i);
                            self.pl_track_order_label = "Urutan Kustom";
                        }
                        grip_resp.on_hover_text(tr(
                            lang,
                            "Seret untuk ubah urutan lagu (Urutan Kustom)",
                            "Drag to reorder track (Custom Order)",
                        ));
                    }

                    child.allocate_ui(egui::vec2(22.0, 24.0), |ui| {
                        ui.centered_and_justified(|ui| {
                            if active {
                                ramp_animated_eq(ui, is_playing, now, self.accent, pal);
                            } else {
                                ui.label(
                                    egui::RichText::new(format!("{:02}", entry_i + 1))
                                        .monospace()
                                        .size(10.5)
                                        .color(pal.text_muted),
                                );
                            }
                        });
                    });

                    let (art_r, _) =
                        child.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::hover());
                    if let Some(ti) = resolved {
                        if let Some(t) = self.playlist.get(ti) {
                            if let Some(tex) = self.thumb_cache.get_or_request(&t.path) {
                                paint_cover_in_rect(&mut child, art_r, tex, 6.0);
                            } else {
                                paint_empty_cover_placeholder(
                                    child.painter(),
                                    art_r,
                                    false,
                                    self.accent,
                                    pal,
                                    6.0,
                                );
                            }
                        }
                    } else {
                        paint_empty_cover_placeholder(
                            child.painter(),
                            art_r,
                            false,
                            self.accent,
                            pal,
                            6.0,
                        );
                    }

                    let right_controls_w = 186.0;
                    let title_w = (child.available_width() - right_controls_w).max(80.0);

                    child.allocate_ui_with_layout(
                        egui::vec2(title_w, 36.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.set_min_width(title_w);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            if let Some(ti) = resolved {
                                if let Some(t) = self.playlist.get(ti) {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&t.judul)
                                                .strong()
                                                .size(13.0)
                                                .color(if active {
                                                    acc_txt
                                                } else {
                                                    pal.text_primary
                                                }),
                                        )
                                        .truncate(),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(format!(
                                                "{} • {}",
                                                t.artis, t.album
                                            ))
                                            .size(10.5)
                                            .color(pal.text_secondary),
                                        )
                                        .truncate(),
                                    );
                                }
                            } else {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(if !entry.judul.is_empty() {
                                            &entry.judul
                                        } else {
                                            &entry.file_name
                                        })
                                        .size(12.5)
                                        .color(pal.text_muted),
                                    )
                                    .truncate(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(format!(
                                            "{} ({})",
                                            tr(
                                                lang,
                                                "Tidak ditemukan di pustaka",
                                                "Missing from library",
                                            ),
                                            entry.file_name
                                        ))
                                        .size(10.0)
                                        .color(pal.hires_gold),
                                    )
                                    .truncate(),
                                );
                            }
                        },
                    );

                    // Kanan: Badge Kualitas + Durasi + Tombol Menu ⋮ (gaya YouTube Music)
                    let menu_id = child.make_persistent_id(("pl_row_menu", pl_idx, entry_i));
                    child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;

                        let (dots_r, dots_resp) =
                            ui.allocate_exact_size(egui::vec2(26.0, 28.0), egui::Sense::click());
                        if dots_resp.hovered() {
                            ui.painter().rect_filled(
                                dots_r,
                                egui::Rounding::same(7.0),
                                pal.glass_elevated,
                            );
                        }
                        let dc = dots_r.center();
                        let dcol = if dots_resp.hovered() {
                            pal.text_primary
                        } else if row_hovered {
                            pal.text_secondary
                        } else {
                            pal.text_muted
                        };
                        for dy in [-4.0_f32, 0.0, 4.0] {
                            ui.painter().circle_filled(egui::pos2(dc.x, dc.y + dy), 1.4, dcol);
                        }
                        if dots_resp.clicked() {
                            action_btn_clicked = true;
                            ui.memory_mut(|m| m.toggle_popup(menu_id));
                        }
                        dots_resp.clone().on_hover_text(tr(
                            lang,
                            "Opsi lagu (atau klik kanan)",
                            "Track options (or right-click)",
                        ));

                        egui::popup_below_widget(
                            ui,
                            menu_id,
                            &dots_resp,
                            egui::PopupCloseBehavior::CloseOnClick,
                            |ui| {
                                ui.set_min_width(196.0);
                                if let Some(ti) = resolved {
                                    if let Some(t) = self.playlist.get(ti) {
                                        let is_fav_menu = self.favorites.contains(&t.path);
                                        if ui
                                            .button(tr(lang, "▶  Putar Sekarang", "▶  Play Now"))
                                            .clicked()
                                        {
                                            play_idx = Some(ti);
                                        }
                                        if ui
                                            .button(tr(
                                                lang,
                                                "⏭  Putar Berikutnya",
                                                "⏭  Play Next",
                                            ))
                                            .clicked()
                                        {
                                            play_next_idx = Some(ti);
                                        }
                                        if ui
                                            .button(tr(
                                                lang,
                                                "+  Tambah ke Antrean",
                                                "+  Add to Queue",
                                            ))
                                            .clicked()
                                        {
                                            add_queue_idx = Some(ti);
                                        }
                                        ui.separator();
                                        if ui
                                            .button(if is_fav_menu {
                                                tr(
                                                    lang,
                                                    "♥  Hapus dari Favorit",
                                                    "♥  Remove from Favorites",
                                                )
                                            } else {
                                                tr(
                                                    lang,
                                                    "♡  Tambah ke Favorit",
                                                    "♡  Add to Favorites",
                                                )
                                            })
                                            .clicked()
                                        {
                                            toggle_fav_path = Some(t.path.clone());
                                        }
                                        if ui
                                            .button(tr(
                                                lang,
                                                "⊕  Tambah ke Playlist Lain...",
                                                "⊕  Add to Another Playlist...",
                                            ))
                                            .clicked()
                                        {
                                            add_to_pl_idx = Some(ti);
                                        }
                                        if ui
                                            .button(tr(
                                                lang,
                                                "🏷  Edit Tag & Cover...",
                                                "🏷  Edit Tags & Cover...",
                                            ))
                                            .clicked()
                                        {
                                            edit_tag_idx = Some(ti);
                                        }
                                        if ui
                                            .button(tr(
                                                lang,
                                                "📂  Buka di File Explorer",
                                                "📂  Open in File Explorer",
                                            ))
                                            .clicked()
                                        {
                                            explorer_path = Some(t.path.clone());
                                        }
                                        ui.separator();
                                    }
                                }
                                if entry_i > 0
                                    && ui
                                        .button(tr(
                                            lang,
                                            "⤒  Pindah ke Paling Atas",
                                            "⤒  Move to Top",
                                        ))
                                        .clicked()
                                {
                                    move_to_top = Some(entry_i);
                                }
                                if entry_i + 1 < total_entries
                                    && ui
                                        .button(tr(
                                            lang,
                                            "⤓  Pindah ke Paling Bawah",
                                            "⤓  Move to Bottom",
                                        ))
                                        .clicked()
                                {
                                    move_to_bottom = Some(entry_i);
                                }
                                ui.separator();
                                if ui
                                    .button(
                                        egui::RichText::new(tr(
                                            lang,
                                            "🗑  Hapus dari Playlist",
                                            "🗑  Remove from Playlist",
                                        ))
                                        .color(pal.danger_red),
                                    )
                                    .clicked()
                                {
                                    remove_entry = Some(entry_i);
                                }
                            },
                        );

                        if let Some(ti) = resolved {
                            if let Some(t) = self.playlist.get(ti) {
                                let is_fav_row = self.favorites.contains(&t.path);
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("+")
                                                .size(13.0)
                                                .color(pal.text_secondary),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_text(tr(
                                        lang,
                                        "Tambah ke playlist lain",
                                        "Add to another playlist",
                                    ))
                                    .clicked()
                                {
                                    action_btn_clicked = true;
                                    add_to_pl_idx = Some(ti);
                                }
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new(if is_fav_row { "♥" } else { "♡" })
                                                .size(12.5)
                                                .color(if is_fav_row {
                                                    acc_txt
                                                } else {
                                                    pal.text_muted
                                                }),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_text(if is_fav_row {
                                        tr(lang, "Hapus dari Favorit", "Remove from Favorites")
                                    } else {
                                        tr(lang, "Tambah ke Favorit", "Add to Favorites")
                                    })
                                    .clicked()
                                {
                                    action_btn_clicked = true;
                                    toggle_fav_path = Some(t.path.clone());
                                }
                                ui.label(
                                    egui::RichText::new(&t.durasi_str)
                                        .monospace()
                                        .size(10.5)
                                        .color(pal.text_secondary),
                                );
                                ramp_quality_badge(ui, t.quality, pal, true);
                            }
                        }
                    });

                    // Dukungan klik kanan langsung pada baris lagu (konsisten dengan Semua Lagu / Favorit)
                    resp.context_menu(|ui| {
                        ui.set_min_width(196.0);
                        if let Some(ti) = resolved {
                            if let Some(t) = self.playlist.get(ti) {
                                let is_fav_menu = self.favorites.contains(&t.path);
                                if ui
                                    .button(tr(lang, "▶  Putar Sekarang", "▶  Play Now"))
                                    .clicked()
                                {
                                    play_idx = Some(ti);
                                    ui.close_menu();
                                }
                                if ui
                                    .button(tr(lang, "⏭  Putar Berikutnya", "⏭  Play Next"))
                                    .clicked()
                                {
                                    play_next_idx = Some(ti);
                                    ui.close_menu();
                                }
                                if ui
                                    .button(tr(lang, "+  Tambah ke Antrean", "+  Add to Queue"))
                                    .clicked()
                                {
                                    add_queue_idx = Some(ti);
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui
                                    .button(if is_fav_menu {
                                        tr(
                                            lang,
                                            "♥  Hapus dari Favorit",
                                            "♥  Remove from Favorites",
                                        )
                                    } else {
                                        tr(lang, "♡  Tambah ke Favorit", "♡  Add to Favorites")
                                    })
                                    .clicked()
                                {
                                    toggle_fav_path = Some(t.path.clone());
                                    ui.close_menu();
                                }
                                if ui
                                    .button(tr(
                                        lang,
                                        "⊕  Tambah ke Playlist Lain...",
                                        "⊕  Add to Another Playlist...",
                                    ))
                                    .clicked()
                                {
                                    add_to_pl_idx = Some(ti);
                                    ui.close_menu();
                                }
                                if ui
                                    .button(tr(
                                        lang,
                                        "🏷  Edit Tag & Cover...",
                                        "🏷  Edit Tags & Cover...",
                                    ))
                                    .clicked()
                                {
                                    edit_tag_idx = Some(ti);
                                    ui.close_menu();
                                }
                                if ui
                                    .button(tr(
                                        lang,
                                        "📂  Buka di File Explorer",
                                        "📂  Open in File Explorer",
                                    ))
                                    .clicked()
                                {
                                    explorer_path = Some(t.path.clone());
                                    ui.close_menu();
                                }
                                ui.separator();
                            }
                        }
                        if entry_i > 0
                            && ui
                                .button(tr(lang, "⤒  Pindah ke Paling Atas", "⤒  Move to Top"))
                                .clicked()
                        {
                            move_to_top = Some(entry_i);
                            ui.close_menu();
                        }
                        if entry_i + 1 < total_entries
                            && ui
                                .button(tr(lang, "⤓  Pindah ke Paling Bawah", "⤓  Move to Bottom"))
                                .clicked()
                        {
                            move_to_bottom = Some(entry_i);
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui
                            .button(
                                egui::RichText::new(tr(
                                    lang,
                                    "🗑  Hapus dari Playlist",
                                    "🗑  Remove from Playlist",
                                ))
                                .color(pal.danger_red),
                            )
                            .clicked()
                        {
                            remove_entry = Some(entry_i);
                            ui.close_menu();
                        }
                    });

                    if !action_btn_clicked && drag_src.is_none() && resp.clicked() {
                        if let Some(ti) = resolved {
                            play_idx = Some(ti);
                        }
                    }
                }
            })
        };

        // Auto-scroll halus saat menyeret lagu ke tepi atas/bawah daftar playlist panjang
        if drag_src.is_some() {
            if let Some(pp) = pointer_pos {
                let vp = scroll_out.inner_rect;
                let edge = 38.0_f32;
                let speed = if pp.y < vp.top() + edge && pp.y >= vp.top() - 24.0 {
                    let k = ((vp.top() + edge - pp.y) / edge).clamp(0.0, 1.0);
                    Some(9.0 * k)
                } else if pp.y > vp.bottom() - edge && pp.y <= vp.bottom() + 24.0 {
                    let k = ((pp.y - (vp.bottom() - edge)) / edge).clamp(0.0, 1.0);
                    Some(-9.0 * k)
                } else {
                    None
                };
                if let Some(dy) = speed {
                    let mut st = scroll_out.state;
                    st.offset.y = (st.offset.y - dy).max(0.0);
                    st.store(ctx, scroll_out.id);
                }
            }
        }

        // Ghost floating pill mengikuti kursor saat men-drag lagu
        if let Some(src) = self.pl_drag_src {
            if let Some(pp) = pointer_pos {
                if let Some(ent) = self.user_playlists[pl_idx].entries.get(src) {
                    let label_txt = if !ent.judul.is_empty() {
                        ent.judul.as_str()
                    } else {
                        ent.file_name.as_str()
                    };
                    egui::Area::new(egui::Id::new("ramp_pl_drag_ghost"))
                        .order(egui::Order::Tooltip)
                        .interactable(false)
                        .fixed_pos(pp + egui::vec2(14.0, -14.0))
                        .show(ctx, |ui| {
                            egui::Frame::none()
                                .fill(pal.glass_modal)
                                .stroke(egui::Stroke::new(1.2_f32, acc_fill))
                                .rounding(egui::Rounding::same(10.0))
                                .inner_margin(egui::Margin::symmetric(12.0, 6.0))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(format!("⋮⋮  {}", label_txt))
                                            .strong()
                                            .size(12.0)
                                            .color(pal.text_primary),
                                    );
                                });
                        });
                }
            }

            if ui.input(|i| i.pointer.any_released()) {
                let entries = &mut self.user_playlists[pl_idx].entries;
                let resolved_drop = drop_target_pos.or_else(|| {
                    pointer_pos.map(|pp| {
                        if pp.y <= scroll_out.inner_rect.top() {
                            0
                        } else {
                            entries.len()
                        }
                    })
                });
                if let Some(target) = resolved_drop {
                    if src < entries.len() && target != src && target != src + 1 {
                        let item = entries.remove(src);
                        let dst = if target > src { target - 1 } else { target };
                        entries.insert(dst.min(entries.len()), item);
                        self.pl_track_order_label = "Urutan Kustom";
                        self.playlist_cache_dirty = true;
                        self.simpan_config();
                    }
                }
                self.pl_drag_src = None;
            }
        }

        if let Some(p) = toggle_fav_path {
            self.toggle_favorite_path(p);
        }
        if let Some(ti) = add_to_pl_idx {
            self.add_to_playlist_track = Some(ti);
        }
        if let Some(ti) = edit_tag_idx {
            self.open_tag_editor(ti);
        }
        if let Some(p) = explorer_path {
            self.open_track_in_explorer(&p, now);
        }
        if let Some(i) = move_to_top {
            if i > 0 && i < self.user_playlists[pl_idx].entries.len() {
                let item = self.user_playlists[pl_idx].entries.remove(i);
                self.user_playlists[pl_idx].entries.insert(0, item);
                self.pl_track_order_label = "Urutan Kustom";
                self.playlist_cache_dirty = true;
                self.simpan_config();
            }
        } else if let Some(i) = move_to_bottom {
            let entries = &mut self.user_playlists[pl_idx].entries;
            if i + 1 < entries.len() {
                let item = entries.remove(i);
                entries.push(item);
                self.pl_track_order_label = "Urutan Kustom";
                self.playlist_cache_dirty = true;
                self.simpan_config();
            }
        } else if let Some(i) = remove_entry {
            self.user_playlists[pl_idx].entries.remove(i);
            self.playlist_cache_dirty = true;
            self.simpan_config();
        } else if let Some(ti) = play_next_idx {
            let insert_at = self.queue_pos.map(|p| p + 1).unwrap_or(0).min(self.play_queue.len());
            self.play_queue.insert(insert_at, ti);
            if let Some(t) = self.playlist.get(ti) {
                self.show_notice(format!("Akan diputar berikutnya: {}", t.judul), now);
            }
        } else if let Some(ti) = add_queue_idx {
            self.play_queue.push(ti);
            if let Some(t) = self.playlist.get(ti) {
                self.show_notice(format!("Ditambahkan ke antrean: {}", t.judul), now);
            }
        } else if let Some(ti) = play_idx {
            self.putar_dengan_konteks(ctx, ti, playable_indices);
        }
    }

    fn apply_effective_volume(&self) {
        self.sink
            .set_volume(if self.muted { 0.0 } else { self.volume });
    }

    fn handle_sleep_timer_and_smtc(&mut self, ctx: &egui::Context, is_playing: bool, now: f64) {
        // 1. Proses event tombol media OS / TWS / Windows 11 Flyout (SMTC)
        while let Some(ev) = self.os_media.as_ref().and_then(|om| om.try_recv()) {
            use souvlaki::{MediaControlEvent, SeekDirection};
            match ev {
                MediaControlEvent::Play => {
                    if self.index_aktif.is_none() || self.sink.is_paused() {
                        self.toggle_play_pause(ctx);
                    }
                }
                MediaControlEvent::Pause => {
                    if self.index_aktif.is_some() && !self.sink.is_paused() {
                        self.sink.pause();
                    }
                }
                MediaControlEvent::Toggle => self.toggle_play_pause(ctx),
                MediaControlEvent::Next => {
                    if let Some(next_idx) = self.hitung_lagu_berikutnya(true) {
                        self.putar_lagu_internal(ctx, next_idx, true);
                    }
                }
                MediaControlEvent::Previous => self.putar_sebelumnya(ctx),
                MediaControlEvent::Stop => {
                    self.sink.pause();
                    let _ = self.sink.try_seek(Duration::ZERO);
                }
                MediaControlEvent::Seek(dir) => {
                    let d = match dir {
                        SeekDirection::Forward => 10.0,
                        SeekDirection::Backward => -10.0,
                    };
                    self.seek_relative(d);
                }
                MediaControlEvent::SeekBy(dir, dur) => {
                    let s = dur.as_secs_f32();
                    self.seek_relative(match dir {
                        SeekDirection::Forward => s,
                        SeekDirection::Backward => -s,
                    });
                }
                MediaControlEvent::SetPosition(pos) => {
                    let _ = self.sink.try_seek(pos.0);
                }
                _ => {}
            }
        }

        // Sinkronkan posisi & status Play/Pause ke Windows SMTC setiap ~450 ms
        if (now - self.last_smtc_sync) >= 0.45 {
            self.last_smtc_sync = now;
            let pos = if self.index_aktif.is_some() {
                self.sink.get_pos()
            } else {
                Duration::ZERO
            };
            let has_track = self.index_aktif.is_some();
            if let Some(om) = self.os_media.as_mut() {
                om.update_playback(has_track, is_playing, pos);
            }
        }

        // 3. System Tray actions
        let tray_actions: Vec<TrayAction> = self
            .tray
            .as_ref()
            .map(|t| t.poll_actions())
            .unwrap_or_default();
        for ta in tray_actions {
            match ta {
                TrayAction::ShowWindow => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                TrayAction::TogglePlay => self.toggle_play_pause(ctx),
                TrayAction::Next => {
                    if let Some(next_idx) = self.hitung_lagu_berikutnya(true) {
                        self.putar_lagu_internal(ctx, next_idx, true);
                    }
                }
                TrayAction::Prev => self.putar_sebelumnya(ctx),
                TrayAction::ToggleMini => {
                    let next = !self.mini_player_mode;
                    self.set_mini_player_mode(ctx, next);
                }
                TrayAction::Quit => {
                    self.simpan_config();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        // 4. A-B Loop Repeat (auto-seek ke titik A saat melewati titik B)
        if is_playing {
            if let (Some(a), Some(b)) = (self.ab_loop_a, self.ab_loop_b) {
                if b > a + 0.2 && self.sedang_seek.is_none() {
                    let cur = self.sink.get_pos().as_secs_f32();
                    if cur >= b {
                        let _ = self.sink.try_seek(Duration::from_secs_f32(a));
                    }
                }
            }
        }

        // 2. Sleep Timer dengan fade-out lembut 10 detik terakhir
        if let Some(until) = self.sleep_until {
            let rem = until - now;
            if rem <= 0.0 {
                self.sleep_until = None;
                self.sleep_end_of_track = false;
                if is_playing {
                    self.sink.pause();
                }
                self.apply_effective_volume();
                self.show_notice("Sleep Timer selesai — musik dijeda".to_string(), now);
            } else if rem <= 10.0 && is_playing && !self.muted {
                let fade = (rem / 10.0) as f32;
                self.sink.set_volume(self.volume * fade.clamp(0.0, 1.0));
            }
        }
    }

    fn putar_dengan_konteks(
        &mut self,
        ctx: &egui::Context,
        track_idx: usize,
        context_tracks: Vec<usize>,
    ) {
        self.capture_playing_source();
        if !context_tracks.is_empty() {
            self.play_queue = context_tracks;
            self.queue_pos = self.play_queue.iter().position(|&i| i == track_idx);
        } else {
            self.play_queue = (0..self.playlist.len()).collect();
            self.queue_pos = Some(track_idx);
        }
        self.shuffle_bag = self
            .play_queue
            .iter()
            .copied()
            .filter(|&i| i != track_idx)
            .collect();
        self.putar_lagu_internal(ctx, track_idx, true);
    }

    fn putar_lagu_internal(&mut self, ctx: &egui::Context, index: usize, record_history: bool) {
        if let Some(prev) = self.index_aktif {
            if record_history && prev != index {
                self.play_history.push(prev);
                if self.play_history.len() > 80 {
                    self.play_history.remove(0);
                }
            }
        }

        let Some(track) = self.playlist.get(index).cloned() else {
            return;
        };

        match SymphoniaFileSource::open(&track.path) {
            Ok(source) => {
                self.sink.clear();
                self.meter.reset();
                self.apply_effective_volume();
                self.sink.set_speed(self.playback_speed);
                let metered = MeterSource::new_with_fade(
                    source,
                    self.meter.clone(),
                    self.dsp_handle.clone(),
                    self.micro_fade_in,
                );
                self.sink.append(metered);
                self.sink.play();

                self.index_aktif = Some(index);
                self.scrobbled_current_track = false;
                self.sedang_seek = None;
                self.ab_loop_a = None;
                self.ab_loop_b = None;
                self.vinyl_swap_anim = 0.0;
                self.np_swipe_dx = 0.0;
                self.np_slide_t = 0.0;
                if let Some(cur) = self.queue_pos {
                    if cur + 1 < self.play_queue.len() && self.play_queue[cur + 1] == index {
                        self.queue_pos = Some(cur + 1);
                    } else if self.repeat == RepeatMode::All
                        && cur + 1 >= self.play_queue.len()
                        && self.play_queue.first() == Some(&index)
                    {
                        self.queue_pos = Some(0);
                    } else if self.play_queue.get(cur).copied() != Some(index) {
                        self.queue_pos = self.play_queue.iter().position(|&i| i == index);
                    }
                } else if let Some(pos) = self.play_queue.iter().position(|&i| i == index) {
                    self.queue_pos = Some(pos);
                }

                // Kelola shuffle bag agar seluruh lagu diputar merata tanpa berulang sebelum siklus baru
                self.shuffle_bag.retain(|&i| i != index);
                if self.shuffle_bag.is_empty() && self.play_queue.len() > 1 {
                    self.shuffle_bag = self
                        .play_queue
                        .iter()
                        .copied()
                        .filter(|&i| i != index)
                        .collect();
                }
                self.sync_replay_gain_for_active();
                if record_history {
                    *self.play_counts.entry(track.path.clone()).or_insert(0) += 1;
                    self.stats_cache_dirty = true;
                }

                // Cover art, ambient blur, warna dominan, & lirik dimuat penuh di background thread (0-stall UI)
                self.lrc_rx = None;
                self.smtc_cover_url = None;
                if let Some(om) = self.os_media.as_mut() {
                    om.update_metadata(&track.judul, &track.artis, &track.album, track.durasi, None);
                    om.update_playback(true, true, Duration::ZERO);
                }
                self.lyrics = LyricsData::default();
                self.reset_lyrics_overlays();
                self.lyrics_scroll_y = 0.0;
                self.lyrics_target_y = 0.0;
                self.lyrics_manual_until = 0.0;
                self.lyric_anim_active = None;
                self.lyric_anim_prev = None;
                self.lyric_slide_t = 1.0;
                self.lyric_slide_dir = 1.0;
                self.lyric_focus_smooth = -1.0;
                self.art_rx = Some(spawn_now_playing_art(track.path.clone(), ctx.clone()));

                self.recently_played.retain(|p| p != &track.path);
                self.recently_played.insert(0, track.path.clone());
                if self.recently_played.len() > 60 {
                    self.recently_played.truncate(60);
                }
                if self.tab_aktif == NavTab::Riwayat {
                    self.cache_dirty = true;
                }
                self.simpan_config();

                self.status = format!(
                    "{} — {} [{}]",
                    track.artis, track.judul, track.tech_spec_short
                );
            }
            Err(err) => {
                let msg = format!("{} ({})", err, track.nama_file);
                self.status = msg.clone();
                self.show_notice(msg, ctx.input(|i| i.time));
            }
        }
    }

    fn toggle_play_pause(&mut self, ctx: &egui::Context) {
        if self.index_aktif.is_none() {
            if let Some(&first) = self.cached_visible_tracks.first() {
                let q = self.cached_visible_tracks.clone();
                self.putar_dengan_konteks(ctx, first, q);
            } else if !self.playlist.is_empty() {
                let q = (0..self.playlist.len()).collect();
                self.putar_dengan_konteks(ctx, 0, q);
            }
        } else if self.sink.is_paused() {
            self.sink.play();
        } else {
            self.sink.pause();
        }
    }

    fn toggle_favorite_path(&mut self, path: PathBuf) {
        if !self.favorites.remove(&path) {
            self.favorites.insert(path);
        }
        if self.tab_aktif == NavTab::Favorit {
            self.cache_dirty = true;
        }
        self.simpan_config();
    }

    fn hitung_lagu_berikutnya(&self, manual_next: bool) -> Option<usize> {
        let idx = self.index_aktif?;

        if !manual_next && self.repeat == RepeatMode::One {
            return Some(idx);
        }

        let queue = if !self.play_queue.is_empty() {
            &self.play_queue
        } else {
            return None;
        };

        let total = queue.len();
        if total == 0 {
            return None;
        }

        if self.shuffle {
            if total == 1 {
                return if self.repeat == RepeatMode::All || manual_next {
                    Some(queue[0])
                } else {
                    None
                };
            }
            if !self.shuffle_bag.is_empty() {
                return Some(self.shuffle_bag[fastrand::usize(0..self.shuffle_bag.len())]);
            }
            if self.repeat != RepeatMode::All && !manual_next {
                return None;
            }
            let mut pick = queue[fastrand::usize(0..total)];
            let mut tries = 0;
            while pick == idx && tries < 8 {
                pick = queue[fastrand::usize(0..total)];
                tries += 1;
            }
            return Some(pick);
        }

        let cur_pos = self
            .queue_pos
            .or_else(|| queue.iter().position(|&i| i == idx))
            .unwrap_or(0);

        if cur_pos + 1 < total {
            Some(queue[cur_pos + 1])
        } else if self.repeat == RepeatMode::All {
            Some(queue[0])
        } else {
            None
        }
    }

    fn putar_sebelumnya(&mut self, ctx: &egui::Context) {
        if self.index_aktif.is_none() {
            return;
        }
        if self.sink.get_pos().as_secs_f32() > 3.0 {
            let _ = self.sink.try_seek(Duration::ZERO);
            return;
        }

        if let Some(prev_idx) = self.play_history.pop() {
            if prev_idx < self.playlist.len() {
                self.putar_lagu_internal(ctx, prev_idx, false);
                return;
            }
        }

        if let Some(pos) = self.queue_pos {
            if pos > 0 {
                let target = self.play_queue[pos - 1];
                self.putar_lagu_internal(ctx, target, false);
                return;
            } else if self.repeat == RepeatMode::All && !self.play_queue.is_empty() {
                let target = *self.play_queue.last().unwrap();
                self.putar_lagu_internal(ctx, target, false);
                return;
            }
        }

        let _ = self.sink.try_seek(Duration::ZERO);
    }

    fn seek_relative(&mut self, delta_sec: f32) {
        let Some(track) = self.index_aktif.and_then(|i| self.playlist.get(i)) else {
            return;
        };
        let total = track.durasi.as_secs_f32().max(0.1);
        let current = self.sink.get_pos().as_secs_f32();
        let target = (current + delta_sec).clamp(0.0, total);
        let _ = self.sink.try_seek(Duration::from_secs_f32(target));
    }

    fn rebuild_view_cache_if_needed(&mut self) {
        if !self.cache_dirty {
            return;
        }
        self.cache_dirty = false;
        self.cached_rows.clear();
        self.cached_groups.clear();
        self.cached_visible_tracks.clear();

        if self.playlist.is_empty() || self.tab_aktif == NavTab::NowPlaying {
            return;
        }

        let query = self.cari.trim().to_lowercase();
        let is_group_grid = matches!(
            self.tab_aktif,
            NavTab::Folder | NavTab::Artis | NavTab::Album | NavTab::Genre
        ) && self.grup_dipilih.is_none();

        if is_group_grid {
            struct Acc {
                display_name: String,
                count: usize,
                hires: usize,
                sample_path: PathBuf,
                sub_items: HashSet<String>,
            }
            let mut map: BTreeMap<String, Acc> = BTreeMap::new();

            for track in &self.playlist {
                let raw_name = match self.tab_aktif {
                    NavTab::Folder => track.folder_induk.trim(),
                    NavTab::Artis => track.artis.trim(),
                    NavTab::Album => track.album.trim(),
                    NavTab::Genre => track.genre.trim(),
                    _ => unreachable!(),
                };
                let norm_key = raw_name.to_lowercase();

                if !query.is_empty() && !norm_key.contains(&query) {
                    continue;
                }

                let entry = map.entry(norm_key).or_insert_with(|| Acc {
                    display_name: raw_name.to_string(),
                    count: 0,
                    hires: 0,
                    sample_path: track.path.clone(),
                    sub_items: HashSet::new(),
                });
                entry.count += 1;
                if track.quality == QualityTier::HiRes {
                    entry.hires += 1;
                }
                match self.tab_aktif {
                    NavTab::Artis => {
                        entry.sub_items.insert(track.album.trim().to_lowercase());
                    }
                    NavTab::Album => {
                        entry.sub_items.insert(track.artis.trim().to_string());
                    }
                    NavTab::Folder | NavTab::Genre => {
                        entry.sub_items.insert(track.artis.trim().to_lowercase());
                    }
                    _ => {}
                }
            }

            for (_norm, acc) in map {
                let tracks_word = tr(self.language, "lagu", "tracks");
                let subtitle = match self.tab_aktif {
                    NavTab::Artis => format!(
                        "{} {} • {} {}",
                        acc.sub_items.len(),
                        tr(self.language, "album", "albums"),
                        acc.count,
                        tracks_word
                    ),
                    NavTab::Album => {
                        let first_artist = acc
                            .sub_items
                            .iter()
                            .next()
                            .cloned()
                            .unwrap_or_else(|| "Various Artists".to_string());
                        if acc.sub_items.len() > 1 {
                            format!("Various Artists • {} {}", acc.count, tracks_word)
                        } else {
                            format!("{} • {} {}", first_artist, acc.count, tracks_word)
                        }
                    }
                    _ => format!("{} {}", acc.count, tracks_word),
                };

                self.cached_groups.push(GroupCard {
                    name: acc.display_name,
                    subtitle,
                    hi_res_count: acc.hires,
                    sample_track_path: acc.sample_path,
                });
            }
            return;
        }

        let mut candidate_indices: Vec<usize> = Vec::new();

        if self.tab_aktif == NavTab::Riwayat {
            let path_to_idx: HashMap<&PathBuf, usize> = self
                .playlist
                .iter()
                .enumerate()
                .map(|(i, t)| (&t.path, i))
                .collect();
            for p in &self.recently_played {
                if let Some(&idx) = path_to_idx.get(p) {
                    if query.is_empty() || self.playlist[idx].search_key.contains(&query) {
                        candidate_indices.push(idx);
                    }
                }
            }
        } else {
            for (i, track) in self.playlist.iter().enumerate() {
                if self.tab_aktif == NavTab::Favorit && !self.favorites.contains(&track.path) {
                    continue;
                }
                if let Some(grup) = &self.grup_dipilih {
                    let g_low = grup.trim().to_lowercase();
                    let cocok = match self.tab_aktif {
                        NavTab::Folder => track.folder_induk.trim().to_lowercase() == g_low,
                        NavTab::Artis => track.artis.trim().to_lowercase() == g_low,
                        NavTab::Album => track.album.trim().to_lowercase() == g_low,
                        NavTab::Genre => track.genre.trim().to_lowercase() == g_low,
                        _ => true,
                    };
                    if !cocok {
                        continue;
                    }
                }
                if !query.is_empty() && !track.search_key.contains(&query) {
                    continue;
                }
                candidate_indices.push(i);
            }
        }

        self.cached_visible_tracks = candidate_indices.clone();
        self.cached_visible_total_secs = candidate_indices
            .iter()
            .filter_map(|&i| self.playlist.get(i))
            .map(|t| t.durasi.as_secs())
            .sum();

        let show_artist_headers = self.tab_aktif != NavTab::Riwayat
            && matches!(self.sort_by, SortBy::Artis | SortBy::ArtisAlbum)
            && !(self.tab_aktif == NavTab::Artis && self.grup_dipilih.is_some());
        let show_album_headers = self.tab_aktif != NavTab::Riwayat
            && matches!(self.sort_by, SortBy::Album | SortBy::ArtisAlbum)
            && !(self.tab_aktif == NavTab::Album && self.grup_dipilih.is_some());

        let mut artist_counts: HashMap<String, usize> = HashMap::new();
        let mut album_counts: HashMap<String, usize> = HashMap::new();
        if show_artist_headers || show_album_headers {
            for &idx in &candidate_indices {
                let t = &self.playlist[idx];
                if show_artist_headers {
                    *artist_counts
                        .entry(format!("a:{}", t.artis_low))
                        .or_insert(0) += 1;
                }
                if show_album_headers {
                    let ak = if show_artist_headers {
                        format!("alb:{}:{}", t.artis_low, t.album_low)
                    } else {
                        format!("alb:{}", t.album_low)
                    };
                    *album_counts.entry(ak).or_insert(0) += 1;
                }
            }
        }

        let mut last_artist: Option<String> = None;
        let mut last_album: Option<String> = None;
        let mut artist_num = 0usize;
        let mut album_num = 0usize;
        let mut song_num = 0usize;
        let mut flat_num = 0usize;

        for idx in candidate_indices {
            let track = &self.playlist[idx];
            flat_num += 1;

            let artist_key = format!("a:{}", track.artis_low);
            if show_artist_headers {
                if last_artist.as_deref() != Some(track.artis_low.as_str()) {
                    artist_num += 1;
                    album_num = 0;
                    song_num = 0;
                    let collapsed = self.grup_tersembunyi.contains(&artist_key);
                    self.cached_rows.push(DisplayRow::ArtistHeader {
                        key: artist_key.clone(),
                        label: format!("{}. {}", artist_num, track.artis),
                        count: artist_counts.get(&artist_key).copied().unwrap_or(0),
                        collapsed,
                    });
                    last_artist = Some(track.artis_low.clone());
                    last_album = None;
                }
                if self.grup_tersembunyi.contains(&artist_key) {
                    continue;
                }
            }

            let album_key = if show_artist_headers {
                format!("alb:{}:{}", track.artis_low, track.album_low)
            } else {
                format!("alb:{}", track.album_low)
            };

            if show_album_headers {
                if last_album.as_deref() != Some(track.album_low.as_str()) {
                    album_num += 1;
                    song_num = 0;
                    let collapsed = self.grup_tersembunyi.contains(&album_key);
                    let label = if show_artist_headers {
                        format!("{}.{}. {}", artist_num, album_num, track.album)
                    } else {
                        format!("{}. {}", album_num, track.album)
                    };
                    self.cached_rows.push(DisplayRow::AlbumHeader {
                        key: album_key.clone(),
                        label,
                        count: album_counts.get(&album_key).copied().unwrap_or(0),
                        indent: if show_artist_headers { 16.0 } else { 0.0 },
                        collapsed,
                    });
                    last_album = Some(track.album_low.clone());
                }
                if self.grup_tersembunyi.contains(&album_key) {
                    continue;
                }
            }

            song_num += 1;
            let (number_str, show_artist, indent) = match (show_artist_headers, show_album_headers)
            {
                (true, true) => (
                    format!("{:02}", track.track_number.unwrap_or(song_num as u32)),
                    false,
                    28.0,
                ),
                (true, false) => (format!("{:02}", song_num), false, 16.0),
                (false, true) => (
                    format!("{:02}", track.track_number.unwrap_or(song_num as u32)),
                    !(self.tab_aktif == NavTab::Artis && self.grup_dipilih.is_some()),
                    16.0,
                ),
                (false, false) => (format!("{:02}", flat_num), true, 0.0),
            };

            self.cached_rows.push(DisplayRow::TrackRow {
                track_idx: idx,
                number_str,
                show_artist,
                indent,
            });
        }
    }

    fn update_visual_telemetry(&mut self, ctx: &egui::Context, is_playing: bool) {
        let now = ctx.input(|i| i.time);
        let dt = ((now - self.last_frame_time) as f32).clamp(0.001, 0.08);
        self.last_frame_time = now;

        if is_playing {
            self.listen_acc_sec += dt;
            if self.listen_acc_sec >= 1.0 {
                let add = self.listen_acc_sec.floor() as u64;
                self.listen_acc_sec -= add as f32;
                self.total_listening_secs += add;
                if self.total_listening_secs.saturating_sub(self.last_listen_save_secs) >= 60 {
                    self.last_listen_save_secs = self.total_listening_secs;
                    self.simpan_config();
                }
            }
        }

        // Morph halus gelombang progress bar One UI & posisi tonearm vinyl
        if self.vinyl_swap_anim < 1.0 {
            self.vinyl_swap_anim = (self.vinyl_swap_anim + dt / 0.65).min(1.0);
        }
        if self.np_slide_t < 1.0 {
            self.np_slide_t = (self.np_slide_t + dt / 0.28).min(1.0);
        }
        if !ctx.input(|i| i.pointer.primary_down()) && self.np_swipe_dx.abs() > 0.01 {
            self.np_swipe_dx *= (1.0 - (12.0 * dt).min(1.0)).max(0.0);
            if self.np_swipe_dx.abs() < 0.5 {
                self.np_swipe_dx = 0.0;
            }
        }
        let target_wave = if is_playing && self.enable_seek_wave { 1.0 } else { 0.0 };
        self.seek_wave_amp += (target_wave - self.seek_wave_amp) * (8.5 * dt).min(1.0);
        if (target_wave - self.seek_wave_amp).abs() < 0.01 {
            self.seek_wave_amp = target_wave;
        }
        self.vinyl_arm_pos += (target_wave - self.vinyl_arm_pos) * (6.2 * dt).min(1.0);
        if (target_wave - self.vinyl_arm_pos).abs() < 0.005 {
            self.vinyl_arm_pos = target_wave;
        }

        // Animasi cross-fade background ambient (~720ms) & cover album (~420ms)
        if self.bg_fade < 1.0 {
            self.bg_fade = (self.bg_fade + dt / 0.72).min(1.0);
            if self.bg_fade >= 1.0 {
                self.bg_blur_prev = None;
                self.art_color_prev = None;
            }
        }
        if self.art_fade < 1.0 {
            self.art_fade = (self.art_fade + dt / 0.42).min(1.0);
            if self.art_fade >= 1.0 {
                self.album_art_prev = None;
            }
        }

        // Animasi spring-ease untuk zoom tampilan & transisi perpindahan view
        let target_zoom = self.list_view_mode.index() as f32;
        let z_diff = target_zoom - self.view_zoom_visual;
        if z_diff.abs() < 0.004 {
            self.view_zoom_visual = target_zoom;
        } else {
            self.view_zoom_visual += z_diff * (10.5 * dt).min(1.0);
        }

        if self.view_transition < 1.0 {
            self.view_transition = (self.view_transition + dt / 0.24).min(1.0);
        }

        // Animasi geser (slide + smooth focus) untuk lirik tersinkron
        if self.lyrics.is_synced && !self.lyrics.is_empty() && self.index_aktif.is_some() {
            let pos_sec = self
                .sedang_seek
                .unwrap_or_else(|| self.sink.get_pos().as_secs_f32())
                + self.current_lyrics_offset();
            let cur_idx = self.lyrics.active_line_index(pos_sec);
            if cur_idx != self.lyric_anim_active {
                self.lyric_slide_dir = match (self.lyric_anim_active, cur_idx) {
                    (Some(old), Some(new)) if new < old => -1.0,
                    (Some(_), None) => -1.0,
                    _ => 1.0,
                };
                self.lyric_anim_prev = self.lyric_anim_active;
                self.lyric_anim_active = cur_idx;
                self.lyric_slide_t = 0.0;
            }
            if self.lyric_slide_t < 1.0 {
                self.lyric_slide_t = (self.lyric_slide_t + dt / 0.44).min(1.0);
            }
            let target_focus = cur_idx.map(|i| i as f32).unwrap_or(-1.0);
            let f_diff = target_focus - self.lyric_focus_smooth;
            if f_diff.abs() < 0.004 || f_diff.abs() > 6.0 {
                self.lyric_focus_smooth = target_focus;
            } else {
                self.lyric_focus_smooth += f_diff * (9.5 * dt).min(1.0);
            }
        } else {
            self.lyric_slide_t = 1.0;
        }

        // Fade-in / fade-out halus untuk Glass Toast indikator zoom
        let toast_target = if now < self.zoom_toast_until {
            1.0
        } else {
            0.0
        };
        let toast_speed = if toast_target > self.zoom_toast_alpha {
            14.0
        } else {
            6.5
        };
        self.zoom_toast_alpha +=
            (toast_target - self.zoom_toast_alpha) * (toast_speed * dt).min(1.0);
        if (toast_target - self.zoom_toast_alpha).abs() < 0.01 {
            self.zoom_toast_alpha = toast_target;
        }

        if is_playing {
            let need_spectrum = !self.mini_player_mode
                && self.tab_aktif == NavTab::NowPlaying
                && matches!(
                    self.now_playing_mode,
                    NowPlayingMode::Cover
                        | NowPlayingMode::Vinyl
                        | NowPlayingMode::VuMeter
                        | NowPlayingMode::Spectrum
                );
            let snap = self.meter.snapshot(need_spectrum);
            let gain = if self.muted {
                0.0
            } else {
                (self.volume.clamp(0.2, 1.5)).powf(0.45)
            };

            let target_l = ((snap.left_rms * 1.9 + snap.left_peak * 0.35) * gain).clamp(0.0, 1.0);
            let target_r = ((snap.right_rms * 1.9 + snap.right_peak * 0.35) * gain).clamp(0.0, 1.0);

            let alpha_l = if target_l > self.vu_left {
                14.0 * dt
            } else {
                5.5 * dt
            };
            let alpha_r = if target_r > self.vu_right {
                14.0 * dt
            } else {
                5.5 * dt
            };
            self.vu_left += (target_l - self.vu_left) * alpha_l.min(1.0);
            self.vu_right += (target_r - self.vu_right) * alpha_r.min(1.0);

            for i in 0..SPECTRUM_BANDS {
                let target = (snap.bands[i] * gain).clamp(0.0, 1.0);
                let rate = if target > self.spec_smooth[i] {
                    18.0 * dt
                } else {
                    7.5 * dt
                };
                self.spec_smooth[i] += (target - self.spec_smooth[i]) * rate.min(1.0);
                if self.spec_smooth[i] >= self.spec_peaks[i] {
                    self.spec_peaks[i] = self.spec_smooth[i];
                } else {
                    self.spec_peaks[i] = (self.spec_peaks[i] - 0.45 * dt).max(self.spec_smooth[i]);
                }
            }

            let spin_boost = 1.0 + (1.0 - self.vinyl_swap_anim) * 3.8;
            self.vinyl_angle = (self.vinyl_angle + dt * 1.15 * spin_boost) % std::f32::consts::TAU;
        } else {
            let decay = (6.0 * dt).min(1.0);
            self.vu_left *= 1.0 - decay;
            self.vu_right *= 1.0 - decay;
            for i in 0..SPECTRUM_BANDS {
                self.spec_smooth[i] *= 1.0 - decay;
                self.spec_peaks[i] *= 1.0 - decay * 0.7;
            }
        }
    }

    fn current_ambient_color(&self) -> egui::Color32 {
        let fallback = self.accent.primary();
        let prev = self.art_color_prev.unwrap_or(fallback);
        let curr = self.art_color_curr.unwrap_or(fallback);
        lerp_color32(prev, curr, smoothstep(self.bg_fade))
    }

    fn peek_up_next(&self) -> Option<usize> {
        let idx = self.index_aktif?;
        if self.shuffle || self.play_queue.is_empty() {
            return None;
        }
        let cur_pos = self
            .queue_pos
            .or_else(|| self.play_queue.iter().position(|&i| i == idx))
            .unwrap_or(0);
        if cur_pos + 1 < self.play_queue.len() {
            Some(self.play_queue[cur_pos + 1])
        } else if self.repeat == RepeatMode::All {
            Some(self.play_queue[0])
        } else {
            None
        }
    }

    fn render_now_playing(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        is_playing: bool,
        pal: &ThemePalette,
    ) {
        let acc_fill = self.accent.fill_accent(pal.mode);
        let acc_txt = self.accent.text_accent(pal.mode);
        let time_now = ui.input(|i| i.time);
        let ambient_col = self.current_ambient_color();
        let audio_energy = ((self.vu_left + self.vu_right) * 0.5).clamp(0.0, 1.0);

        // Info posisi antrean untuk badge header
        let queue_badge = self.index_aktif.and_then(|idx| {
            if self.play_queue.is_empty() {
                None
            } else {
                let pos = self
                    .queue_pos
                    .or_else(|| self.play_queue.iter().position(|&i| i == idx))
                    .map(|p| p + 1)
                    .unwrap_or(1);
                Some(format!("{} / {}", pos, self.play_queue.len()))
            }
        });

        // --- TOP HEADER BAR: STATUS LIVE + POSISI ANTREAN (kiri) + MODE SWITCHER GLASS PILL (kanan) ---
        if !self.is_fullscreen {
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 32.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = SPACE_SM;

                // Titik status live berdenyut lembut saat lagu diputar
                let (dot_r, _) =
                    ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                let dc = dot_r.center();
                if is_playing {
                    let pulse = 0.5 + 0.5 * ((time_now as f32) * 3.4).sin();
                    let halo_a = (44.0 + pulse * 42.0) as u8;
                    ui.painter().circle_filled(
                        dc,
                        5.8 + pulse * 1.4,
                        egui::Color32::from_rgba_unmultiplied(
                            acc_fill.r(),
                            acc_fill.g(),
                            acc_fill.b(),
                            halo_a,
                        ),
                    );
                    ui.painter().circle_filled(dc, 3.4, acc_fill);
                } else {
                    ui.painter().circle_filled(dc, 3.2, pal.text_muted);
                }

                ui.label(
                    egui::RichText::new("NOW PLAYING")
                        .strong()
                        .size(11.0)
                        .color(if is_playing {
                            pal.text_primary
                        } else {
                            pal.text_muted
                        }),
                );

                if let Some(qb) = &queue_badge {
                    egui::Frame::none()
                        .fill(pal.glass_card)
                        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                        .rounding(egui::Rounding::same(9.0))
                        .inner_margin(egui::Margin::symmetric(8.0, 2.0))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(qb)
                                    .monospace()
                                    .size(10.0)
                                    .color(pal.text_secondary),
                            );
                        });
                }

                if self.shuffle {
                    egui::Frame::none()
                        .fill(self.accent.soft_bg(pal.mode))
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            self.accent.border_tint(pal.mode),
                        ))
                        .rounding(egui::Rounding::same(9.0))
                        .inner_margin(egui::Margin::symmetric(7.0, 2.0))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(tr(self.language, "ACAK", "SHUFFLE"))
                                    .strong()
                                    .size(9.5)
                                    .color(acc_txt),
                            );
                        });
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ramp_fullscreen_button(
                        ui,
                        self.is_fullscreen,
                        self.accent,
                        pal,
                        self.language,
                    )
                    .clicked()
                    {
                        self.set_fullscreen(ctx, !self.is_fullscreen, time_now);
                    }
                    let pill_resp = egui::Frame::none()
                        .fill(pal.glass_pill)
                        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                        .rounding(egui::Rounding::same(16.0))
                        .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for mode in NowPlayingMode::ALL.into_iter().rev() {
                                let active = self.now_playing_mode == mode;
                                let btn = egui::Button::new(
                                    egui::RichText::new(mode.label_lang(self.language))
                                        .size(11.5)
                                        .strong()
                                        .color(if active {
                                            pal.text_on_accent
                                        } else {
                                            pal.text_secondary
                                        }),
                                )
                                .fill(if active {
                                    acc_fill
                                } else {
                                    egui::Color32::TRANSPARENT
                                })
                                .stroke(egui::Stroke::NONE)
                                .rounding(egui::Rounding::same(12.0));

                                if ui.add(btn).clicked() && self.now_playing_mode != mode {
                                    self.now_playing_mode = mode;
                                    self.view_transition = 0.0;
                                    self.simpan_config();
                                }
                            }
                        });
                    paint_glass_specular_top(ui.painter(), pill_resp.response.rect, 16.0, pal);
                });
            },
        );

        ui.add_space(SPACE_MD);
        }

        let Some(active_idx) = self.index_aktif else {
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new("RAMP Audio Player")
                            .strong()
                            .size(26.0)
                            .color(pal.text_primary),
                    );
                    ui.add_space(SPACE_SM);
                    ui.label(
                        egui::RichText::new(&self.status)
                            .size(13.5)
                            .color(pal.text_secondary),
                    );
                    ui.add_space(SPACE_LG);
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(tr(
                                    self.language,
                                    "Jelajahi Pustaka Lagu",
                                    "Browse Music Library",
                                ))
                                    .strong()
                                    .color(pal.text_on_accent),
                            )
                            .fill(acc_fill)
                            .rounding(egui::Rounding::same(18.0)),
                        )
                        .clicked()
                    {
                        self.tab_aktif = NavTab::SemuaLagu;
                        self.cache_dirty = true;
                    }
                });
            });
            return;
        };

        let Some(track) = self.playlist.get(active_idx).cloned() else {
            return;
        };

        let up_next: Option<(usize, Track)> = self
            .peek_up_next()
            .and_then(|ni| self.playlist.get(ni).cloned().map(|t| (ni, t)));
        let is_fav = self.favorites.contains(&track.path);
        let pos_sec = self
            .sedang_seek
            .unwrap_or_else(|| self.sink.get_pos().as_secs_f32())
            + self.current_lyrics_offset();
        let active_lyric_idx = self.lyrics.active_line_index(pos_sec);
        let has_synced_lyrics = self.lyrics.is_synced && !self.lyrics.is_empty();

        // Aksi tunda agar tidak bentrok dengan borrow UI
        let mut do_toggle_play = false;
        let mut do_skip_next = false;
        let mut do_skip_prev = false;
        let mut do_toggle_fav = false;
        let mut do_open_add_playlist = false;
        let mut do_toggle_eq = false;
        let mut do_toggle_queue = false;
        let mut switch_mode: Option<NowPlayingMode> = None;
        let mut jump_artist: Option<String> = None;
        let mut jump_album: Option<String> = None;
        let mut play_up_next_idx: Option<usize> = None;
        let mut play_random_next = false;
        let mut seek_to_lyric: Option<f32> = None;

        let avail = ui.available_size();
        let wide_stage = avail.x >= 760.0;

        match self.now_playing_mode {
            NowPlayingMode::Cover => {
                if wide_stage {
                    let stage_gap = 32.0;
                    let max_stage_w = avail.x.min(1120.0);
                    let side_pad = ((avail.x - max_stage_w) * 0.5).max(8.0);
                    let left_w = (max_stage_w * 0.43).clamp(260.0, 390.0);
                    let right_w = (max_stage_w - left_w - stage_gap).max(320.0);
                    let art_side = (left_w - 16.0).min(avail.y * 0.72).clamp(220.0, 344.0);

                    let show_mini_lyric = has_synced_lyrics && avail.y >= 410.0;
                    let spec_h = if avail.y >= 470.0 { 76.0 } else { 56.0 };

                    // Hitung tinggi konten kanan agar sejajar indah di tengah vertikal
                    let est_right_h = 26.0
                        + 38.0
                        + 22.0
                        + 14.0
                        + 30.0
                        + 14.0
                        + 48.0
                        + 14.0
                        + if show_mini_lyric { 68.0 } else { 0.0 }
                        + spec_h
                        + 12.0
                        + 48.0;
                    let stage_h = art_side.max(est_right_h).min(avail.y);
                    let top_pad = ((avail.y - stage_h) * 0.46).max(4.0);

                    ui.add_space(top_pad);

                    ui.allocate_ui_with_layout(
                        egui::vec2(avail.x, (avail.y - top_pad).max(160.0)),
                        egui::Layout::left_to_right(egui::Align::TOP),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.add_space(side_pad);

                            // === KOLOM KIRI: HERO ALBUM ARTWORK + DYNAMIC AMBIENT HALO ===
                            ui.allocate_ui_with_layout(
                                egui::vec2(left_w, stage_h),
                                egui::Layout::top_down(egui::Align::Center),
                                |ui| {
                                    let art_top = ((stage_h - art_side) * 0.46).max(0.0);
                                    ui.add_space(art_top);

                                    match self.render_np_hero_art(
                                        ui,
                                        art_side,
                                        is_playing,
                                        ambient_col,
                                        audio_energy,
                                        pal,
                                    ) {
                                        CoverGesture::TogglePlay => do_toggle_play = true,
                                        CoverGesture::Next => do_skip_next = true,
                                        CoverGesture::Prev => do_skip_prev = true,
                                        CoverGesture::None => {}
                                    }
                                },
                            );

                            ui.add_space(stage_gap);

                            // === KOLOM KANAN: STUDIO DECK (META + AKSI + TELEMETRI + MINI LIRIK + SPECTRUM + UP NEXT) ===
                            ui.allocate_ui_with_layout(
                                egui::vec2(right_w, stage_h),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    let deck_top = ((stage_h - est_right_h) * 0.46).max(0.0);
                                    ui.add_space(deck_top);

                                    // 1. Eyebrow: Quality Badge + Clickable Album Chip + Year
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = SPACE_SM;
                                        ramp_quality_badge(ui, track.quality, pal, false);

                                        let alb_resp = ui.add(
                                            egui::Button::new(
                                                egui::RichText::new(&track.album)
                                                    .size(11.5)
                                                    .color(pal.text_secondary),
                                            )
                                            .fill(pal.glass_card)
                                            .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                            .rounding(egui::Rounding::same(10.0)),
                                        );
                                        if alb_resp
                                            .on_hover_text(tr(
                                self.language,
                                "Buka halaman Album ini di pustaka",
                                "Open this Album in the library",
                            ))
                                            .clicked()
                                        {
                                            jump_album = Some(track.album.clone());
                                        }

                                        if let Some(yr) = track.tahun {
                                            ui.label(
                                                egui::RichText::new(format!("•  {}", yr))
                                                    .size(11.5)
                                                    .color(pal.text_muted),
                                            );
                                        }
                                    });

                                    ui.add_space(10.0);

                                    // 2. Hero Title
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&track.judul)
                                                .strong()
                                                .size(27.0)
                                                .color(pal.text_primary),
                                        )
                                        .wrap(),
                                    );

                                    ui.add_space(4.0);

                                    // 3. Clickable Artist Link
                                    let art_lbl = ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&track.artis)
                                                .size(15.0)
                                                .color(acc_txt),
                                        )
                                        .sense(egui::Sense::click())
                                        .truncate(),
                                    );
                                    if art_lbl.hovered() {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                    if art_lbl
                                        .on_hover_text(tr(
                                self.language,
                                "Buka daftar lagu Artis ini",
                                "Open this Artist's tracks",
                            ))
                                        .clicked()
                                    {
                                        jump_artist = Some(track.artis.clone());
                                    }

                                    ui.add_space(14.0);

                                    // 4. Quick Action Glass Pill Row
                                    self.render_np_quick_actions(
                                        ui,
                                        is_fav,
                                        has_synced_lyrics,
                                        pal,
                                        &mut do_toggle_fav,
                                        &mut do_open_add_playlist,
                                        &mut do_toggle_eq,
                                        &mut do_toggle_queue,
                                        &mut switch_mode,
                                    );

                                    ui.add_space(14.0);

                                    // 5. Audiophile Signal Chain Bento (4 Kartu Kaca Presisi)
                                    self.render_np_telemetry_bento(ui, &track, right_w, pal);

                                    ui.add_space(12.0);

                                    // 6. Live Mini-Lyric Preview Card (jika ada lirik tersinkron)
                                    if show_mini_lyric {
                                        if self.render_np_mini_lyric_card(
                                            ui,
                                            right_w,
                                            active_lyric_idx,
                                            pos_sec,
                                            pal,
                                        ) {
                                            switch_mode = Some(NowPlayingMode::Lyrics);
                                        }
                                        ui.add_space(12.0);
                                    }

                                    // 7. Luminous 16-Band Spectrum Visualizer
                                    ramp_spectrum_visualizer(
                                        ui,
                                        &self.spec_smooth,
                                        &self.spec_peaks,
                                        right_w,
                                        spec_h,
                                        is_playing,
                                        time_now,
                                        Some(ambient_col),
                                        self.accent,
                                        pal,
                                    );

                                    ui.add_space(12.0);

                                    // 8. Up Next ("Berikutnya") Glass Card
                                    self.render_np_up_next_card(
                                        ui,
                                        right_w,
                                        up_next.as_ref(),
                                        pal,
                                        &mut play_up_next_idx,
                                        &mut play_random_next,
                                    );
                                },
                            );
                        },
                    );
                } else {
                    // Mode jendela sempit: tata letak vertikal terpusat yang elegan
                    let art_side = (avail.y * 0.42).clamp(160.0, 250.0);
                    let spec_h = 62.0;
                    let content_h = art_side + 16.0 + 30.0 + 22.0 + 36.0 + 30.0 + 16.0 + spec_h;
                    let top_pad = ((avail.y - content_h) * 0.42).max(SPACE_SM);

                    ui.vertical_centered(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add_space(top_pad);

                        match self.render_np_hero_art(
                            ui,
                            art_side,
                            is_playing,
                            ambient_col,
                            audio_energy,
                            pal,
                        ) {
                            CoverGesture::TogglePlay => do_toggle_play = true,
                            CoverGesture::Next => do_skip_next = true,
                            CoverGesture::Prev => do_skip_prev = true,
                            CoverGesture::None => {}
                        }

                        ui.add_space(SPACE_LG);
                        self.render_now_playing_meta(ui, &track, pal);
                        ui.add_space(SPACE_MD);

                        ui.allocate_ui_with_layout(
                            egui::vec2(avail.x.min(460.0), 30.0),
                            egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                            |ui| {
                                self.render_np_quick_actions(
                                    ui,
                                    is_fav,
                                    has_synced_lyrics,
                                    pal,
                                    &mut do_toggle_fav,
                                    &mut do_open_add_playlist,
                                    &mut do_toggle_eq,
                                    &mut do_toggle_queue,
                                    &mut switch_mode,
                                );
                            },
                        );

                        ui.add_space(SPACE_MD);
                        let spec_w = (avail.x * 0.88).clamp(240.0, 480.0);
                        ramp_spectrum_visualizer(
                            ui,
                            &self.spec_smooth,
                            &self.spec_peaks,
                            spec_w,
                            spec_h,
                            is_playing,
                            time_now,
                            Some(ambient_col),
                            self.accent,
                            pal,
                        );
                    });
                }
            }

            NowPlayingMode::Vinyl => {
                let show_mini_lyric = has_synced_lyrics && !self.lyrics.is_empty();
                if wide_stage {
                    let stage_gap = 28.0;
                    let max_stage_w = avail.x.min(1180.0);
                    let side_pad = ((avail.x - max_stage_w) * 0.5).max(8.0);
                    let left_w = (max_stage_w * 0.48).clamp(300.0, 465.0);
                    let right_w = (max_stage_w - left_w - stage_gap).max(310.0);
                    let deck_size = (left_w - 4.0).min(avail.y * 0.88).clamp(280.0, 450.0);

                    let vinyl_lyric_h = if show_mini_lyric { 62.0 } else { 0.0 };
                    let vinyl_spec_h = if show_mini_lyric { 52.0 } else { 64.0 };
                    let est_right_h = 26.0
                        + 38.0
                        + 22.0
                        + 14.0
                        + 30.0
                        + 14.0
                        + 48.0
                        + vinyl_lyric_h
                        + 12.0
                        + vinyl_spec_h
                        + 12.0
                        + 48.0;
                    let stage_h = deck_size.max(est_right_h).min(avail.y);
                    let top_pad = ((avail.y - stage_h) * 0.46).max(4.0);

                    ui.add_space(top_pad);
                    ui.allocate_ui_with_layout(
                        egui::vec2(avail.x, (avail.y - top_pad).max(160.0)),
                        egui::Layout::left_to_right(egui::Align::TOP),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.add_space(side_pad);

                            // Kiri: Turntable Vinyl + Ambient Halo
                            ui.allocate_ui_with_layout(
                                egui::vec2(left_w, stage_h),
                                egui::Layout::top_down(egui::Align::Center),
                                |ui| {
                                    let deck_top = ((stage_h - deck_size) * 0.46).max(0.0);
                                    ui.add_space(deck_top);

                                    let halo_c = egui::pos2(
                                        ui.cursor().left() + left_w * 0.48,
                                        ui.cursor().top() + deck_size * 0.5,
                                    );
                                    paint_ambient_halo(
                                        ui.painter(),
                                        halo_c,
                                        deck_size * 0.66,
                                        ambient_col,
                                        0.75 + audio_energy * 0.5,
                                        pal,
                                    );

                                    let resp = ramp_vinyl_deck(
                                        ui,
                                        deck_size,
                                        self.album_art_prev.as_ref(),
                                        self.album_art.as_ref(),
                                        self.art_fade,
                                        self.vinyl_angle,
                                        self.vinyl_arm_pos,
                                        self.vinyl_swap_anim,
                                        self.np_swipe_dx,
                                        self.accent,
                                        pal,
                                    );
                                    if resp.dragged() {
                                        self.np_swipe_dx =
                                            (self.np_swipe_dx + resp.drag_delta().x).clamp(-110.0, 110.0);
                                    }
                                    if resp.drag_stopped() {
                                        if self.np_swipe_dx <= -54.0 {
                                            do_skip_next = true;
                                        } else if self.np_swipe_dx >= 54.0 {
                                            do_skip_prev = true;
                                        }
                                        self.np_swipe_dx = 0.0;
                                    } else if resp
                                        .clone()
                                        .on_hover_text(tr(
                                            self.language,
                                            "Klik: Putar/Jeda • Geser kiri/kanan: Ganti lagu",
                                            "Click: Play/Pause • Swipe left/right: Skip track",
                                        ))
                                        .clicked()
                                        && resp.drag_delta().length() < 2.0
                                    {
                                        do_toggle_play = true;
                                    }
                                },
                            );

                            ui.add_space(stage_gap);

                            // Kanan: Studio Deck Info + Telemetri + Live Lirik + Mini Spectrum + Up Next
                            ui.allocate_ui_with_layout(
                                egui::vec2(right_w, stage_h),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    let deck_top = ((stage_h - est_right_h) * 0.46).max(0.0);
                                    ui.add_space(deck_top);

                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = SPACE_SM;
                                        ramp_quality_badge(ui, track.quality, pal, false);
                                        let alb_resp = ui.add(
                                            egui::Button::new(
                                                egui::RichText::new(&track.album)
                                                    .size(11.5)
                                                    .color(pal.text_secondary),
                                            )
                                            .fill(pal.glass_card)
                                            .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                            .rounding(egui::Rounding::same(10.0)),
                                        );
                                        if alb_resp
                                            .on_hover_text(tr(
                                self.language,
                                "Buka halaman Album ini di pustaka",
                                "Open this Album in the library",
                            ))
                                            .clicked()
                                        {
                                            jump_album = Some(track.album.clone());
                                        }
                                    });

                                    ui.add_space(10.0);
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&track.judul)
                                                .strong()
                                                .size(26.0)
                                                .color(pal.text_primary),
                                        )
                                        .wrap(),
                                    );
                                    ui.add_space(4.0);
                                    let art_lbl = ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&track.artis)
                                                .size(15.0)
                                                .color(acc_txt),
                                        )
                                        .sense(egui::Sense::click())
                                        .truncate(),
                                    );
                                    if art_lbl.hovered() {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                    if art_lbl
                                        .on_hover_text(tr(
                                self.language,
                                "Buka daftar lagu Artis ini",
                                "Open this Artist's tracks",
                            ))
                                        .clicked()
                                    {
                                        jump_artist = Some(track.artis.clone());
                                    }

                                    ui.add_space(14.0);
                                    self.render_np_quick_actions(
                                        ui,
                                        is_fav,
                                        has_synced_lyrics,
                                        pal,
                                        &mut do_toggle_fav,
                                        &mut do_open_add_playlist,
                                        &mut do_toggle_eq,
                                        &mut do_toggle_queue,
                                        &mut switch_mode,
                                    );

                                    ui.add_space(14.0);
                                    self.render_np_telemetry_bento(ui, &track, right_w, pal);

                                    if show_mini_lyric {
                                        ui.add_space(12.0);
                                        if self.render_np_mini_lyric_card(
                                            ui,
                                            right_w,
                                            active_lyric_idx,
                                            pos_sec,
                                            pal,
                                        ) {
                                            switch_mode = Some(NowPlayingMode::Lyrics);
                                        }
                                    }

                                    ui.add_space(12.0);
                                    ramp_spectrum_visualizer(
                                        ui,
                                        &self.spec_smooth,
                                        &self.spec_peaks,
                                        right_w,
                                        vinyl_spec_h,
                                        is_playing,
                                        time_now,
                                        Some(ambient_col),
                                        self.accent,
                                        pal,
                                    );

                                    ui.add_space(12.0);
                                    self.render_np_up_next_card(
                                        ui,
                                        right_w,
                                        up_next.as_ref(),
                                        pal,
                                        &mut play_up_next_idx,
                                        &mut play_random_next,
                                    );
                                },
                            );
                        },
                    );
                } else {
                    let deck_size = (avail.y * 0.58).clamp(220.0, 350.0);
                    let lyric_h = if show_mini_lyric { 62.0 } else { 0.0 };
                    let content_h = deck_size + 16.0 + 30.0 + 4.0 + 18.0 + 12.0 + lyric_h + 28.0;
                    let top_pad = ((avail.y - content_h) * 0.45).max(SPACE_SM);

                    ui.vertical_centered(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add_space(top_pad);

                        let resp = ramp_vinyl_deck(
                            ui,
                            deck_size,
                            self.album_art_prev.as_ref(),
                            self.album_art.as_ref(),
                            self.art_fade,
                            self.vinyl_angle,
                            self.vinyl_arm_pos,
                            self.vinyl_swap_anim,
                            self.np_swipe_dx,
                            self.accent,
                            pal,
                        );
                        if resp.dragged() {
                            self.np_swipe_dx =
                                (self.np_swipe_dx + resp.drag_delta().x).clamp(-110.0, 110.0);
                        }
                        if resp.drag_stopped() {
                            if self.np_swipe_dx <= -54.0 {
                                do_skip_next = true;
                            } else if self.np_swipe_dx >= 54.0 {
                                do_skip_prev = true;
                            }
                            self.np_swipe_dx = 0.0;
                        } else if resp
                            .clone()
                            .on_hover_text(tr(
                                self.language,
                                "Klik: Putar/Jeda • Geser kiri/kanan: Ganti lagu",
                                "Click: Play/Pause • Swipe left/right: Skip track",
                            ))
                            .clicked()
                            && resp.drag_delta().length() < 2.0
                        {
                            do_toggle_play = true;
                        }

                        ui.add_space(SPACE_LG);
                        self.render_now_playing_meta(ui, &track, pal);

                        if show_mini_lyric {
                            ui.add_space(SPACE_MD);
                            let lw = (avail.x * 0.88).clamp(240.0, 460.0);
                            if self.render_np_mini_lyric_card(
                                ui,
                                lw,
                                active_lyric_idx,
                                pos_sec,
                                pal,
                            ) {
                                switch_mode = Some(NowPlayingMode::Lyrics);
                            }
                        }
                    });
                }
            }

            NowPlayingMode::VuMeter => {
                let meter_w = (avail.x * 0.84).clamp(380.0, 720.0);
                let vu_h = (avail.y * 0.37).clamp(146.0, 224.0);
                let spec_h = (avail.y * 0.17).clamp(66.0, 96.0);
                let content_h = vu_h + 10.0 + 26.0 + 10.0 + spec_h + 16.0 + 96.0;
                let top_pad = ((avail.y - content_h) * 0.40).max(SPACE_SM);

                // Glow ambient lembut di belakang rak VU analog
                let stage_center = egui::pos2(
                    ui.cursor().left() + avail.x * 0.5,
                    ui.cursor().top() + top_pad + vu_h * 0.55,
                );
                paint_ambient_halo(
                    ui.painter(),
                    stage_center,
                    meter_w * 0.46,
                    ambient_col,
                    0.55 + audio_energy * 0.45,
                    pal,
                );

                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add_space(top_pad);

                    ramp_dual_vu_meter(ui, self.vu_left, self.vu_right, meter_w, vu_h, pal);
                    ui.add_space(10.0);

                    // Strip readout dB digital L / R real-time
                    let db_l = if self.vu_left > 0.004 {
                        (20.0 * self.vu_left.log10()).clamp(-48.0, 3.0)
                    } else {
                        -60.0
                    };
                    let db_r = if self.vu_right > 0.004 {
                        (20.0 * self.vu_right.log10()).clamp(-48.0, 3.0)
                    } else {
                        -60.0
                    };
                    let fmt_db = |db: f32| {
                        if db <= -59.0 {
                            "-∞ dB".to_string()
                        } else {
                            format!("{:+.1} dB", db)
                        }
                    };
                    let readout = format!(
                        "CH-L  {}   •   {}   •   CH-R  {}",
                        fmt_db(db_l),
                        track.tech_spec_full(),
                        fmt_db(db_r)
                    );
                    ramp_centered_telemetry_pill(ui, track.quality, &readout, pal);

                    ui.add_space(10.0);
                    ramp_spectrum_visualizer(
                        ui,
                        &self.spec_smooth,
                        &self.spec_peaks,
                        meter_w,
                        spec_h,
                        is_playing,
                        time_now,
                        Some(ambient_col),
                        self.accent,
                        pal,
                    );
                    ui.add_space(14.0);
                    ui.label(
                        egui::RichText::new(&track.judul)
                            .strong()
                            .size(22.0)
                            .color(pal.text_primary),
                    );
                    ui.add_space(3.0);
                    ui.label(
                        egui::RichText::new(format!("{}  •  {}", track.artis, track.album))
                            .size(13.0)
                            .color(pal.text_secondary),
                    );
                });
            }

            NowPlayingMode::Spectrum => {
                let stage_w = (avail.x * 0.88).clamp(380.0, 920.0);
                let spec_h = (avail.y * 0.56).clamp(180.0, 340.0);
                let content_h = spec_h + 16.0 + 26.0 + 14.0 + 74.0;
                let top_pad = ((avail.y - content_h) * 0.42).max(SPACE_SM);

                let stage_center = egui::pos2(
                    ui.cursor().left() + avail.x * 0.5,
                    ui.cursor().top() + top_pad + spec_h * 0.5,
                );
                paint_ambient_halo(
                    ui.painter(),
                    stage_center,
                    stage_w * 0.48,
                    ambient_col,
                    0.58 + audio_energy * 0.42,
                    pal,
                );

                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add_space(top_pad);

                    ramp_spectrum_visualizer(
                        ui,
                        &self.spec_smooth,
                        &self.spec_peaks,
                        stage_w,
                        spec_h,
                        is_playing,
                        time_now,
                        Some(ambient_col),
                        self.accent,
                        pal,
                    );
                    ui.add_space(16.0);
                    ramp_centered_telemetry_pill(
                        ui,
                        track.quality,
                        &track.tech_spec_full(),
                        pal,
                    );
                    ui.add_space(12.0);
                    ui.label(
                        egui::RichText::new(&track.judul)
                            .strong()
                            .size(23.0)
                            .color(pal.text_primary),
                    );
                    ui.add_space(3.0);
                    ui.label(
                        egui::RichText::new(format!("{}  •  {}", track.artis, track.album))
                            .size(13.0)
                            .color(pal.text_secondary),
                    );
                });
            }

            NowPlayingMode::Lyrics => {
                let dt = ui.input(|i| i.unstable_dt).clamp(0.001, 0.05);
                let auto_follow = self.lyrics.is_synced && time_now >= self.lyrics_manual_until;

                let col_gap = SPACE_LG;
                let left_ratio = if wide_stage { 0.56 } else { 0.50 };
                let left_col_w = ((avail.x - col_gap) * left_ratio).floor().max(180.0);
                let right_col_w = (avail.x - col_gap - left_col_w).floor().max(180.0);
                let card_h = (avail.y - 28.0).max(180.0);

                ui.allocate_ui_with_layout(
                    egui::vec2(avail.x, avail.y),
                    egui::Layout::left_to_right(egui::Align::TOP),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = col_gap;

                        // Kolom Kiri: Lirik Bergerak ala Spotify
                        ui.allocate_ui_with_layout(
                            egui::vec2(left_col_w, avail.y),
                            egui::Layout::top_down(egui::Align::LEFT),
                            |ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(left_col_w, 20.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(tr(
                                                self.language,
                                                "LIRIK",
                                                "LYRICS",
                                            ))
                                            .strong()
                                            .size(11.5)
                                            .color(acc_txt),
                                        );
                                        if !self.lyrics.is_empty() {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "• {}",
                                                    self.lyrics.source_label
                                                ))
                                                .size(11.0)
                                                .color(pal.text_muted),
                                            );
                                        }
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                if !self.lyrics.is_empty() {
                                                    let translating =
                                                        self.lyrics_translate_rx.is_some();
                                                    let tr_active = self.lyrics_show_translation;
                                                    if ui
                                                        .add_enabled(
                                                            !translating,
                                                            egui::Button::new(
                                                                egui::RichText::new(if translating {
                                                                    "..."
                                                                } else if tr_active {
                                                                    tr(self.language, "🌐 Terjemahan ✓", "🌐 Translated ✓")
                                                                } else {
                                                                    tr(self.language, "🌐 Terjemahkan", "🌐 Translate")
                                                                })
                                                                .size(10.0)
                                                                .strong()
                                                                .color(if tr_active {
                                                                    pal.text_on_accent
                                                                } else {
                                                                    acc_txt
                                                                }),
                                                            )
                                                            .fill(if tr_active {
                                                                acc_fill
                                                            } else {
                                                                pal.glass_pill
                                                            })
                                                            .rounding(egui::Rounding::same(8.0)),
                                                        )
                                                        .clicked()
                                                    {
                                                        if self.lyrics_show_translation {
                                                            self.lyrics_show_translation = false;
                                                        } else {
                                                            self.trigger_lyrics_translation(ctx, time_now);
                                                        }
                                                    }
                                                    if self.lyrics_has_japanese() {
                                                        let rom_active = self.lyrics_show_romaji;
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    egui::RichText::new(if rom_active {
                                                                        "あ→A Romaji ✓"
                                                                    } else {
                                                                        "あ→A Romaji"
                                                                    })
                                                                    .size(10.0)
                                                                    .strong()
                                                                    .color(if rom_active {
                                                                        pal.text_on_accent
                                                                    } else {
                                                                        acc_txt
                                                                    }),
                                                                )
                                                                .fill(if rom_active {
                                                                    acc_fill
                                                                } else {
                                                                    pal.glass_pill
                                                                })
                                                                .rounding(egui::Rounding::same(8.0)),
                                                            )
                                                            .on_hover_text(tr(
                                                                self.language,
                                                                "Ubah Kanji/Kana Jepang ke Romaji (Offline)",
                                                                "Convert Japanese Kanji/Kana to Romaji (Offline)",
                                                            ))
                                                            .clicked()
                                                        {
                                                            if self.lyrics_show_romaji {
                                                                self.lyrics_show_romaji = false;
                                                            } else {
                                                                self.ensure_romaji_computed();
                                                                self.lyrics_show_romaji = true;
                                                            }
                                                        }
                                                    }
                                                }
                                                if self.lyrics.is_synced {
                                                    let cur_off = self.current_lyrics_offset();
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                egui::RichText::new("+0.5s")
                                                                    .size(10.0)
                                                                    .monospace()
                                                                    .color(pal.text_secondary),
                                                            )
                                                            .fill(pal.glass_pill)
                                                            .stroke(egui::Stroke::new(
                                                                1.0_f32,
                                                                pal.glass_border,
                                                            ))
                                                            .rounding(egui::Rounding::same(8.0)),
                                                        )
                                                        .on_hover_text(tr(
                                                            self.language,
                                                            "Majukan lirik 0.5 detik",
                                                            "Shift lyrics +0.5s earlier",
                                                        ))
                                                        .clicked()
                                                    {
                                                        self.set_current_lyrics_offset(cur_off + 0.5);
                                                    }
                                                    let off_txt = if cur_off.abs() < 0.01 {
                                                        "0.0s".to_string()
                                                    } else {
                                                        format!("{:+.1}s", cur_off)
                                                    };
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                egui::RichText::new(off_txt)
                                                                    .size(10.0)
                                                                    .monospace()
                                                                    .color(if cur_off.abs() >= 0.01 {
                                                                        acc_txt
                                                                    } else {
                                                                        pal.text_muted
                                                                    }),
                                                            )
                                                            .fill(pal.glass_pill)
                                                            .stroke(egui::Stroke::new(
                                                                1.0_f32,
                                                                pal.glass_border,
                                                            ))
                                                            .rounding(egui::Rounding::same(8.0)),
                                                        )
                                                        .on_hover_text(tr(
                                                            self.language,
                                                            "Reset offset sinkronisasi lirik ke 0.0s",
                                                            "Reset lyrics sync offset to 0.0s",
                                                        ))
                                                        .clicked()
                                                    {
                                                        self.set_current_lyrics_offset(0.0);
                                                    }
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                egui::RichText::new("-0.5s")
                                                                    .size(10.0)
                                                                    .monospace()
                                                                    .color(pal.text_secondary),
                                                            )
                                                            .fill(pal.glass_pill)
                                                            .stroke(egui::Stroke::new(
                                                                1.0_f32,
                                                                pal.glass_border,
                                                            ))
                                                            .rounding(egui::Rounding::same(8.0)),
                                                        )
                                                        .on_hover_text(tr(
                                                            self.language,
                                                            "Mundurkan lirik 0.5 detik",
                                                            "Shift lyrics -0.5s later",
                                                        ))
                                                        .clicked()
                                                    {
                                                        self.set_current_lyrics_offset(cur_off - 0.5);
                                                    }
                                                }
                                                if self.lyrics.is_synced && !auto_follow {
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                egui::RichText::new(tr(
                                                                    self.language,
                                                                    "Ikuti Lirik",
                                                                    "Follow Lyrics",
                                                                ))
                                                                .size(10.5)
                                                                .strong()
                                                                .color(acc_txt),
                                                            )
                                                            .fill(self.accent.soft_bg(pal.mode))
                                                            .stroke(egui::Stroke::new(
                                                                1.0_f32,
                                                                self.accent.border_tint(pal.mode),
                                                            ))
                                                            .rounding(egui::Rounding::same(10.0)),
                                                        )
                                                        .clicked()
                                                    {
                                                        self.lyrics_manual_until = 0.0;
                                                    }
                                                }
                                                let searching = self.lrc_rx.is_some();
                                                if ui
                                                    .add_enabled(
                                                        !searching,
                                                        egui::Button::new(
                                                            egui::RichText::new(if searching {
                                                                tr(
                                                                    self.language,
                                                                    "Mencari...",
                                                                    "Searching...",
                                                                )
                                                            } else {
                                                                tr(
                                                                    self.language,
                                                                    "🔍 Cari & Pilih Lirik",
                                                                    "🔍 Search & Pick Lyrics",
                                                                )
                                                            })
                                                            .size(10.5)
                                                            .strong()
                                                            .color(acc_txt),
                                                        )
                                                        .fill(self.accent.soft_bg(pal.mode))
                                                        .stroke(egui::Stroke::new(
                                                            1.0_f32,
                                                            self.accent.border_tint(pal.mode),
                                                        ))
                                                        .rounding(egui::Rounding::same(10.0)),
                                                    )
                                                    .on_hover_text(tr(
                                                        self.language,
                                                        "Cari lirik di LRCLIB, pilih manual, lalu tanamkan ke file lagu",
                                                        "Search LRCLIB lyrics, pick manually, and embed into the audio file",
                                                    ))
                                                    .clicked()
                                                {
                                                    self.trigger_lrclib_fetch(ctx, time_now);
                                                }
                                            },
                                        );
                                    },
                                );
                                ui.add_space(SPACE_SM);

                                let inner_w = (left_col_w - SPACE_LG * 2.0).max(120.0);
                                let inner_h = (card_h - SPACE_LG * 2.0).max(120.0);

                                let frame_resp = egui::Frame::none()
                                    .fill(pal.glass_card)
                                    .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                    .rounding(egui::Rounding::same(12.0))
                                    .inner_margin(egui::Margin::same(SPACE_LG))
                                    .show(ui, |ui| {
                                        ui.set_min_size(egui::vec2(inner_w, inner_h));
                                        ui.set_max_height(inner_h);

                                        if self.lyrics.is_empty() {
                                            ui.centered_and_justified(|ui| {
                                                ui.vertical_centered(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(tr(
                                                            self.language,
                                                            "Belum ada lirik untuk lagu ini.",
                                                            "No lyrics found for this track.",
                                                        ))
                                                        .strong()
                                                        .size(14.0)
                                                        .color(pal.text_primary),
                                                    );
                                                    ui.add_space(SPACE_SM);
                                                    let searching = self.lrc_rx.is_some();
                                                    if ui
                                                        .add_enabled(
                                                            !searching,
                                                            egui::Button::new(
                                                                egui::RichText::new(if searching {
                                                                    tr(
                                                                        self.language,
                                                                        "Mencari di LRCLIB...",
                                                                        "Searching LRCLIB...",
                                                                    )
                                                                } else {
                                                                    tr(
                                                                        self.language,
                                                                        "🔍 Cari & Pilih Lirik (LRCLIB)",
                                                                        "🔍 Search & Pick Lyrics (LRCLIB)",
                                                                    )
                                                                })
                                                                .strong()
                                                                .size(12.0)
                                                                .color(pal.text_on_accent),
                                                            )
                                                            .fill(acc_fill)
                                                            .rounding(egui::Rounding::same(14.0)),
                                                        )
                                                        .clicked()
                                                    {
                                                        self.trigger_lrclib_fetch(ctx, time_now);
                                                    }
                                                    ui.add_space(SPACE_SM);
                                                    ui.label(
                                                        egui::RichText::new(tr(
                                                            self.language,
                                                            "Atau taruh file .lrc dengan nama yang sama di folder lagu.",
                                                            "Or place a matching .lrc file in the track's folder.",
                                                        ))
                                                        .size(11.5)
                                                        .color(pal.text_muted),
                                                    );
                                                });
                                            });
                                        } else {
                                            let mut scroll = egui::ScrollArea::vertical()
                                                .id_salt("ramp_lyrics_scroll")
                                                .max_height(inner_h)
                                                .auto_shrink([false, false]);

                                            if auto_follow {
                                                scroll = scroll
                                                    .vertical_scroll_offset(self.lyrics_scroll_y);
                                            }

                                            let mut desired_center_y: Option<f32> = None;
                                            let first_ts = self.lyrics.first_timestamp();

                                            let out = scroll.show(ui, |ui| {
                                                let content_top = ui.cursor().top();
                                                let line_w = (ui.available_width() - 10.0).max(100.0);

                                                if self.lyrics.is_synced {
                                                    ui.add_space((inner_h * 0.34).max(32.0));
                                                }

                                                if self.lyrics.is_synced
                                                    && active_lyric_idx.is_none()
                                                {
                                                    if let Some(ft) = first_ts {
                                                        if ft > 1.0 && pos_sec < ft {
                                                            let prog = (pos_sec / ft).clamp(0.0, 1.0);
                                                            let y_c = ui.cursor().top()
                                                                - content_top
                                                                + 13.0;
                                                            desired_center_y = Some(y_c);
                                                            paint_spotify_intro_dots(
                                                                ui,
                                                                prog,
                                                                time_now,
                                                                self.accent,
                                                                pal,
                                                            );
                                                            ui.add_space(10.0);
                                                        }
                                                    }
                                                }

                                                for (i, line) in
                                                    self.lyrics.lines.iter().enumerate()
                                                {
                                                    let is_cur = active_lyric_idx == Some(i);
                                                    let is_past = active_lyric_idx
                                                        .map(|a| i < a)
                                                        .unwrap_or(false);

                                                    // Faktor fokus mulus (0.0 -> 1.0) untuk animasi geser horizontal, skala huruf, & cahaya kartu
                                                    let raw_focus = if self.lyrics.is_synced {
                                                        (1.0 - (i as f32 - self.lyric_focus_smooth)
                                                            .abs())
                                                        .clamp(0.0, 1.0)
                                                    } else {
                                                        0.0
                                                    };
                                                    let focus =
                                                        raw_focus * raw_focus * (3.0 - 2.0 * raw_focus);

                                                    let y_start = ui.cursor().top() - content_top;
                                                    let slide_x = 10.0 * focus;
                                                    let font_sz = 15.5 + 4.0 * focus;

                                                    let inactive_col = if is_past {
                                                        pal.lyric_past
                                                    } else {
                                                        pal.lyric_upcoming
                                                    };
                                                    let lerp_u8 = |a: u8, b: u8, t: f32| -> u8 {
                                                        (a as f32 + (b as f32 - a as f32) * t)
                                                            .round()
                                                            .clamp(0.0, 255.0)
                                                            as u8
                                                    };
                                                    let txt_col =
                                                        egui::Color32::from_rgba_unmultiplied(
                                                            lerp_u8(
                                                                inactive_col.r(),
                                                                pal.text_primary.r(),
                                                                focus,
                                                            ),
                                                            lerp_u8(
                                                                inactive_col.g(),
                                                                pal.text_primary.g(),
                                                                focus,
                                                            ),
                                                            lerp_u8(
                                                                inactive_col.b(),
                                                                pal.text_primary.b(),
                                                                focus,
                                                            ),
                                                            lerp_u8(
                                                                inactive_col.a(),
                                                                pal.text_primary.a(),
                                                                focus,
                                                            ),
                                                        );

                                                    let line_prog = if is_cur {
                                                        line.time_sec.map(|t0| {
                                                            let t1 = self
                                                                .lyrics
                                                                .next_timestamp_after(i)
                                                                .unwrap_or(t0 + 4.0)
                                                                .max(t0 + 0.4);
                                                            ((pos_sec - t0) / (t1 - t0))
                                                                .clamp(0.0, 1.0)
                                                        })
                                                    } else {
                                                        None
                                                    };

                                                    let soft = self.accent.soft_bg(pal.mode);
                                                    let bdr = self.accent.border_tint(pal.mode);
                                                    let card_fill = if focus > 0.02 {
                                                        egui::Color32::from_rgba_unmultiplied(
                                                            soft.r(),
                                                            soft.g(),
                                                            soft.b(),
                                                            ((soft.a() as f32) * focus).round()
                                                                as u8,
                                                        )
                                                    } else {
                                                        egui::Color32::TRANSPARENT
                                                    };
                                                    let card_stroke = if focus > 0.02 {
                                                        egui::Stroke::new(
                                                            1.0_f32,
                                                            egui::Color32::from_rgba_unmultiplied(
                                                                bdr.r(),
                                                                bdr.g(),
                                                                bdr.b(),
                                                                ((bdr.a() as f32) * focus).round()
                                                                    as u8,
                                                            ),
                                                        )
                                                    } else {
                                                        egui::Stroke::NONE
                                                    };

                                                    let row_frame = egui::Frame::none()
                                                        .fill(card_fill)
                                                        .stroke(card_stroke)
                                                        .rounding(egui::Rounding::same(10.0))
                                                        .inner_margin(egui::Margin {
                                                            left: 12.0 + slide_x,
                                                            right: 12.0,
                                                            top: 6.0 + 4.0 * focus,
                                                            bottom: 6.0 + 5.0 * focus,
                                                        })
                                                        .show(ui, |ui| {
                                                            ui.set_width(
                                                                (line_w - 24.0 - slide_x).max(80.0),
                                                            );
                                                            let (primary_txt, sub_trans) =
                                                                self.resolve_lyric_line_display(i);
                                                            let mut rt =
                                                                egui::RichText::new(primary_txt)
                                                                    .size(font_sz)
                                                                    .color(txt_col);
                                                            if focus > 0.45 {
                                                                rt = rt.strong();
                                                            }
                                                            ui.add(egui::Label::new(rt).wrap());
                                                            if let Some(tr_txt) = sub_trans {
                                                                ui.add_space(2.0);
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        egui::RichText::new(tr_txt)
                                                                            .size((font_sz - 3.5).max(11.0))
                                                                            .color(txt_col.gamma_multiply(0.75)),
                                                                    )
                                                                    .wrap(),
                                                                );
                                                            }
                                                        });

                                                    let r = row_frame.response.rect;
                                                    if focus > 0.05 {
                                                        let half_h =
                                                            ((r.height() - 16.0).max(8.0) * 0.5)
                                                                * focus;
                                                        let bar = egui::Rect::from_min_max(
                                                            egui::pos2(
                                                                r.left() + 4.0,
                                                                r.center().y - half_h,
                                                            ),
                                                            egui::pos2(
                                                                r.left() + 7.5,
                                                                r.center().y + half_h,
                                                            ),
                                                        );
                                                        ui.painter().rect_filled(
                                                            bar,
                                                            egui::Rounding::same(2.0),
                                                            egui::Color32::from_rgba_unmultiplied(
                                                                acc_fill.r(),
                                                                acc_fill.g(),
                                                                acc_fill.b(),
                                                                (255.0 * focus).round() as u8,
                                                            ),
                                                        );
                                                    }

                                                    if let Some(p_val) = line_prog {
                                                        let pw =
                                                            (r.width() - 24.0).max(10.0) * p_val;
                                                        let prog_r = egui::Rect::from_min_size(
                                                            egui::pos2(
                                                                r.left() + 12.0,
                                                                r.bottom() - 3.0,
                                                            ),
                                                            egui::vec2(pw, 2.0),
                                                        );
                                                        ui.painter().rect_filled(
                                                            prog_r,
                                                            egui::Rounding::same(1.0),
                                                            acc_fill,
                                                        );
                                                    }

                                                    let line_resp = row_frame
                                                        .response
                                                        .interact(egui::Sense::click());
                                                    if !is_cur
                                                        && line_resp.hovered()
                                                        && line.time_sec.is_some()
                                                    {
                                                        ui.painter().rect(
                                                            r,
                                                            egui::Rounding::same(10.0),
                                                            pal.glass_card_hover,
                                                            egui::Stroke::new(
                                                                1.0_f32,
                                                                pal.glass_border,
                                                            ),
                                                        );
                                                        if let Some(ts) = line.time_sec {
                                                            ui.painter().text(
                                                                egui::pos2(
                                                                    r.right() - 8.0,
                                                                    r.center().y,
                                                                ),
                                                                egui::Align2::RIGHT_CENTER,
                                                                format_durasi(
                                                                    Duration::from_secs_f32(ts),
                                                                ),
                                                                egui::FontId::monospace(10.0),
                                                                acc_txt,
                                                            );
                                                        }
                                                    }

                                                    let y_end = ui.cursor().top() - content_top;
                                                    if is_cur {
                                                        desired_center_y =
                                                            Some((y_start + y_end) * 0.5);
                                                    }

                                                    if line_resp.clicked() {
                                                        if let Some(t) = line.time_sec {
                                                            seek_to_lyric = Some(t);
                                                        }
                                                    }
                                                    ui.add_space(SPACE_SM);
                                                }

                                                if self.lyrics.is_synced {
                                                    ui.add_space((inner_h * 0.44).max(56.0));
                                                }
                                            });

                                            let pointer_in_lyrics = ui
                                                .input(|i| i.pointer.hover_pos())
                                                .map(|p| out.inner_rect.contains(p))
                                                .unwrap_or(false);
                                            let wheel_moved = ui
                                                .input(|i| i.raw_scroll_delta.y.abs() > 0.5);

                                            if pointer_in_lyrics && wheel_moved {
                                                self.lyrics_manual_until = time_now + 4.0;
                                                self.lyrics_scroll_y = out.state.offset.y;
                                            } else if auto_follow {
                                                if let Some(cy) = desired_center_y {
                                                    self.lyrics_target_y =
                                                        (cy - inner_h * 0.40).max(0.0);
                                                    let diff = self.lyrics_target_y
                                                        - self.lyrics_scroll_y;
                                                    if diff.abs() < 0.35 {
                                                        self.lyrics_scroll_y = self.lyrics_target_y;
                                                    } else {
                                                        self.lyrics_scroll_y +=
                                                            diff * (7.5 * dt).min(1.0);
                                                    }
                                                }
                                            } else {
                                                self.lyrics_scroll_y = out.state.offset.y;
                                            }
                                        }
                                    });
                                paint_glass_specular_top(
                                    ui.painter(),
                                    frame_resp.response.rect,
                                    12.0,
                                    pal,
                                );
                            },
                        );

                        // Kolom Kanan: Inspektor Informasi Audio
                        ui.allocate_ui_with_layout(
                            egui::vec2(right_col_w, avail.y),
                            egui::Layout::top_down(egui::Align::LEFT),
                            |ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(right_col_w, 20.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(tr(
                                                self.language,
                                                "INFORMASI AUDIO & FILE",
                                                "AUDIO & FILE INFO",
                                            ))
                                            .strong()
                                            .size(11.5)
                                            .color(pal.hires_gold),
                                        );
                                    },
                                );
                                ui.add_space(SPACE_SM);

                                let frame_resp = egui::Frame::none()
                                    .fill(pal.glass_card)
                                    .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                    .rounding(egui::Rounding::same(12.0))
                                    .inner_margin(egui::Margin::same(SPACE_LG))
                                    .show(ui, |ui| {
                                        ui.set_min_size(egui::vec2(
                                            right_col_w - SPACE_LG * 2.0,
                                            card_h - SPACE_LG * 2.0,
                                        ));
                                        ui.set_max_height(card_h - SPACE_LG * 2.0);

                                        ui.horizontal(|ui| {
                                            let (r, _) = ui.allocate_exact_size(
                                                egui::vec2(72.0, 72.0),
                                                egui::Sense::hover(),
                                            );
                                            if !paint_cover_crossfade(
                                                ui,
                                                r,
                                                self.album_art_prev.as_ref(),
                                                self.album_art.as_ref(),
                                                self.art_fade,
                                                10.0,
                                            ) {
                                                paint_empty_cover_placeholder(
                                                    ui.painter(),
                                                    r,
                                                    false,
                                                    self.accent,
                                                    pal,
                                                    10.0,
                                                );
                                            }
                                            ui.painter().rect_stroke(
                                                r,
                                                egui::Rounding::same(10.0),
                                                egui::Stroke::new(1.0_f32, pal.glass_border_strong),
                                            );
                                            ui.add_space(SPACE_MD);
                                            ui.vertical(|ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(&track.judul)
                                                            .strong()
                                                            .size(16.0)
                                                            .color(pal.text_primary),
                                                    )
                                                    .truncate(),
                                                );
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(&track.artis)
                                                            .size(12.5)
                                                            .color(pal.text_secondary),
                                                    )
                                                    .truncate(),
                                                );
                                                ui.add_space(SPACE_XS);
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 6.0;
                                                    ramp_quality_badge(
                                                        ui,
                                                        track.quality,
                                                        pal,
                                                        false,
                                                    );
                                                    if ramp_heart_button(
                                                        ui,
                                                        is_fav,
                                                        18.0,
                                                        pal,
                                                        self.language,
                                                    )
                                                    .clicked()
                                                    {
                                                        do_toggle_fav = true;
                                                    }
                                                    if ramp_add_playlist_button(
                                                        ui,
                                                        18.0,
                                                        self.accent,
                                                        pal,
                                                        self.language,
                                                    )
                                                    .clicked()
                                                    {
                                                        do_open_add_playlist = true;
                                                    }
                                                });
                                            });
                                        });

                                        ui.add_space(SPACE_MD);
                                        ui.separator();
                                        ui.add_space(SPACE_SM);

                                        let rows: [(&str, String); 10] = [
                                            ("Album", track.album.clone()),
                                            ("Genre", track.genre.clone()),
                                            (
                                                tr(self.language, "Tahun", "Year"),
                                                track
                                                    .tahun
                                                    .map(|y| y.to_string())
                                                    .unwrap_or_else(|| "—".to_string()),
                                            ),
                                            ("Format", track.format_audio.clone()),
                                            (
                                                "Sample Rate",
                                                track
                                                    .sample_rate
                                                    .map(|sr| {
                                                        format!(
                                                            "{:.1} kHz ({} Hz)",
                                                            sr as f32 / 1000.0,
                                                            sr
                                                        )
                                                    })
                                                    .unwrap_or_else(|| "—".to_string()),
                                            ),
                                            (
                                                "Bit Depth",
                                                track
                                                    .bit_depth
                                                    .map(|b| format!("{}-bit", b))
                                                    .unwrap_or_else(|| "—".to_string()),
                                            ),
                                            (
                                                "Bitrate",
                                                track
                                                    .bitrate
                                                    .filter(|&b| b > 0)
                                                    .map(|b| format!("{} kbps", b))
                                                    .unwrap_or_else(|| "—".to_string()),
                                            ),
                                            (
                                                "Channels",
                                                track
                                                    .channels
                                                    .map(|c| match c {
                                                        1 => "Mono (1.0)".to_string(),
                                                        2 => "Stereo (2.0)".to_string(),
                                                        n => format!("{} Channels", n),
                                                    })
                                                    .unwrap_or_else(|| "—".to_string()),
                                            ),
                                            (
                                                tr(self.language, "Ukuran File", "File Size"),
                                                track.file_size_str(),
                                            ),
                                            (
                                                tr(self.language, "Lokasi", "Location"),
                                                track.path.display().to_string(),
                                            ),
                                        ];

                                        egui::ScrollArea::vertical()
                                            .id_salt("ramp_tech_info_scroll")
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                for (k, v) in rows {
                                                    ui.horizontal(|ui| {
                                                        ui.allocate_ui(
                                                            egui::vec2(96.0, 18.0),
                                                            |ui| {
                                                                ui.label(
                                                                    egui::RichText::new(k)
                                                                        .size(12.0)
                                                                        .color(pal.text_muted),
                                                                );
                                                            },
                                                        );
                                                        ui.add(
                                                            egui::Label::new(
                                                                egui::RichText::new(v)
                                                                    .size(12.0)
                                                                    .color(pal.text_primary),
                                                            )
                                                            .wrap(),
                                                        );
                                                    });
                                                    ui.add_space(5.0);
                                                }
                                            });
                                    });
                                paint_glass_specular_top(
                                    ui.painter(),
                                    frame_resp.response.rect,
                                    12.0,
                                    pal,
                                );
                            },
                        );
                    },
                );
            }
        }

        // Eksekusi aksi interaktif dari panggung Now Playing
        if do_toggle_play {
            self.toggle_play_pause(ctx);
        }
        if do_skip_next {
            self.np_slide_dir = 1.0;
            if let Some(next_idx) = self.hitung_lagu_berikutnya(true) {
                self.putar_lagu_internal(ctx, next_idx, true);
            }
        }
        if do_skip_prev {
            self.np_slide_dir = -1.0;
            self.putar_sebelumnya(ctx);
        }
        if do_toggle_fav {
            self.toggle_favorite_path(track.path);
        }
        if do_open_add_playlist {
            self.add_to_playlist_track = Some(active_idx);
        }
        if do_toggle_eq {
            self.show_eq_window = !self.show_eq_window;
        }
        if do_toggle_queue {
            self.show_queue_drawer = !self.show_queue_drawer;
        }
        if let Some(m) = switch_mode {
            if self.now_playing_mode != m {
                self.now_playing_mode = m;
                self.view_transition = 0.0;
                self.simpan_config();
            }
        }
        if let Some(artist) = jump_artist {
            self.tab_aktif = NavTab::Artis;
            self.grup_dipilih = Some(artist);
            self.selected_playlist = None;
            self.view_transition = 0.0;
            self.cache_dirty = true;
        }
        if let Some(album) = jump_album {
            self.tab_aktif = NavTab::Album;
            self.grup_dipilih = Some(album);
            self.selected_playlist = None;
            self.view_transition = 0.0;
            self.cache_dirty = true;
        }
        if let Some(ni) = play_up_next_idx {
            self.putar_lagu_internal(ctx, ni, true);
        } else if play_random_next {
            if let Some(ni) = self.hitung_lagu_berikutnya(true) {
                self.putar_lagu_internal(ctx, ni, true);
            }
        }
        if let Some(t) = seek_to_lyric {
            let target = (t - self.current_lyrics_offset()).max(0.0);
            let _ = self.sink.try_seek(Duration::from_secs_f32(target));
            self.lyrics_manual_until = 0.0;
        }
    }

    /// Tampilan Fullscreen khusus ala Spotify: latar adaptif warna cover, lirik besar fokus tengah,
    /// atau cover album besar + kartu Tentang Artis & Kredit Audio.
    fn render_fullscreen_spotify_stage(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        is_playing: bool,
        pal: &ThemePalette,
    ) {
        let Some(idx) = self.index_aktif else {
            return;
        };
        let Some(track) = self.playlist.get(idx).cloned() else {
            return;
        };

        let time_now = ui.input(|i| i.time);
        let acc_fill = self.accent.fill_accent(pal.mode);
        let acc_txt = self.accent.text_accent(pal.mode);
        let lang = self.language;
        let full_rect = ui.max_rect();

        // Latar belakang adaptif warna dominan album art ala Spotify (transisi halus antar lagu)
        let dom = self.current_ambient_color();
        let (bg_top, bg_bot) = match pal.mode {
            ThemeMode::Dark => (
                egui::Color32::from_rgb(
                    ((dom.r() as f32 * 0.38) + 10.0).min(255.0) as u8,
                    ((dom.g() as f32 * 0.38) + 12.0).min(255.0) as u8,
                    ((dom.b() as f32 * 0.38) + 14.0).min(255.0) as u8,
                ),
                egui::Color32::from_rgb(
                    ((dom.r() as f32 * 0.14) + 8.0).min(255.0) as u8,
                    ((dom.g() as f32 * 0.14) + 9.0).min(255.0) as u8,
                    ((dom.b() as f32 * 0.14) + 12.0).min(255.0) as u8,
                ),
            ),
            ThemeMode::Light => (
                egui::Color32::from_rgb(
                    (235.0 + dom.r() as f32 * 0.08).min(255.0) as u8,
                    (238.0 + dom.g() as f32 * 0.08).min(255.0) as u8,
                    (242.0 + dom.b() as f32 * 0.08).min(255.0) as u8,
                ),
                pal.bg_base,
            ),
        };
        let mut bg_mesh = egui::Mesh::default();
        bg_mesh.colored_vertex(full_rect.left_top(), bg_top);
        bg_mesh.colored_vertex(full_rect.right_top(), bg_top);
        bg_mesh.colored_vertex(full_rect.right_bottom(), bg_bot);
        bg_mesh.colored_vertex(full_rect.left_bottom(), bg_bot);
        bg_mesh.add_triangle(0, 1, 2);
        bg_mesh.add_triangle(0, 2, 3);
        ui.painter().add(egui::Shape::mesh(bg_mesh));

        let pos_sec = self
            .sedang_seek
            .unwrap_or_else(|| self.sink.get_pos().as_secs_f32())
            + self.current_lyrics_offset();
        let active_lyric_idx = self.lyrics.active_line_index(pos_sec);
        let up_next: Option<(usize, Track)> = self
            .peek_up_next()
            .and_then(|ni| self.playlist.get(ni).cloned().map(|t| (ni, t)));

        let mut exit_fs = false;
        let mut seek_to_lyric: Option<f32> = None;
        let mut play_up_next_idx: Option<usize> = None;
        let mut cover_gesture = CoverGesture::None;

        ui.allocate_ui_with_layout(
            full_rect.size(),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| {
                // === TOP BAR MINIMALIS ALA SPOTIFY (ANTI-OVERFLOW) ===
                egui::Frame::none()
                    .inner_margin(egui::Margin::symmetric(24.0, SPACE_MD))
                    .show(ui, |ui| {
                        let bar_w = ui.available_width();
                        let left_max_w = (bar_w - 440.0).max(160.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = SPACE_SM;
                            ui.allocate_ui_with_layout(
                                egui::vec2(left_max_w, 26.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = SPACE_SM;
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&track.judul)
                                                .strong()
                                                .size(16.0)
                                                .color(pal.text_primary),
                                        )
                                        .truncate(),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(format!("•  {}", track.artis))
                                                .size(13.5)
                                                .color(pal.text_secondary),
                                        )
                                        .truncate(),
                                    );
                                    ramp_quality_badge(ui, track.quality, pal, false);
                                },
                            );

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if ramp_fullscreen_button(
                                        ui,
                                        true,
                                        self.accent,
                                        pal,
                                        lang,
                                    )
                                    .on_hover_text(tr(
                                        lang,
                                        "Keluar Layar Penuh (F11 / Esc)",
                                        "Exit Fullscreen (F11 / Esc)",
                                    ))
                                    .clicked()
                                    {
                                        exit_fs = true;
                                    }

                                    for mode in NowPlayingMode::ALL.into_iter().rev() {
                                        let active = self.now_playing_mode == mode;
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new(mode.label_lang(lang))
                                                        .strong()
                                                        .size(11.5)
                                                        .color(if active {
                                                            pal.text_on_accent
                                                        } else {
                                                            pal.text_primary
                                                        }),
                                                )
                                                .fill(if active {
                                                    acc_fill
                                                } else {
                                                    egui::Color32::from_rgba_unmultiplied(
                                                        255, 255, 255, 18,
                                                    )
                                                })
                                                .rounding(egui::Rounding::same(14.0)),
                                            )
                                            .clicked()
                                        {
                                            self.now_playing_mode = mode;
                                            self.simpan_config();
                                        }
                                    }
                                },
                            );
                        });
                    });

                // === STAGE CONTENT ===
                match self.now_playing_mode {
                    NowPlayingMode::Lyrics => {
                        let avail = ui.available_size();
                        let col_w = (avail.x - 80.0).clamp(360.0, 860.0);
                        let side_pad = ((avail.x - col_w) * 0.5).max(SPACE_LG);
                        let auto_follow =
                            self.lyrics.is_synced && time_now >= self.lyrics_manual_until;

                        ui.allocate_ui_with_layout(
                            avail,
                            egui::Layout::left_to_right(egui::Align::TOP),
                            |ui| {
                                ui.add_space(side_pad);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(col_w, avail.y),
                                    egui::Layout::top_down(egui::Align::LEFT),
                                    |ui| {
                                        // Baris kontrol lirik ringkas (wrapped agar tidak terpotong)
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                            if !self.lyrics.is_empty() {
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "{}",
                                                        self.lyrics.source_label
                                                    ))
                                                    .size(11.5)
                                                    .color(pal.text_secondary),
                                                );
                                            }
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().item_spacing.x = 6.0;
                                                    if !self.lyrics.is_empty() {
                                                        let translating =
                                                            self.lyrics_translate_rx.is_some();
                                                        let tr_active = self.lyrics_show_translation;
                                                        if ui
                                                            .add_enabled(
                                                                !translating,
                                                                egui::Button::new(
                                                                    egui::RichText::new(if translating {
                                                                        "..."
                                                                    } else if tr_active {
                                                                        tr(lang, "🌐 Terjemahan ✓", "🌐 Translated ✓")
                                                                    } else {
                                                                        tr(lang, "🌐 Terjemahkan", "🌐 Translate")
                                                                    })
                                                                    .size(11.0)
                                                                    .strong()
                                                                    .color(if tr_active {
                                                                        pal.text_on_accent
                                                                    } else {
                                                                        acc_txt
                                                                    }),
                                                                )
                                                                .fill(if tr_active {
                                                                    acc_fill
                                                                } else {
                                                                    pal.glass_pill
                                                                })
                                                                .rounding(egui::Rounding::same(10.0)),
                                                            )
                                                            .clicked()
                                                        {
                                                            if self.lyrics_show_translation {
                                                                self.lyrics_show_translation = false;
                                                            } else {
                                                                self.trigger_lyrics_translation(ctx, time_now);
                                                            }
                                                        }
                                                        if self.lyrics_has_japanese() {
                                                            let rom_active = self.lyrics_show_romaji;
                                                            if ui
                                                                .add(
                                                                    egui::Button::new(
                                                                        egui::RichText::new(if rom_active {
                                                                            "あ→A Romaji ✓"
                                                                        } else {
                                                                            "あ→A Romaji"
                                                                        })
                                                                        .size(11.0)
                                                                        .strong()
                                                                        .color(if rom_active {
                                                                            pal.text_on_accent
                                                                        } else {
                                                                            acc_txt
                                                                        }),
                                                                    )
                                                                    .fill(if rom_active {
                                                                        acc_fill
                                                                    } else {
                                                                        pal.glass_pill
                                                                    })
                                                                    .rounding(egui::Rounding::same(10.0)),
                                                                )
                                                                .clicked()
                                                            {
                                                                if self.lyrics_show_romaji {
                                                                    self.lyrics_show_romaji = false;
                                                                } else {
                                                                    self.ensure_romaji_computed();
                                                                    self.lyrics_show_romaji = true;
                                                                }
                                                            }
                                                        }
                                                    }
                                                    let searching = self.lrc_rx.is_some();
                                                    if ui
                                                        .add_enabled(
                                                            !searching,
                                                            egui::Button::new(
                                                                egui::RichText::new(if searching {
                                                                    tr(lang, "Mencari...", "Searching...")
                                                                } else {
                                                                    tr(lang, "🔍 Cari Lirik", "🔍 Search Lyrics")
                                                                })
                                                                .size(11.0)
                                                                .strong()
                                                                .color(acc_txt),
                                                            )
                                                            .fill(pal.glass_pill)
                                                            .rounding(egui::Rounding::same(10.0)),
                                                        )
                                                        .clicked()
                                                    {
                                                        self.trigger_lrclib_fetch(ctx, time_now);
                                                    }
                                                    if self.lyrics.is_synced {
                                                        let cur_off = self.current_lyrics_offset();
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    egui::RichText::new("+0.5s")
                                                                        .size(10.5)
                                                                        .monospace()
                                                                        .color(pal.text_primary),
                                                                )
                                                                .fill(pal.glass_pill)
                                                                .rounding(egui::Rounding::same(8.0)),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.set_current_lyrics_offset(cur_off + 0.5);
                                                        }
                                                        let off_txt = if cur_off.abs() < 0.01 {
                                                            "0.0s".to_string()
                                                        } else {
                                                            format!("{:+.1}s", cur_off)
                                                        };
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    egui::RichText::new(off_txt)
                                                                        .size(10.5)
                                                                        .monospace()
                                                                        .color(acc_txt),
                                                                )
                                                                .fill(pal.glass_pill)
                                                                .rounding(egui::Rounding::same(8.0)),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.set_current_lyrics_offset(0.0);
                                                        }
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    egui::RichText::new("-0.5s")
                                                                        .size(10.5)
                                                                        .monospace()
                                                                        .color(pal.text_primary),
                                                                )
                                                                .fill(pal.glass_pill)
                                                                .rounding(egui::Rounding::same(8.0)),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.set_current_lyrics_offset(cur_off - 0.5);
                                                        }
                                                    }
                                                    if self.lyrics.is_synced && !auto_follow {
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    egui::RichText::new(tr(
                                                                        lang,
                                                                        "Ikuti Lirik",
                                                                        "Follow Lyrics",
                                                                    ))
                                                                    .size(11.0)
                                                                    .strong()
                                                                    .color(acc_txt),
                                                                )
                                                                .fill(self.accent.soft_bg(pal.mode))
                                                                .rounding(egui::Rounding::same(10.0)),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.lyrics_manual_until = 0.0;
                                                        }
                                                    }
                                                },
                                            );
                                        });
                                        ui.add_space(SPACE_MD);

                                        if self.lyrics.is_empty() {
                                            ui.add_space(80.0);
                                            ui.vertical_centered(|ui| {
                                                ui.label(
                                                    egui::RichText::new(tr(
                                                        lang,
                                                        "Belum ada lirik untuk lagu ini",
                                                        "No lyrics found for this track",
                                                    ))
                                                    .strong()
                                                    .size(22.0)
                                                    .color(pal.text_secondary),
                                                );
                                                ui.add_space(12.0);
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            egui::RichText::new(tr(
                                                                lang,
                                                                "🔍 Cari & Tanamkan Lirik",
                                                                "🔍 Search & Embed Lyrics",
                                                            ))
                                                            .strong()
                                                            .size(13.0)
                                                            .color(pal.text_on_accent),
                                                        )
                                                        .fill(acc_fill)
                                                        .rounding(egui::Rounding::same(16.0)),
                                                    )
                                                    .clicked()
                                                {
                                                    self.trigger_lrclib_fetch(ctx, time_now);
                                                }
                                            });
                                        } else {
                                            let scroll_h = (ui.available_height() - SPACE_MD).max(200.0);
                                            let mut desired_center_y: Option<f32> = None;
                                            let dt = ui.input(|i| i.unstable_dt).clamp(0.001, 0.05);
                                            let mut sa = egui::ScrollArea::vertical()
                                                .id_salt("spotify_fs_lyrics_scroll")
                                                .max_height(scroll_h)
                                                .auto_shrink([false, false]);
                                            if auto_follow {
                                                sa = sa.vertical_scroll_offset(self.lyrics_scroll_y);
                                            }
                                            let out = sa.show(ui, |ui| {
                                                ui.set_width(col_w - 14.0);
                                                let content_top = ui.cursor().top();
                                                if self.lyrics.is_synced {
                                                    ui.add_space((scroll_h * 0.28).max(48.0));
                                                }
                                                for (li, line) in self.lyrics.lines.iter().enumerate() {
                                                    let is_cur = active_lyric_idx == Some(li);
                                                    let is_past = active_lyric_idx
                                                        .map(|a| li < a)
                                                        .unwrap_or(false);
                                                    let txt_col = if is_cur {
                                                        match pal.mode {
                                                            ThemeMode::Dark => egui::Color32::WHITE,
                                                            ThemeMode::Light => pal.text_primary,
                                                        }
                                                    } else if is_past {
                                                        pal.text_primary.gamma_multiply(0.36)
                                                    } else {
                                                        pal.text_primary.gamma_multiply(0.68)
                                                    };
                                                    let font_sz = if is_cur { 30.0 } else { 25.0 };
                                                    let (primary_txt, sub_trans) =
                                                        self.resolve_lyric_line_display(li);
                                                    let y_start = ui.cursor().top() - content_top;
                                                    let lbl = egui::Label::new(
                                                        egui::RichText::new(primary_txt)
                                                            .strong()
                                                            .size(font_sz)
                                                            .color(txt_col),
                                                    )
                                                    .wrap()
                                                    .sense(if line.time_sec.is_some() {
                                                        egui::Sense::click()
                                                    } else {
                                                        egui::Sense::hover()
                                                    });
                                                    let mut resp = ui.add(lbl);
                                                    if let Some(tr_txt) = sub_trans {
                                                        ui.add_space(2.0);
                                                        let sub_resp = ui.add(
                                                            egui::Label::new(
                                                                egui::RichText::new(tr_txt)
                                                                    .size(if is_cur { 19.0 } else { 16.5 })
                                                                    .color(txt_col.gamma_multiply(0.74)),
                                                            )
                                                            .wrap()
                                                            .sense(if line.time_sec.is_some() {
                                                                egui::Sense::click()
                                                            } else {
                                                                egui::Sense::hover()
                                                            }),
                                                        );
                                                        resp = resp.union(sub_resp);
                                                    }
                                                    let y_end = ui.cursor().top() - content_top;
                                                    if is_cur {
                                                        desired_center_y =
                                                            Some((y_start + y_end) * 0.5);
                                                    }
                                                    if line.time_sec.is_some() {
                                                        if resp.hovered() {
                                                            ui.ctx().set_cursor_icon(
                                                                egui::CursorIcon::PointingHand,
                                                            );
                                                            ui.painter().rect_filled(
                                                                resp.rect.expand2(egui::vec2(8.0, 4.0)),
                                                                egui::Rounding::same(8.0),
                                                                egui::Color32::from_rgba_unmultiplied(
                                                                    255, 255, 255, 16,
                                                                ),
                                                            );
                                                        }
                                                        if resp.clicked() {
                                                            if let Some(t) = line.time_sec {
                                                                seek_to_lyric = Some(t);
                                                            }
                                                        }
                                                    }
                                                    ui.add_space(14.0);
                                                }
                                                if self.lyrics.is_synced {
                                                    ui.add_space((scroll_h * 0.42).max(64.0));
                                                }
                                            });
                                            let pointer_in = ui
                                                .input(|i| i.pointer.hover_pos())
                                                .map(|p| out.inner_rect.contains(p))
                                                .unwrap_or(false);
                                            if pointer_in
                                                && ui.input(|i| i.raw_scroll_delta.y.abs() > 0.5)
                                            {
                                                self.lyrics_manual_until = time_now + 4.0;
                                            }
                                            if auto_follow {
                                                let max_off = (out.content_size.y
                                                    - out.inner_rect.height())
                                                .max(0.0);
                                                if let Some(cy) = desired_center_y {
                                                    self.lyrics_target_y = (cy
                                                        - out.inner_rect.height() * 0.42)
                                                        .clamp(0.0, max_off);
                                                } else {
                                                    self.lyrics_target_y = 0.0;
                                                }
                                                let diff =
                                                    self.lyrics_target_y - self.lyrics_scroll_y;
                                                if diff.abs() < 0.6 {
                                                    self.lyrics_scroll_y = self.lyrics_target_y;
                                                } else {
                                                    self.lyrics_scroll_y +=
                                                        diff * (8.5 * dt).min(1.0);
                                                    ctx.request_repaint();
                                                }
                                            } else {
                                                self.lyrics_scroll_y = out.state.offset.y;
                                            }
                                        }
                                    },
                                );
                            },
                        );
                    }

                    NowPlayingMode::Cover => {
                        let avail = ui.available_size();
                        let col_w = (avail.x - 64.0).clamp(480.0, 900.0);
                        let art_side = (avail.y * 0.48).clamp(220.0, 380.0);
                        let audio_energy =
                            ((self.vu_left + self.vu_right) * 0.5).clamp(0.0, 1.0);
                        let play_count = self.play_counts.get(&track.path).copied().unwrap_or(0);
                        let is_fav = self.favorites.contains(&track.path);

                        egui::ScrollArea::vertical()
                            .id_salt("spotify_fs_cover_scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_width(avail.x);
                                ui.add_space(SPACE_MD);
                                ui.vertical_centered(|ui| {
                                    cover_gesture = self.render_np_hero_art(
                                        ui,
                                        art_side,
                                        is_playing,
                                        dom,
                                        audio_energy,
                                        pal,
                                    );
                                    ui.add_space(SPACE_LG);
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&track.judul)
                                                .strong()
                                                .size(24.0)
                                                .color(pal.text_primary),
                                        )
                                        .wrap(),
                                    );
                                    ui.add_space(4.0);
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(format!(
                                                "{}  •  {}",
                                                track.artis, track.album
                                            ))
                                            .size(14.0)
                                            .color(pal.text_secondary),
                                        )
                                        .wrap(),
                                    );
                                });
                                ui.add_space(24.0);

                                // Dua kartu simetris terpusat ala Spotify: "Tentang Artis & Album" & "Kredit & Audio"
                                ui.vertical_centered(|ui| {
                                    let card_w = ((col_w - SPACE_MD) * 0.5).floor();
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(col_w, 10.0),
                                        egui::Layout::left_to_right(egui::Align::TOP),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = SPACE_MD;

                                    // Kartu Kiri: Tentang Lagu & Antrean
                                    egui::Frame::none()
                                        .fill(pal.glass_card)
                                        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                        .rounding(egui::Rounding::same(16.0))
                                        .inner_margin(egui::Margin::same(SPACE_LG))
                                        .show(ui, |ui| {
                                            ui.set_width(card_w - SPACE_LG * 2.0);
                                            ui.set_min_height(156.0);
                                            ui.label(
                                                egui::RichText::new(tr(
                                                    lang,
                                                    "Tentang lagu & artis",
                                                    "About track & artist",
                                                ))
                                                .strong()
                                                .size(15.0)
                                                .color(pal.text_primary),
                                            );
                                            ui.add_space(SPACE_SM);
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(format!(
                                                        "{}: {}",
                                                        tr(lang, "Artis", "Artist"),
                                                        track.artis
                                                    ))
                                                    .size(12.5)
                                                    .color(pal.text_secondary),
                                                )
                                                .wrap(),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(format!(
                                                        "{}: {} {}",
                                                        tr(lang, "Album", "Album"),
                                                        track.album,
                                                        track
                                                            .tahun
                                                            .map(|y| format!("({})", y))
                                                            .unwrap_or_default()
                                                    ))
                                                    .size(12.5)
                                                    .color(pal.text_secondary),
                                                )
                                                .wrap(),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(format!(
                                                        "{}: {}  •  {}x {}",
                                                        tr(lang, "Genre", "Genre"),
                                                        if track.genre.is_empty() {
                                                            "-"
                                                        } else {
                                                            &track.genre
                                                        },
                                                        play_count,
                                                        tr(lang, "diputar", "plays")
                                                    ))
                                                    .size(12.5)
                                                    .color(pal.text_secondary),
                                                )
                                                .wrap(),
                                            );
                                            ui.add_space(SPACE_SM);
                                            ui.horizontal_wrapped(|ui| {
                                                ui.spacing_mut().item_spacing =
                                                    egui::vec2(6.0, 6.0);
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            egui::RichText::new(if is_fav {
                                                                tr(lang, "♥ Favorit", "♥ Favorite")
                                                            } else {
                                                                tr(lang, "♡ Favorit", "♡ Favorite")
                                                            })
                                                            .size(11.5)
                                                            .color(if is_fav {
                                                                pal.danger_red
                                                            } else {
                                                                pal.text_primary
                                                            }),
                                                        )
                                                        .fill(pal.glass_pill)
                                                        .rounding(egui::Rounding::same(12.0)),
                                                    )
                                                    .clicked()
                                                {
                                                    self.toggle_favorite_path(track.path.clone());
                                                }
                                                if let Some((ni, next_t)) = up_next.as_ref() {
                                                    let short_next: String =
                                                        if next_t.judul.chars().count() > 24 {
                                                            format!(
                                                                "{}…",
                                                                next_t
                                                                    .judul
                                                                    .chars()
                                                                    .take(24)
                                                                    .collect::<String>()
                                                            )
                                                        } else {
                                                            next_t.judul.clone()
                                                        };
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                egui::RichText::new(format!(
                                                                    "⏭ {}",
                                                                    short_next
                                                                ))
                                                                .size(11.5)
                                                                .color(acc_txt),
                                                            )
                                                            .fill(pal.glass_pill)
                                                            .rounding(egui::Rounding::same(12.0)),
                                                        )
                                                        .on_hover_text(format!(
                                                            "{}: {}",
                                                            tr(
                                                                lang,
                                                                "Putar lagu berikutnya",
                                                                "Play up next track"
                                                            ),
                                                            next_t.judul
                                                        ))
                                                        .clicked()
                                                    {
                                                        play_up_next_idx = Some(*ni);
                                                    }
                                                }
                                            });
                                        });

                                    // Kartu Kanan: Kredit & Spesifikasi Audio
                                    egui::Frame::none()
                                        .fill(pal.glass_card)
                                        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                        .rounding(egui::Rounding::same(16.0))
                                        .inner_margin(egui::Margin::same(SPACE_LG))
                                        .show(ui, |ui| {
                                            ui.set_width(card_w - SPACE_LG * 2.0);
                                            ui.set_min_height(156.0);
                                            ui.label(
                                                egui::RichText::new(tr(
                                                    lang,
                                                    "Kredit & Spesifikasi Audio",
                                                    "Credits & Audio Specs",
                                                ))
                                                .strong()
                                                .size(15.0)
                                                .color(pal.text_primary),
                                            );
                                            ui.add_space(SPACE_SM);
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(format!(
                                                        "{}: {}  •  {}",
                                                        tr(lang, "Format", "Format"),
                                                        track.format_audio,
                                                        track.file_size_str()
                                                    ))
                                                    .size(12.5)
                                                    .color(pal.text_secondary),
                                                )
                                                .wrap(),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(track.tech_spec_full())
                                                        .size(12.5)
                                                        .color(pal.text_secondary),
                                                )
                                                .wrap(),
                                            );
                                            ui.add_space(SPACE_SM);
                                            ui.horizontal_wrapped(|ui| {
                                                ui.spacing_mut().item_spacing =
                                                    egui::vec2(6.0, 6.0);
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            egui::RichText::new(tr(
                                                                lang,
                                                                "🎛 Buka Equalizer",
                                                                "🎛 Open Equalizer",
                                                            ))
                                                            .size(11.5)
                                                            .color(acc_txt),
                                                        )
                                                        .fill(pal.glass_pill)
                                                        .rounding(egui::Rounding::same(12.0)),
                                                    )
                                                    .clicked()
                                                {
                                                    self.show_eq_window = !self.show_eq_window;
                                                }
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            egui::RichText::new(tr(
                                                                lang,
                                                                "🏷 Edit Tag & Cover",
                                                                "🏷 Edit Tag & Cover",
                                                            ))
                                                            .size(11.5)
                                                            .color(pal.text_primary),
                                                        )
                                                        .fill(pal.glass_pill)
                                                        .rounding(egui::Rounding::same(12.0)),
                                                    )
                                                    .clicked()
                                                {
                                                    self.open_tag_editor(idx);
                                                }
                                            });
                                        });
                                        },
                                    );
                                });
                                ui.add_space(28.0);
                            });
                    }

                    NowPlayingMode::Vinyl
                    | NowPlayingMode::VuMeter
                    | NowPlayingMode::Spectrum => {
                        egui::Frame::none()
                            .inner_margin(egui::Margin::symmetric(24.0, SPACE_MD))
                            .show(ui, |ui| {
                                self.render_now_playing(ui, ctx, is_playing, pal);
                            });
                    }
                }
            },
        );

        if exit_fs {
            self.set_fullscreen(ctx, false, time_now);
        }
        match cover_gesture {
            CoverGesture::TogglePlay => self.toggle_play_pause(ctx),
            CoverGesture::Next => {
                self.np_slide_dir = 1.0;
                if let Some(next_idx) = self.hitung_lagu_berikutnya(true) {
                    self.putar_lagu_internal(ctx, next_idx, true);
                }
            }
            CoverGesture::Prev => {
                self.np_slide_dir = -1.0;
                self.putar_sebelumnya(ctx);
            }
            CoverGesture::None => {}
        }
        if let Some(ni) = play_up_next_idx {
            self.putar_lagu_internal(ctx, ni, true);
        }
        if let Some(t) = seek_to_lyric {
            let target = (t - self.current_lyrics_offset()).max(0.0);
            let _ = self.sink.try_seek(Duration::from_secs_f32(target));
            self.lyrics_manual_until = 0.0;
        }
    }

    /// Hero Album Art dengan aura glow dominan reaktif audio, cross-fade halus, & gestur swipe
    fn render_np_hero_art(
        &mut self,
        ui: &mut egui::Ui,
        art_side: f32,
        is_playing: bool,
        ambient_col: egui::Color32,
        audio_energy: f32,
        pal: &ThemePalette,
    ) -> CoverGesture {
        let (art_rect, resp) =
            ui.allocate_exact_size(egui::vec2(art_side, art_side), egui::Sense::click_and_drag());

        let mut gesture = CoverGesture::None;
        if resp.dragged() {
            self.np_swipe_dx = (self.np_swipe_dx + resp.drag_delta().x).clamp(-110.0, 110.0);
        }
        if resp.drag_stopped() {
            if self.np_swipe_dx <= -54.0 {
                gesture = CoverGesture::Next;
            } else if self.np_swipe_dx >= 54.0 {
                gesture = CoverGesture::Prev;
            }
            self.np_swipe_dx = 0.0;
        } else if resp.clicked() && resp.drag_delta().length() < 2.0 {
            gesture = CoverGesture::TogglePlay;
        }

        let slide_off = (1.0 - ease_out_cubic(self.np_slide_t)) * 32.0 * self.np_slide_dir;
        let shifted_rect = art_rect.translate(egui::vec2(self.np_swipe_dx * 0.65 + slide_off, 0.0));
        let p = ui.painter();

        // Aura glow dominan cover yang bernapas lembut mengikuti energi audio
        paint_ambient_halo(
            p,
            shifted_rect.center(),
            art_side * (0.86 + audio_energy * 0.14),
            ambient_col,
            0.85 + audio_energy * 0.65,
            pal,
        );

        // Bayangan melayang dua lapis (hitam dalam + bias warna dominan)
        p.rect_filled(
            shifted_rect.translate(egui::vec2(0.0, 14.0)).expand(4.0),
            egui::Rounding::same(20.0),
            pal.shadow_color,
        );
        p.rect_filled(
            shifted_rect.translate(egui::vec2(0.0, 8.0)).expand(1.5),
            egui::Rounding::same(18.0),
            egui::Color32::from_rgba_unmultiplied(
                ambient_col.r(),
                ambient_col.g(),
                ambient_col.b(),
                if pal.mode == ThemeMode::Dark { 34 } else { 26 },
            ),
        );

        let draw_rect = if resp.hovered() && !resp.dragged() {
            shifted_rect.expand(2.0)
        } else {
            shifted_rect
        };

        if self.album_art.is_some() || self.album_art_prev.is_some() {
            if !paint_cover_crossfade(
                ui,
                draw_rect,
                self.album_art_prev.as_ref(),
                self.album_art.as_ref(),
                self.art_fade,
                16.0,
            ) {
                paint_empty_cover_placeholder(
                    ui.painter(),
                    draw_rect,
                    false,
                    self.accent,
                    pal,
                    16.0,
                );
            }
        } else {
            paint_empty_cover_placeholder(ui.painter(), draw_rect, false, self.accent, pal, 16.0);
        }

        // Bingkai kaca + kilau tepi atas
        ui.painter().rect_stroke(
            draw_rect,
            egui::Rounding::same(16.0),
            egui::Stroke::new(
                1.5_f32,
                if resp.hovered() {
                    self.accent.border_tint(pal.mode)
                } else {
                    pal.glass_border_strong
                },
            ),
        );
        paint_glass_specular_top(ui.painter(), draw_rect, 16.0, pal);

        // Overlay kaca interaktif saat hover untuk Putar / Jeda instan
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            let p2 = ui.painter();
            p2.rect_filled(
                draw_rect,
                egui::Rounding::same(16.0),
                egui::Color32::from_black_alpha(64),
            );
            let c = draw_rect.center();
            p2.circle_filled(c, 28.0, pal.glass_modal);
            p2.circle_stroke(
                c,
                28.0,
                egui::Stroke::new(1.5_f32, self.accent.fill_accent(pal.mode)),
            );
            let fg = pal.text_primary;
            if is_playing {
                p2.rect_filled(
                    egui::Rect::from_center_size(egui::pos2(c.x - 5.0, c.y), egui::vec2(4.2, 16.0)),
                    egui::Rounding::same(1.5),
                    fg,
                );
                p2.rect_filled(
                    egui::Rect::from_center_size(egui::pos2(c.x + 5.0, c.y), egui::vec2(4.2, 16.0)),
                    egui::Rounding::same(1.5),
                    fg,
                );
            } else {
                let tri = vec![
                    egui::pos2(c.x - 5.5, c.y - 9.0),
                    egui::pos2(c.x + 9.5, c.y),
                    egui::pos2(c.x - 5.5, c.y + 9.0),
                ];
                p2.add(egui::Shape::convex_polygon(tri, fg, egui::Stroke::NONE));
            }
        }

        if self.np_swipe_dx.abs() > 24.0 {
            let p2 = ui.painter();
            let icon = if self.np_swipe_dx < 0.0 { "⏭" } else { "⏮" };
            let hc = egui::pos2(
                if self.np_swipe_dx < 0.0 {
                    art_rect.right() - 26.0
                } else {
                    art_rect.left() + 26.0
                },
                art_rect.center().y,
            );
            p2.circle_filled(hc, 22.0, pal.glass_modal);
            p2.circle_stroke(
                hc,
                22.0,
                egui::Stroke::new(1.4_f32, self.accent.fill_accent(pal.mode)),
            );
            p2.text(
                hc,
                egui::Align2::CENTER_CENTER,
                icon,
                egui::FontId::proportional(18.0),
                self.accent.text_accent(pal.mode),
            );
        }

        let _ = resp.on_hover_text(tr(
            self.language,
            "Klik: Putar / Jeda • Geser kiri/kanan: Ganti lagu",
            "Click: Play / Pause • Swipe left/right: Skip track",
        ));
        gesture
    }

    /// Bar tombol aksi cepat bergaya Glass Pill pada Now Playing
    #[allow(clippy::too_many_arguments)]
    fn render_np_quick_actions(
        &self,
        ui: &mut egui::Ui,
        is_fav: bool,
        has_synced_lyrics: bool,
        pal: &ThemePalette,
        do_toggle_fav: &mut bool,
        do_open_add_playlist: &mut bool,
        do_toggle_eq: &mut bool,
        do_toggle_queue: &mut bool,
        switch_mode: &mut Option<NowPlayingMode>,
    ) {
        let acc_txt = self.accent.text_accent(pal.mode);
        let acc_soft = self.accent.soft_bg(pal.mode);
        let acc_border = self.accent.border_tint(pal.mode);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(SPACE_SM, SPACE_XS);

            // Tombol Favorit
            let fav_bg = if is_fav {
                egui::Color32::from_rgba_unmultiplied(
                    pal.favorite_rose.r(),
                    pal.favorite_rose.g(),
                    pal.favorite_rose.b(),
                    34,
                )
            } else {
                pal.glass_card
            };
            let fav_border = if is_fav {
                pal.favorite_rose
            } else {
                pal.glass_border
            };
            let fav_txt = if is_fav {
                tr(self.language, "♥ Disukai", "♥ Liked")
            } else {
                tr(self.language, "♡ Favorit", "♡ Favorite")
            };
            if ui
                .add(
                    egui::Button::new(egui::RichText::new(fav_txt).size(11.5).strong().color(
                        if is_fav {
                            pal.favorite_rose
                        } else {
                            pal.text_primary
                        },
                    ))
                    .fill(fav_bg)
                    .stroke(egui::Stroke::new(1.0_f32, fav_border))
                    .rounding(egui::Rounding::same(14.0)),
                )
                .on_hover_text(tr(
                    self.language,
                    "Tambah / hapus dari Favorit (F)",
                    "Add / remove from Favorites (F)",
                ))
                .clicked()
            {
                *do_toggle_fav = true;
            }

            // Tombol + Playlist
            if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new("+ Playlist")
                            .size(11.5)
                            .strong()
                            .color(pal.text_primary),
                    )
                    .fill(pal.glass_card)
                    .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                    .rounding(egui::Rounding::same(14.0)),
                )
                .on_hover_text(tr(
                    self.language,
                    "Tambahkan lagu ini ke Playlist",
                    "Add this track to a Playlist",
                ))
                .clicked()
            {
                *do_open_add_playlist = true;
            }

            // Tombol RAMP DSP / Equalizer
            let eq_on = self.dsp_config.enabled;
            let eq_lbl = if eq_on {
                format!("EQ • {}", self.dsp_config.preset.label())
            } else {
                "EQ".to_string()
            };
            let eq_bg = if self.show_eq_window {
                acc_soft
            } else if eq_on {
                pal.hires_gold_bg
            } else {
                pal.glass_card
            };
            let eq_border = if self.show_eq_window {
                acc_border
            } else if eq_on {
                pal.hires_gold.linear_multiply(0.6)
            } else {
                pal.glass_border
            };
            let eq_txt_col = if self.show_eq_window {
                acc_txt
            } else if eq_on {
                pal.hires_gold
            } else {
                pal.text_primary
            };
            if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new(eq_lbl)
                            .size(11.5)
                            .strong()
                            .color(eq_txt_col),
                    )
                    .fill(eq_bg)
                    .stroke(egui::Stroke::new(1.0_f32, eq_border))
                    .rounding(egui::Rounding::same(14.0)),
                )
                .on_hover_text(tr(
                    self.language,
                    "Buka RAMP DSP & Equalizer 10-Band (E)",
                    "Open RAMP DSP & 10-Band Equalizer (E)",
                ))
                .clicked()
            {
                *do_toggle_eq = true;
            }

            // Tombol Antrean
            let q_active = self.show_queue_drawer;
            if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new(tr(self.language, "Antrean", "Queue"))
                            .size(11.5)
                            .strong()
                            .color(if q_active { acc_txt } else { pal.text_primary }),
                    )
                    .fill(if q_active { acc_soft } else { pal.glass_card })
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        if q_active {
                            acc_border
                        } else {
                            pal.glass_border
                        },
                    ))
                    .rounding(egui::Rounding::same(14.0)),
                )
                .on_hover_text(tr(
                    self.language,
                    "Tampilkan / sembunyikan laci Antrean (Q)",
                    "Show / hide Queue drawer (Q)",
                ))
                .clicked()
            {
                *do_toggle_queue = true;
            }

            // Tombol pintas Lirik
            if self.now_playing_mode != NowPlayingMode::Lyrics {
                let lyr_lbl = if has_synced_lyrics {
                    tr(self.language, "Lirik • Sync", "Lyrics • Sync")
                } else {
                    tr(self.language, "Lirik & Info", "Lyrics & Info")
                };
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new(lyr_lbl).size(11.5).strong().color(
                            if has_synced_lyrics {
                                acc_txt
                            } else {
                                pal.text_secondary
                            },
                        ))
                        .fill(if has_synced_lyrics {
                            acc_soft
                        } else {
                            pal.glass_card
                        })
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            if has_synced_lyrics {
                                acc_border
                            } else {
                                pal.glass_border
                            },
                        ))
                        .rounding(egui::Rounding::same(14.0)),
                    )
                    .on_hover_text(tr(
                        self.language,
                        "Buka tampilan Lirik bergerak & Info Audio lengkap",
                        "Open animated Lyrics & full Audio Info view",
                    ))
                    .clicked()
                {
                    *switch_mode = Some(NowPlayingMode::Lyrics);
                }
            }
        });
    }

    /// 4 kartu bento telemetri audio kaca presisi (Format, Sample/Bit, Bitrate, Channel/Ukuran)
    fn render_np_telemetry_bento(
        &self,
        ui: &mut egui::Ui,
        track: &Track,
        total_w: f32,
        pal: &ThemePalette,
    ) {
        let gap = 8.0;
        let card_w = ((total_w - gap * 3.0) / 4.0).floor().max(64.0);
        let card_h = 46.0;

        let sample_val = match (track.bit_depth, track.sample_rate) {
            (Some(b), Some(sr)) => format!("{}-bit / {:.1}k", b, sr as f32 / 1000.0),
            (None, Some(sr)) => format!("{:.1} kHz", sr as f32 / 1000.0),
            (Some(b), None) => format!("{}-bit", b),
            (None, None) => "—".to_string(),
        };
        let bitrate_val = track
            .bitrate
            .filter(|&b| b > 0)
            .map(|b| format!("{} kbps", b))
            .unwrap_or_else(|| "—".to_string());
        let ch_val = match track.channels {
            Some(1) => format!("Mono • {}", track.file_size_str()),
            Some(2) => format!("Stereo • {}", track.file_size_str()),
            Some(n) => format!("{}ch • {}", n, track.file_size_str()),
            None => track.file_size_str(),
        };

        let tier_col = match track.quality {
            QualityTier::HiRes => pal.hires_gold,
            QualityTier::Lossless => pal.sq_teal,
            QualityTier::HighQuality => pal.hq_silver,
            QualityTier::Standard => pal.text_primary,
        };

        let items: [(&str, String, egui::Color32); 4] = [
            ("FORMAT", track.format_audio.clone(), tier_col),
            (
                tr(self.language, "RESOLUSI", "RESOLUTION"),
                sample_val,
                pal.text_primary,
            ),
            ("BITRATE", bitrate_val, pal.text_primary),
            ("CHANNEL", ch_val, pal.text_primary),
        ];

        ui.allocate_ui_with_layout(
            egui::vec2(total_w, card_h),
            egui::Layout::left_to_right(egui::Align::TOP),
            |ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (label, val, val_col) in items {
                    let (r, _) =
                        ui.allocate_exact_size(egui::vec2(card_w, card_h), egui::Sense::hover());
                    let p = ui.painter();
                    p.rect(
                        r,
                        egui::Rounding::same(11.0),
                        pal.glass_card,
                        egui::Stroke::new(1.0_f32, pal.glass_border),
                    );
                    paint_glass_specular_top(p, r, 11.0, pal);

                    let clip = p.with_clip_rect(r.shrink2(egui::vec2(8.0, 4.0)));
                    clip.text(
                        egui::pos2(r.left() + 10.0, r.top() + 13.0),
                        egui::Align2::LEFT_CENTER,
                        label,
                        egui::FontId::proportional(9.0),
                        pal.text_muted,
                    );
                    clip.text(
                        egui::pos2(r.left() + 10.0, r.bottom() - 14.0),
                        egui::Align2::LEFT_CENTER,
                        val,
                        egui::FontId::monospace(11.0),
                        val_col,
                    );
                }
            },
        );
    }

    /// Pratinjau mini lirik tersinkron dengan animasi geser vertikal, cross-fade, & marquee halus
    fn render_np_mini_lyric_card(
        &self,
        ui: &mut egui::Ui,
        width: f32,
        active_line: Option<usize>,
        pos_sec: f32,
        pal: &ThemePalette,
    ) -> bool {
        let card_h = 58.0;
        let (r, resp) = ui.allocate_exact_size(egui::vec2(width, card_h), egui::Sense::click());
        let p = ui.painter();
        let acc_fill = self.accent.fill_accent(pal.mode);
        let acc_txt = self.accent.text_accent(pal.mode);

        let bg = if resp.hovered() {
            pal.glass_card_hover
        } else {
            pal.glass_card
        };
        let border = if resp.hovered() {
            self.accent.border_tint(pal.mode)
        } else {
            pal.glass_border
        };

        p.rect(
            r,
            egui::Rounding::same(12.0),
            bg,
            egui::Stroke::new(1.0_f32, border),
        );
        paint_glass_specular_top(p, r, 12.0, pal);

        // Progres waktu baris lirik aktif (0.0 -> 1.0)
        let line_prog = active_line
            .and_then(|i| {
                let t0 = self.lyrics.lines.get(i)?.time_sec?;
                let t1 = self
                    .lyrics
                    .next_timestamp_after(i)
                    .unwrap_or(t0 + 4.0)
                    .max(t0 + 0.5);
                Some(((pos_sec - t0) / (t1 - t0)).clamp(0.0, 1.0))
            })
            .unwrap_or(0.0);

        // Bar aksen vertikal kiri + progres isi halus
        let bar_bg = egui::Rect::from_min_max(
            egui::pos2(r.left() + 6.0, r.top() + 10.0),
            egui::pos2(r.left() + 9.0, r.bottom() - 10.0),
        );
        p.rect_filled(bar_bg, egui::Rounding::same(1.5), pal.track_rail);
        let filled_h = (bar_bg.height() * (0.28 + 0.72 * line_prog)).min(bar_bg.height());
        let bar_fg = egui::Rect::from_min_size(bar_bg.min, egui::vec2(3.0, filled_h));
        p.rect_filled(bar_fg, egui::Rounding::same(1.5), acc_fill);

        // Garis progres tipis mengalir di dasar kartu
        if line_prog > 0.01 {
            let sweep_w = (r.width() - 28.0).max(10.0) * line_prog;
            let sweep_r = egui::Rect::from_min_size(
                egui::pos2(r.left() + 14.0, r.bottom() - 2.5),
                egui::vec2(sweep_w, 1.8),
            );
            p.rect_filled(
                sweep_r,
                egui::Rounding::same(1.0),
                egui::Color32::from_rgba_unmultiplied(
                    acc_fill.r(),
                    acc_fill.g(),
                    acc_fill.b(),
                    175,
                ),
            );
        }

        let cur_text = active_line
            .and_then(|i| self.lyrics.lines.get(i))
            .map(|l| l.text.as_str())
            .unwrap_or("♪  Instrumental / Intro...");
        let prev_text = self
            .lyric_anim_prev
            .and_then(|i| self.lyrics.lines.get(i))
            .map(|l| l.text.as_str());
        let next_text = match active_line {
            Some(i) => self.lyrics.lines.get(i + 1).map(|l| l.text.as_str()),
            None => self.lyrics.lines.first().map(|l| l.text.as_str()),
        }
        .unwrap_or(tr(
            self.language,
            "Klik untuk melihat lirik penuh",
            "Click to view full lyrics",
        ));

        let text_clip_rect = egui::Rect::from_min_max(
            egui::pos2(r.left() + 16.0, r.top() + 4.0),
            egui::pos2(r.right() - 62.0, r.bottom() - 5.0),
        );
        let clip = p.with_clip_rect(text_clip_rect);
        let avail_text_w = (text_clip_rect.width() - 4.0).max(40.0);

        // Cubic ease-out untuk animasi geser vertikal yang halus & organik
        let t = self.lyric_slide_t.clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - t).powi(3);
        let dir = self.lyric_slide_dir;

        let base_cur_y = r.top() + 20.0;
        let base_next_y = r.bottom() - 16.0;
        let base_x = r.left() + 18.0;

        let font_cur = egui::FontId::proportional(13.5);
        let font_next = egui::FontId::proportional(11.0);

        // Baris lama bergeser keluar ke atas & memudar halus selama transisi
        if t < 0.99 {
            if let Some(pt) = prev_text {
                if pt != cur_text {
                    let prev_y = base_cur_y - dir * 18.0 * ease;
                    let prev_alpha = ((1.0 - ease) * 230.0).round().clamp(0.0, 255.0) as u8;
                    let prev_col = egui::Color32::from_rgba_unmultiplied(
                        pal.text_primary.r(),
                        pal.text_primary.g(),
                        pal.text_primary.b(),
                        prev_alpha,
                    );
                    clip.text(
                        egui::pos2(base_x, prev_y),
                        egui::Align2::LEFT_CENTER,
                        pt,
                        font_cur.clone(),
                        prev_col,
                    );
                }
            }
        }

        // Hitung geser horizontal (marquee lembut) jika teks baris aktif lebih lebar dari kartu
        let galley = ui
            .fonts(|f| f.layout_no_wrap(cur_text.to_string(), font_cur.clone(), pal.text_primary));
        let overflow_x = (galley.size().x - avail_text_w).max(0.0);
        let scroll_x = if overflow_x > 4.0 {
            let norm = ((line_prog - 0.14) / 0.72).clamp(0.0, 1.0);
            let smooth_m = norm * norm * (3.0 - 2.0 * norm);
            overflow_x * smooth_m
        } else {
            0.0
        };

        // Baris aktif baru meluncur masuk dari bawah (atau atas saat mundur) + fade-in
        let cur_y = base_cur_y + dir * 18.0 * (1.0 - ease);
        let cur_alpha = ((0.15 + 0.85 * ease) * 255.0).round().clamp(0.0, 255.0) as u8;
        let cur_col = egui::Color32::from_rgba_unmultiplied(
            pal.text_primary.r(),
            pal.text_primary.g(),
            pal.text_primary.b(),
            cur_alpha,
        );
        clip.text(
            egui::pos2(base_x - scroll_x, cur_y),
            egui::Align2::LEFT_CENTER,
            cur_text,
            font_cur,
            cur_col,
        );

        // Baris berikutnya ikut meluncur lembut di bawahnya
        let next_y = base_next_y + dir * 11.0 * (1.0 - ease);
        let next_alpha = ((0.25 + 0.75 * ease) * pal.text_muted.a() as f32)
            .round()
            .clamp(0.0, 255.0) as u8;
        let next_col = egui::Color32::from_rgba_unmultiplied(
            pal.text_muted.r(),
            pal.text_muted.g(),
            pal.text_muted.b(),
            next_alpha,
        );
        clip.text(
            egui::pos2(base_x, next_y),
            egui::Align2::LEFT_CENTER,
            next_text,
            font_next,
            next_col,
        );

        p.text(
            egui::pos2(r.right() - 12.0, r.center().y),
            egui::Align2::RIGHT_CENTER,
            tr(self.language, "LIRIK ›", "LYRICS ›"),
            egui::FontId::proportional(10.0),
            acc_txt,
        );

        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp.on_hover_text(tr(
            self.language,
            "Klik untuk membuka tampilan Lirik bergerak penuh",
            "Click to open full animated Lyrics view",
        ))
        .clicked()
    }

    /// Kartu mini kaca "Berikutnya" (Up Next) — klik untuk langsung lompat ke lagu berikutnya
    fn render_np_up_next_card(
        &mut self,
        ui: &mut egui::Ui,
        width: f32,
        up_next: Option<&(usize, Track)>,
        pal: &ThemePalette,
        play_up_next_idx: &mut Option<usize>,
        play_random_next: &mut bool,
    ) {
        let card_h = 48.0;
        let can_click = up_next.is_some() || self.shuffle;
        let (r, resp) = ui.allocate_exact_size(
            egui::vec2(width, card_h),
            if can_click {
                egui::Sense::click()
            } else {
                egui::Sense::hover()
            },
        );
        let p = ui.painter();
        let acc_txt = self.accent.text_accent(pal.mode);

        let bg = if can_click && resp.hovered() {
            pal.glass_card_hover
        } else {
            pal.glass_card
        };
        let border = if can_click && resp.hovered() {
            self.accent.border_tint(pal.mode)
        } else {
            pal.glass_border
        };

        p.rect(
            r,
            egui::Rounding::same(12.0),
            bg,
            egui::Stroke::new(1.0_f32, border),
        );
        paint_glass_specular_top(p, r, 12.0, pal);

        if let Some((next_idx, next_track)) = up_next {
            let thumb_r = egui::Rect::from_min_size(
                egui::pos2(r.left() + 8.0, r.center().y - 16.0),
                egui::vec2(32.0, 32.0),
            );
            if let Some(tex) = self.thumb_cache.get_or_request(&next_track.path) {
                paint_cover_in_rect(ui, thumb_r, tex, 7.0);
            } else {
                paint_empty_cover_placeholder(ui.painter(), thumb_r, true, self.accent, pal, 7.0);
            }
            ui.painter().rect_stroke(
                thumb_r,
                egui::Rounding::same(7.0),
                egui::Stroke::new(1.0_f32, pal.glass_border),
            );

            let p2 = ui.painter();
            let text_left = thumb_r.right() + 10.0;
            let text_right = r.right() - 62.0;
            let clip = p2.with_clip_rect(egui::Rect::from_min_max(
                egui::pos2(text_left, r.top() + 4.0),
                egui::pos2(text_right.max(text_left + 40.0), r.bottom() - 4.0),
            ));
            clip.text(
                egui::pos2(text_left, r.top() + 15.0),
                egui::Align2::LEFT_CENTER,
                format!(
                    "{}  •  {}",
                    tr(self.language, "BERIKUTNYA", "UP NEXT"),
                    next_track.judul
                ),
                egui::FontId::proportional(11.5),
                pal.text_primary,
            );
            clip.text(
                egui::pos2(text_left, r.bottom() - 13.0),
                egui::Align2::LEFT_CENTER,
                format!("{}  •  {}", next_track.artis, next_track.album),
                egui::FontId::proportional(10.5),
                pal.text_secondary,
            );

            p2.text(
                egui::pos2(r.right() - 12.0, r.center().y),
                egui::Align2::RIGHT_CENTER,
                format!("{}  ›", format_durasi(next_track.durasi)),
                egui::FontId::monospace(10.5),
                if resp.hovered() {
                    acc_txt
                } else {
                    pal.text_muted
                },
            );

            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp
                .on_hover_text(tr(
                    self.language,
                    "Klik untuk langsung memutar lagu berikutnya",
                    "Click to play the next track now",
                ))
                .clicked()
            {
                *play_up_next_idx = Some(*next_idx);
            }
        } else if self.shuffle {
            p.text(
                egui::pos2(r.left() + 14.0, r.center().y),
                egui::Align2::LEFT_CENTER,
                tr(
                    self.language,
                    "BERIKUTNYA  •  Mode Acak Aktif",
                    "UP NEXT  •  Shuffle Active",
                ),
                egui::FontId::proportional(11.5),
                pal.text_primary,
            );
            p.text(
                egui::pos2(r.right() - 14.0, r.center().y),
                egui::Align2::RIGHT_CENTER,
                tr(self.language, "Acak Berikutnya ›", "Next Shuffle ›"),
                egui::FontId::proportional(10.5),
                acc_txt,
            );
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp
                .on_hover_text(tr(
                    self.language,
                    "Klik untuk memutar lagu acak berikutnya",
                    "Click to play the next shuffled track",
                ))
                .clicked()
            {
                *play_random_next = true;
            }
        } else {
            p.text(
                egui::pos2(r.left() + 14.0, r.center().y),
                egui::Align2::LEFT_CENTER,
                tr(
                    self.language,
                    "BERIKUTNYA  •  Akhir dari antrean saat ini",
                    "UP NEXT  •  End of current queue",
                ),
                egui::FontId::proportional(11.5),
                pal.text_muted,
            );
        }
    }

    fn render_now_playing_meta(&self, ui: &mut egui::Ui, track: &Track, pal: &ThemePalette) {
        ui.label(
            egui::RichText::new(&track.judul)
                .strong()
                .size(24.0)
                .color(pal.text_primary),
        );
        ui.add_space(SPACE_XS);
        ui.label(
            egui::RichText::new(format!("{}  •  {}", track.artis, track.album))
                .size(13.5)
                .color(pal.text_secondary),
        );
        ui.add_space(SPACE_MD);

        ramp_centered_telemetry_pill(ui, track.quality, &track.tech_spec_full(), pal);
    }

    fn render_queue_drawer(&mut self, ctx: &egui::Context, pal: &ThemePalette) {
        if !self.show_queue_drawer {
            self.queue_drag_src = None;
            return;
        }

        let mut click_queue_idx: Option<usize> = None;
        let mut remove_q_pos: Option<usize> = None;
        let mut save_as_playlist = false;
        let lang = self.language;
        let acc_txt = self.accent.text_accent(pal.mode);
        let acc_fill = self.accent.fill_accent(pal.mode);
        let now_q = ctx.input(|i| i.time);

        egui::SidePanel::right("ramp_queue_drawer")
            .resizable(false)
            .exact_width(304.0)
            .frame(
                egui::Frame::none()
                    .fill(egui::Color32::TRANSPARENT)
                    .inner_margin(egui::Margin {
                        left: 0.0,
                        right: SPACE_MD,
                        top: SPACE_MD,
                        bottom: SPACE_MD,
                    }),
            )
            .show(ctx, |ui| {
                let panel_resp = glass_panel_frame(pal.glass_panel, egui::Margin::same(14.0), pal)
                    .show(ui, |ui| {
                        ui.set_min_size(ui.available_size());

                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(tr(lang, "Antrean Putar", "Play Queue"))
                                    .strong()
                                    .size(14.5)
                                    .color(pal.text_primary),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(tr(lang, "Tutup", "Close"))
                                                    .size(11.0)
                                                    .color(pal.text_secondary),
                                            )
                                            .fill(pal.glass_elevated)
                                            .rounding(egui::Rounding::same(10.0)),
                                        )
                                        .clicked()
                                    {
                                        self.show_queue_drawer = false;
                                    }
                                    if !self.play_queue.is_empty()
                                        && ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("+ Playlist")
                                                        .size(10.5)
                                                        .color(acc_txt),
                                                )
                                                .fill(self.accent.soft_bg(pal.mode))
                                                .stroke(egui::Stroke::new(
                                                    1.0_f32,
                                                    self.accent.border_tint(pal.mode),
                                                ))
                                                .rounding(egui::Rounding::same(10.0)),
                                            )
                                            .on_hover_text(tr(
                                                lang,
                                                "Simpan antrean ini sebagai Playlist baru",
                                                "Save this queue as a new Playlist",
                                            ))
                                            .clicked()
                                    {
                                        save_as_playlist = true;
                                    }
                                },
                            );
                        });

                        ui.add_space(SPACE_XS);
                        ui.label(
                            egui::RichText::new(format!(
                                "{} {} • {}",
                                self.play_queue.len(),
                                tr(lang, "lagu", "tracks"),
                                tr(
                                    lang,
                                    "seret ⋮⋮ untuk atur urutan",
                                    "drag ⋮⋮ to reorder",
                                )
                            ))
                            .size(11.0)
                            .color(pal.text_muted),
                        );
                        ui.add_space(SPACE_SM);
                        ui.separator();
                        ui.add_space(SPACE_SM);

                        if self.play_queue.is_empty() {
                            ui.label(
                                egui::RichText::new(tr(
                                    lang,
                                    "Antrean masih kosong.",
                                    "Queue is empty.",
                                ))
                                .size(12.5)
                                .color(pal.text_secondary),
                            );
                            return;
                        }

                        let total = self.play_queue.len();
                        let drag_src = self.queue_drag_src;
                        let ptr = ui.input(|i| i.pointer.hover_pos().or_else(|| i.pointer.interact_pos()));
                        if drag_src.is_some() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                        }
                        let mut drop_pos: Option<usize> = None;

                        egui::ScrollArea::vertical()
                            .id_salt("ramp_queue_scroll")
                            .auto_shrink([false, false])
                            .show_rows(ui, 44.0, total, |ui, range| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                for q_i in range {
                                    let track_idx = self.play_queue[q_i];
                                    let Some(track) = self.playlist.get(track_idx) else {
                                        continue;
                                    };
                                    let active = self.index_aktif == Some(track_idx);
                                    let is_drag = drag_src == Some(q_i);
                                    let (rect, resp) = ui.allocate_exact_size(
                                        egui::vec2(ui.available_width(), 42.0),
                                        egui::Sense::click(),
                                    );
                                    let hovered = resp.hovered()
                                        || ptr.map(|p| rect.contains(p)).unwrap_or(false);

                                    if drag_src.is_some() {
                                        if let Some(pp) = ptr {
                                            if pp.y >= rect.top() - 2.0 && pp.y <= rect.bottom() + 2.0 {
                                                let after = pp.y > rect.center().y;
                                                drop_pos = Some(if after { q_i + 1 } else { q_i });
                                                let ly = if after { rect.bottom() + 1.0 } else { rect.top() - 1.0 };
                                                ui.painter().line_segment(
                                                    [egui::pos2(rect.left() + 6.0, ly), egui::pos2(rect.right() - 6.0, ly)],
                                                    egui::Stroke::new(2.2_f32, acc_fill),
                                                );
                                            }
                                        }
                                    }

                                    if is_drag || active {
                                        ui.painter().rect(
                                            rect,
                                            egui::Rounding::same(8.0),
                                            self.accent.soft_bg(pal.mode),
                                            egui::Stroke::new(1.0_f32, acc_fill),
                                        );
                                    } else if hovered {
                                        ui.painter().rect(
                                            rect,
                                            egui::Rounding::same(8.0),
                                            pal.glass_card_hover,
                                            egui::Stroke::new(1.0_f32, pal.glass_border),
                                        );
                                    }

                                    let mut act_clicked = false;
                                    let inner = rect.shrink2(egui::vec2(8.0, 4.0));
                                    let mut child = ui.new_child(
                                        egui::UiBuilder::new()
                                            .max_rect(inner)
                                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                                    );
                                    child.set_clip_rect(inner.intersect(ui.clip_rect()));
                                    child.spacing_mut().item_spacing.x = 6.0;

                                    let (gr, gr_resp) = child.allocate_exact_size(
                                        egui::vec2(14.0, 28.0),
                                        egui::Sense::drag(),
                                    );
                                    let gc = gr.center();
                                    let gcol = if is_drag || gr_resp.hovered() {
                                        acc_txt
                                    } else {
                                        pal.text_muted
                                    };
                                    for dy in [-4.0_f32, 0.0, 4.0] {
                                        for dx in [-2.0_f32, 2.0] {
                                            child.painter().circle_filled(egui::pos2(gc.x + dx, gc.y + dy), 1.15, gcol);
                                        }
                                    }
                                    if gr_resp.drag_started() {
                                        self.queue_drag_src = Some(q_i);
                                    }

                                    let info_w = (child.available_width() - 26.0).max(80.0);
                                    child.allocate_ui_with_layout(
                                        egui::vec2(info_w, 34.0),
                                        egui::Layout::top_down(egui::Align::LEFT),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.y = 1.0;
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(&track.judul)
                                                        .size(12.0)
                                                        .color(if active { acc_txt } else { pal.text_primary }),
                                                )
                                                .truncate(),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(format!("{} • {}", track.artis, track.durasi_str))
                                                        .size(10.0)
                                                        .color(pal.text_secondary),
                                                )
                                                .truncate(),
                                            );
                                        },
                                    );

                                    if hovered
                                        && child
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("×")
                                                        .size(12.0)
                                                        .color(pal.text_muted),
                                                )
                                                .frame(false),
                                            )
                                            .on_hover_text(tr(
                                                lang,
                                                "Hapus dari antrean",
                                                "Remove from queue",
                                            ))
                                            .clicked()
                                    {
                                        remove_q_pos = Some(q_i);
                                        act_clicked = true;
                                    }

                                    if !act_clicked && drag_src.is_none() && resp.clicked() {
                                        click_queue_idx = Some(track_idx);
                                    }
                                }
                            });

                        if let Some(src) = self.queue_drag_src {
                            if ui.input(|i| i.pointer.any_released()) {
                                if let Some(target) = drop_pos {
                                    if src < self.play_queue.len() && target != src && target != src + 1 {
                                        let item = self.play_queue.remove(src);
                                        let dst = if target > src { target - 1 } else { target };
                                        self.play_queue.insert(dst.min(self.play_queue.len()), item);
                                        self.queue_pos = self
                                            .index_aktif
                                            .and_then(|ai| self.play_queue.iter().position(|&x| x == ai));
                                    }
                                }
                                self.queue_drag_src = None;
                            }
                        }
                    });
                paint_glass_specular_top(ui.painter(), panel_resp.response.rect, PANEL_RADIUS, pal);
            });

        if save_as_playlist {
            let entries: Vec<PlaylistEntry> = self
                .play_queue
                .iter()
                .filter_map(|&ti| self.playlist.get(ti))
                .map(PlaylistEntry::from_track)
                .collect();
            if !entries.is_empty() {
                let name = format!(
                    "{} ({} {})",
                    tr(lang, "Antrean", "Queue"),
                    entries.len(),
                    tr(lang, "lagu", "tracks")
                );
                let mut pl = UserPlaylist::new(name.clone());
                pl.entries = entries;
                self.user_playlists.push(pl);
                self.playlist_cache_dirty = true;
                self.simpan_config();
                self.show_notice(
                    format!(
                        "{} \"{}\"",
                        tr(lang, "Antrean disimpan sebagai", "Queue saved as"),
                        name
                    ),
                    now_q,
                );
            }
        } else if let Some(rp) = remove_q_pos {
            if rp < self.play_queue.len() {
                self.play_queue.remove(rp);
                self.queue_pos = self
                    .index_aktif
                    .and_then(|ai| self.play_queue.iter().position(|&x| x == ai));
            }
        } else if let Some(idx) = click_queue_idx {
            self.putar_lagu_internal(ctx, idx, true);
        }
    }

    fn render_folder_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette) {
        let mut open = self.buka_kelola_folder;
        let mut add_folder: Option<PathBuf> = None;
        let mut do_rescan = false;
        let mut remove_idx: Option<usize> = None;
        let acc_fill = self.accent.fill_accent(pal.mode);

        let lang = self.language;
        egui::Window::new(tr(lang, "Kelola Folder Pustaka", "Manage Library Folders"))
            .open(&mut open)
            .collapsible(false)
            .default_width(460.0)
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(pal.glass_modal)
                    .stroke(egui::Stroke::new(1.0_f32, pal.glass_border_strong))
                    .rounding(egui::Rounding::same(14.0)),
            )
            .show(ctx, |ui| {
                ui.add_space(SPACE_XS);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(tr(lang, "+ Tambah Folder", "+ Add Folder"))
                                    .strong()
                                    .color(pal.text_on_accent),
                            )
                            .fill(acc_fill)
                            .rounding(egui::Rounding::same(16.0)),
                        )
                        .clicked()
                    {
                        if let Some(folder) = FileDialog::new()
                            .set_title(tr(lang, "Tambah Folder Musik", "Add Music Folder"))
                            .pick_folder()
                        {
                            add_folder = Some(folder);
                        }
                    }

                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(tr(lang, "Scan Ulang", "Rescan"))
                                    .color(pal.text_primary),
                            )
                            .fill(pal.glass_elevated)
                            .rounding(egui::Rounding::same(16.0)),
                        )
                        .clicked()
                    {
                        do_rescan = true;
                    }
                });

                ui.add_space(SPACE_SM);
                ui.separator();
                ui.add_space(SPACE_SM);

                if self.daftar_folder.is_empty() {
                    ui.label(
                        egui::RichText::new(tr(
                            lang,
                            "Belum ada folder musik. Klik '+ Tambah Folder' atau Drag & Drop folder/file audio ke jendela.",
                            "No music folders yet. Click '+ Add Folder' or Drag & Drop audio files/folders here.",
                        ))
                        .color(pal.text_secondary),
                    );
                } else {
                    egui::ScrollArea::vertical().max_height(230.0).show(ui, |ui| {
                        for (i, path) in self.daftar_folder.iter().enumerate() {
                            egui::Frame::none()
                                .fill(pal.glass_card)
                                .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                .rounding(egui::Rounding::same(8.0))
                                .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new(tr(lang, "Hapus", "Remove"))
                                                        .size(11.0)
                                                        .color(pal.danger_red),
                                                )
                                                .fill(pal.glass_elevated)
                                                .rounding(egui::Rounding::same(8.0)),
                                            )
                                            .clicked()
                                        {
                                            remove_idx = Some(i);
                                        }
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(path.display().to_string())
                                                    .size(12.0)
                                                    .color(pal.text_primary),
                                            )
                                            .truncate(),
                                        );
                                    });
                                });
                            ui.add_space(SPACE_XS);
                        }
                    });
                }
            });

        self.buka_kelola_folder = open;
        if let Some(folder) = add_folder {
            self.tambah_folder(ctx, folder);
        }
        if do_rescan {
            self.mulai_scan_async(ctx);
        }
        if let Some(idx) = remove_idx {
            self.daftar_folder.remove(idx);
            self.grup_dipilih = None;
            self.simpan_config();
            self.mulai_scan_async(ctx);
        }
    }

    /// Jendela RAMP DSP & 10-Band Audiophile Graphic Equalizer
    fn render_eq_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette) {
        if !self.show_eq_window {
            return;
        }

        let lang = self.language;
        let acc_fill = self.accent.fill_accent(pal.mode);
        let acc_txt = self.accent.text_accent(pal.mode);
        let acc_soft = self.accent.soft_bg(pal.mode);
        let acc_border = self.accent.border_tint(pal.mode);

        let mut open = self.show_eq_window;
        let mut dsp_changed = false;
        let mut dsp_save = false;

        let win_frame = egui::Frame::none()
            .fill(pal.glass_modal)
            .stroke(egui::Stroke::new(1.0_f32, pal.glass_border_strong))
            .rounding(egui::Rounding::same(PANEL_RADIUS))
            .shadow(egui::epaint::Shadow {
                offset: egui::vec2(0.0, 14.0),
                blur: 32.0,
                spread: 0.0,
                color: pal.shadow_color,
            })
            .inner_margin(egui::Margin::same(18.0));

        egui::Window::new("RAMP DSP • 10-Band Equalizer")
            .id(egui::Id::new("ramp_dsp_eq_modal"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, -14.0))
            .fixed_size(egui::vec2(716.0, 622.0))
            .frame(win_frame)
            .show(ctx, |ui| {
                let inner_w = ui.available_width();

                // === HEADER BAR ===
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = SPACE_SM;
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("RAMP DSP  •  10-Band Equalizer")
                                    .strong()
                                    .size(16.0)
                                    .color(pal.text_primary),
                            );
                            let (badge_txt, badge_bg, badge_col) = if self.dsp_config.enabled {
                                (
                                    format!(
                                        "{} • {}",
                                        tr(lang, "AKTIF", "ON"),
                                        self.dsp_config.preset.label()
                                    ),
                                    pal.hires_gold_bg,
                                    pal.hires_gold,
                                )
                            } else {
                                ("BYPASS".to_string(), pal.glass_card, pal.text_muted)
                            };
                            egui::Frame::none()
                                .fill(badge_bg)
                                .stroke(egui::Stroke::new(
                                    1.0_f32,
                                    if self.dsp_config.enabled {
                                        pal.hires_gold.linear_multiply(0.55)
                                    } else {
                                        pal.glass_border
                                    },
                                ))
                                .rounding(egui::Rounding::same(10.0))
                                .inner_margin(egui::Margin::symmetric(8.0, 2.0))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(badge_txt)
                                            .strong()
                                            .size(10.0)
                                            .color(badge_col),
                                    );
                                });
                        });
                        ui.label(
                            egui::RichText::new(tr(
                                lang,
                                "Real-time Biquad Peaking IIR • Soft-Limiter Transparan • L/R Balance",
                                "Real-time Biquad Peaking IIR • Transparent Soft-Limiter • L/R Balance",
                            ))
                            .size(11.0)
                            .color(pal.text_muted),
                        );
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = SPACE_SM;

                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(tr(lang, "Tutup", "Close"))
                                        .size(11.5)
                                        .color(pal.text_secondary),
                                )
                                .fill(pal.glass_elevated)
                                .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                .rounding(egui::Rounding::same(12.0)),
                            )
                            .clicked()
                        {
                            open = false;
                        }

                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("Reset")
                                        .size(11.5)
                                        .color(pal.text_primary),
                                )
                                .fill(pal.glass_card)
                                .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                .rounding(egui::Rounding::same(12.0)),
                            )
                            .on_hover_text(tr(
                                lang,
                                "Kembalikan semua band, Preamp, dan Balance ke 0",
                                "Reset all bands, Preamp, and Balance to 0",
                            ))
                            .clicked()
                        {
                            self.dsp_config.apply_preset(EqPreset::Flat);
                            self.dsp_config.preamp_db = 0.0;
                            self.dsp_config.balance = 0.0;
                            dsp_changed = true;
                            dsp_save = true;
                        }

                        // Master Power Toggle
                        let is_on = self.dsp_config.enabled;
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(if is_on { "EQ: ON" } else { "EQ: OFF" })
                                        .strong()
                                        .size(11.5)
                                        .color(if is_on {
                                            pal.text_on_accent
                                        } else {
                                            pal.text_secondary
                                        }),
                                )
                                .fill(if is_on { acc_fill } else { pal.glass_elevated })
                                .stroke(egui::Stroke::new(
                                    1.0_f32,
                                    if is_on { acc_fill } else { pal.glass_border },
                                ))
                                .rounding(egui::Rounding::same(12.0)),
                            )
                            .on_hover_text(tr(
                                lang,
                                "Aktifkan / Bypass pemrosesan Equalizer secara instan",
                                "Toggle / Bypass Equalizer processing instantly",
                            ))
                            .clicked()
                        {
                            self.dsp_config.enabled = !self.dsp_config.enabled;
                            dsp_changed = true;
                            dsp_save = true;
                        }
                    });
                });

                ui.add_space(SPACE_MD);

                // === PRESET CHIPS BAR ===
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    for preset in EqPreset::SELECTABLE {
                        let active = self.dsp_config.preset == preset;
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(preset.label())
                                        .size(11.5)
                                        .strong()
                                        .color(if active { acc_txt } else { pal.text_secondary }),
                                )
                                .fill(if active { acc_soft } else { pal.glass_card })
                                .stroke(egui::Stroke::new(
                                    1.0_f32,
                                    if active { acc_border } else { pal.glass_border },
                                ))
                                .rounding(egui::Rounding::same(12.0)),
                            )
                            .clicked()
                        {
                            self.dsp_config.apply_preset(preset);
                            if preset != EqPreset::Flat {
                                self.dsp_config.enabled = true;
                            }
                            dsp_changed = true;
                            dsp_save = true;
                        }
                    }
                    if self.dsp_config.preset == EqPreset::Custom {
                        egui::Frame::none()
                            .fill(pal.hires_gold_bg)
                            .stroke(egui::Stroke::new(
                                1.0_f32,
                                pal.hires_gold.linear_multiply(0.6),
                            ))
                            .rounding(egui::Rounding::same(12.0))
                            .inner_margin(egui::Margin::symmetric(9.0, 3.0))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(tr(lang, "Kustom", "Custom"))
                                        .strong()
                                        .size(11.5)
                                        .color(pal.hires_gold),
                                );
                            });
                    }
                });

                ui.add_space(SPACE_MD);

                // === PROFIL IEM / HEADPHONE KUSTOM ===
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        egui::RichText::new(tr(
                            lang,
                            "PROFIL IEM / HEADPHONE",
                            "IEM / HEADPHONE PROFILES",
                        ))
                        .strong()
                        .size(10.0)
                        .color(pal.text_muted),
                    );
                    egui::Frame::none()
                        .fill(pal.glass_pill)
                        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                        .rounding(egui::Rounding::same(11.0))
                        .inner_margin(egui::Margin::symmetric(8.0, 2.0))
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.eq_profile_name_buf)
                                    .frame(false)
                                    .hint_text(tr(
                                        lang,
                                        "Nama IEM/Headphone...",
                                        "IEM/Headphone name...",
                                    ))
                                    .desired_width(140.0),
                            );
                        });
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(tr(
                                    lang,
                                    "+ Simpan Profil",
                                    "+ Save Profile",
                                ))
                                .size(11.0)
                                .strong()
                                .color(acc_txt),
                            )
                            .fill(acc_soft)
                            .stroke(egui::Stroke::new(1.0_f32, acc_border))
                            .rounding(egui::Rounding::same(11.0)),
                        )
                        .clicked()
                    {
                        let name = self.eq_profile_name_buf.trim().to_string();
                        if !name.is_empty() {
                            if let Some(existing) = self
                                .dsp_config
                                .custom_profiles
                                .iter_mut()
                                .find(|p| p.name.eq_ignore_ascii_case(&name))
                            {
                                existing.bands_db = self.dsp_config.bands_db;
                                existing.preamp_db = self.dsp_config.preamp_db;
                            } else {
                                self.dsp_config.custom_profiles.push(CustomEqProfile {
                                    name: name.clone(),
                                    bands_db: self.dsp_config.bands_db,
                                    preamp_db: self.dsp_config.preamp_db,
                                });
                            }
                            self.dsp_config.preset = EqPreset::Custom;
                            self.dsp_config.active_profile_name = Some(name);
                            self.eq_profile_name_buf.clear();
                            dsp_changed = true;
                            dsp_save = true;
                        }
                    }

                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(tr(lang, "Impor AutoEq", "Import AutoEq"))
                                    .size(10.5)
                                    .color(pal.text_primary),
                            )
                            .fill(pal.glass_card)
                            .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                            .rounding(egui::Rounding::same(11.0)),
                        )
                        .on_hover_text(tr(
                            lang,
                            "Impor file AutoEq (.txt) untuk IEM/Headphone Anda",
                            "Import an AutoEq (.txt) profile for your IEM/Headphones",
                        ))
                        .clicked()
                    {
                        if let Some(file) = FileDialog::new()
                            .add_filter("AutoEq Profile", &["txt"])
                            .pick_file()
                        {
                            if let Ok(txt) = fs::read_to_string(&file) {
                                if let Some((pre_opt, bands)) = parse_autoeq_txt(&txt) {
                                    let prof_name = file
                                        .file_stem()
                                        .map(|s| s.to_string_lossy().to_string())
                                        .unwrap_or_else(|| "AutoEq".to_string());
                                    let pre_val = pre_opt.unwrap_or(0.0);
                                    self.dsp_config.enabled = true;
                                    self.dsp_config.preset = EqPreset::Custom;
                                    self.dsp_config.bands_db = bands;
                                    self.dsp_config.preamp_db = pre_val;
                                    self.dsp_config.active_profile_name = Some(prof_name.clone());
                                    if !self
                                        .dsp_config
                                        .custom_profiles
                                        .iter()
                                        .any(|p| p.name.eq_ignore_ascii_case(&prof_name))
                                    {
                                        self.dsp_config.custom_profiles.push(CustomEqProfile {
                                            name: prof_name,
                                            bands_db: bands,
                                            preamp_db: pre_val,
                                        });
                                    }
                                    dsp_changed = true;
                                    dsp_save = true;
                                }
                            }
                        }
                    }

                    // Mode ReplayGain (Off / Track / Album) di kanan baris profil
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for &rg in ReplayGainMode::ALL.iter().rev() {
                            let active = self.dsp_config.replay_gain == rg;
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(rg.label_lang(lang))
                                            .size(10.5)
                                            .strong()
                                            .color(if active {
                                                pal.hires_gold
                                            } else {
                                                pal.text_secondary
                                            }),
                                    )
                                    .fill(if active {
                                        pal.hires_gold_bg
                                    } else {
                                        pal.glass_card
                                    })
                                    .stroke(egui::Stroke::new(
                                        1.0_f32,
                                        if active {
                                            pal.hires_gold.linear_multiply(0.6)
                                        } else {
                                            pal.glass_border
                                        },
                                    ))
                                    .rounding(egui::Rounding::same(10.0)),
                                )
                                .clicked()
                            {
                                self.dsp_config.replay_gain = rg;
                                dsp_changed = true;
                                dsp_save = true;
                            }
                        }
                        ui.label(
                            egui::RichText::new("ReplayGain:")
                                .size(10.5)
                                .color(pal.text_muted),
                        );
                    });
                });

                if !self.dsp_config.custom_profiles.is_empty() {
                    ui.add_space(5.0);
                    let mut apply_prof: Option<usize> = None;
                    let mut del_prof: Option<usize> = None;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                        for (pi, prof) in self.dsp_config.custom_profiles.iter().enumerate() {
                            let active = self
                                .dsp_config
                                .active_profile_name
                                .as_deref()
                                == Some(prof.name.as_str());
                            egui::Frame::none()
                                .fill(if active { acc_soft } else { pal.glass_card })
                                .stroke(egui::Stroke::new(
                                    1.0_f32,
                                    if active { acc_border } else { pal.glass_border },
                                ))
                                .rounding(egui::Rounding::same(11.0))
                                .inner_margin(egui::Margin::symmetric(8.0, 2.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new(&prof.name)
                                                        .size(11.0)
                                                        .strong()
                                                        .color(if active {
                                                            acc_txt
                                                        } else {
                                                            pal.text_primary
                                                        }),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            apply_prof = Some(pi);
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("×")
                                                        .size(11.5)
                                                        .color(pal.text_muted),
                                                )
                                                .frame(false),
                                            )
                                            .on_hover_text(tr(
                                                lang,
                                                "Hapus profil EQ ini",
                                                "Delete this EQ profile",
                                            ))
                                            .clicked()
                                        {
                                            del_prof = Some(pi);
                                        }
                                    });
                                });
                        }
                    });
                    if let Some(pi) = apply_prof {
                        self.dsp_config.apply_custom_profile(pi);
                        dsp_changed = true;
                        dsp_save = true;
                    } else if let Some(pi) = del_prof {
                        let removed = self.dsp_config.custom_profiles.remove(pi);
                        if self.dsp_config.active_profile_name.as_deref()
                            == Some(removed.name.as_str())
                        {
                            self.dsp_config.active_profile_name = None;
                        }
                        dsp_changed = true;
                        dsp_save = true;
                    }
                }

                ui.add_space(SPACE_SM);

                // === LIVE FREQUENCY RESPONSE CURVE ===
                ramp_eq_curve_display(ui, &self.dsp_config, inner_w, 122.0, self.accent, pal);

                ui.add_space(SPACE_MD);

                // === 10-BAND VERTICAL FADERS ===
                let col_w = (inner_w / EQ_BANDS as f32).floor();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for i in 0..EQ_BANDS {
                        ui.allocate_ui_with_layout(
                            egui::vec2(col_w, 198.0),
                            egui::Layout::top_down(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.y = 4.0;
                                let g = self.dsp_config.bands_db[i];
                                let db_str = if g > 0.05 {
                                    format!("+{:.1}", g)
                                } else if g < -0.05 {
                                    format!("{:.1}", g)
                                } else {
                                    "0.0".to_string()
                                };
                                let db_col = if !self.dsp_config.enabled {
                                    pal.text_muted
                                } else if g.abs() > 0.05 {
                                    acc_txt
                                } else {
                                    pal.text_secondary
                                };
                                ui.label(
                                    egui::RichText::new(db_str)
                                        .monospace()
                                        .size(10.0)
                                        .color(db_col),
                                );

                                let fader = ramp_vertical_eq_slider(
                                    ui,
                                    &mut self.dsp_config.bands_db[i],
                                    148.0,
                                    self.dsp_config.enabled,
                                    self.accent,
                                    pal,
                                );
                                if fader.changed() {
                                    self.dsp_config.preset = EqPreset::Custom;
                                    if !self.dsp_config.enabled {
                                        self.dsp_config.enabled = true;
                                    }
                                    dsp_changed = true;
                                }
                                if fader.drag_stopped() || fader.clicked() || fader.double_clicked() {
                                    dsp_save = true;
                                }

                                ui.label(
                                    egui::RichText::new(EQ_LABELS[i])
                                        .strong()
                                        .size(10.5)
                                        .color(pal.text_secondary),
                                );
                            },
                        );
                    }
                });

                ui.add_space(SPACE_SM);
                ui.separator();
                ui.add_space(SPACE_SM);

                // === BOTTOM AUDIOPHILE CONTROLS: PREAMP & L/R BALANCE ===
                let half_w = ((inner_w - SPACE_LG) * 0.5).max(200.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = SPACE_LG;

                    // Preamp Gain
                    ui.allocate_ui(egui::vec2(half_w, 42.0), |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("PREAMP GAIN")
                                        .strong()
                                        .size(10.0)
                                        .color(pal.text_muted),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let p_str = if self.dsp_config.preamp_db > 0.05 {
                                            format!("+{:.1} dB", self.dsp_config.preamp_db)
                                        } else {
                                            format!("{:.1} dB", self.dsp_config.preamp_db)
                                        };
                                        let lbl = ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(p_str)
                                                    .monospace()
                                                    .strong()
                                                    .size(11.0)
                                                    .color(if self.dsp_config.enabled {
                                                        acc_txt
                                                    } else {
                                                        pal.text_muted
                                                    }),
                                            )
                                            .sense(egui::Sense::click()),
                                        );
                                        if lbl
                                            .on_hover_text(tr(
                                                lang,
                                                "Klik ganda untuk reset Preamp ke 0.0 dB",
                                                "Double-click to reset Preamp to 0.0 dB",
                                            ))
                                            .double_clicked()
                                        {
                                            self.dsp_config.preamp_db = 0.0;
                                            dsp_changed = true;
                                            dsp_save = true;
                                        }
                                    },
                                );
                            });

                            let mut pre = self.dsp_config.preamp_db;
                            let sl = ramp_seek_bar(
                                ui,
                                &mut pre,
                                EQ_MIN_DB,
                                EQ_MAX_DB,
                                half_w,
                                true,
                                self.accent,
                                pal,
                            );
                            if sl.double_clicked() {
                                self.dsp_config.preamp_db = 0.0;
                                dsp_changed = true;
                                dsp_save = true;
                            } else if sl.changed() {
                                let snapped = (pre * 2.0).round() / 2.0;
                                self.dsp_config.preamp_db =
                                    if snapped.abs() < 0.35 { 0.0 } else { snapped };
                                if !self.dsp_config.enabled {
                                    self.dsp_config.enabled = true;
                                }
                                dsp_changed = true;
                            }
                            if sl.drag_stopped() || sl.clicked() {
                                dsp_save = true;
                            }
                        });
                    });

                    // L/R Channel Balance
                    ui.allocate_ui(egui::vec2(half_w, 42.0), |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("CHANNEL BALANCE (L / R)")
                                        .strong()
                                        .size(10.0)
                                        .color(pal.text_muted),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let b = self.dsp_config.balance;
                                        let b_str = if b.abs() < 0.03 {
                                            tr(lang, "Tengah (0%)", "Center (0%)").to_string()
                                        } else if b < 0.0 {
                                            format!(
                                                "{} {:.0}%",
                                                tr(lang, "Kiri", "Left"),
                                                b.abs() * 100.0
                                            )
                                        } else {
                                            format!(
                                                "{} {:.0}%",
                                                tr(lang, "Kanan", "Right"),
                                                b * 100.0
                                            )
                                        };
                                        let lbl = ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(b_str)
                                                    .monospace()
                                                    .strong()
                                                    .size(11.0)
                                                    .color(if b.abs() >= 0.03 {
                                                        pal.hires_gold
                                                    } else {
                                                        pal.text_secondary
                                                    }),
                                            )
                                            .sense(egui::Sense::click()),
                                        );
                                        if lbl
                                            .on_hover_text(tr(
                                                lang,
                                                "Klik ganda untuk reset ke Tengah",
                                                "Double-click to reset to Center",
                                            ))
                                            .double_clicked()
                                        {
                                            self.dsp_config.balance = 0.0;
                                            dsp_changed = true;
                                            dsp_save = true;
                                        }
                                    },
                                );
                            });

                            let mut bal = self.dsp_config.balance;
                            let sl = ramp_seek_bar(
                                ui,
                                &mut bal,
                                -1.0,
                                1.0,
                                half_w,
                                true,
                                self.accent,
                                pal,
                            );
                            if sl.double_clicked() {
                                self.dsp_config.balance = 0.0;
                                dsp_changed = true;
                                dsp_save = true;
                            } else if sl.changed() {
                                self.dsp_config.balance = if bal.abs() < 0.04 { 0.0 } else { bal };
                                dsp_changed = true;
                            }
                            if sl.drag_stopped() || sl.clicked() {
                                dsp_save = true;
                            }
                        });
                    });
                });

                ui.add_space(SPACE_SM);

                // === TONE CONTROL (BASS / TREBLE) & SPATIAL (STEREO WIDTH / CROSSFEED) ===
                let quarter_w = ((inner_w - SPACE_MD * 3.0) / 4.0).max(120.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = SPACE_MD;

                    let bass_txt = format!("{:+.1} dB", self.dsp_config.bass_db);
                    let treble_txt = format!("{:+.1} dB", self.dsp_config.treble_db);
                    let width_txt = format!("{:.0}%", self.dsp_config.stereo_width * 100.0);
                    let cf_txt = format!("{:.0}%", self.dsp_config.crossfeed * 100.0);

                    let mut tone_items = [
                        (
                            tr(lang, "BASS BOOST", "BASS BOOST"),
                            &mut self.dsp_config.bass_db,
                            -12.0_f32,
                            12.0_f32,
                            0.0_f32,
                            bass_txt,
                            true,
                        ),
                        (
                            tr(lang, "TREBLE", "TREBLE"),
                            &mut self.dsp_config.treble_db,
                            -12.0_f32,
                            12.0_f32,
                            0.0_f32,
                            treble_txt,
                            true,
                        ),
                        (
                            tr(lang, "STEREO WIDTH", "STEREO WIDTH"),
                            &mut self.dsp_config.stereo_width,
                            0.0_f32,
                            2.0_f32,
                            1.0_f32,
                            width_txt,
                            false,
                        ),
                        (
                            tr(lang, "CROSSFEED", "CROSSFEED"),
                            &mut self.dsp_config.crossfeed,
                            0.0_f32,
                            1.0_f32,
                            0.0_f32,
                            cf_txt,
                            false,
                        ),
                    ];
                    for (lbl, val_ref, min_v, max_v, def_v, val_txt, enable_eq_on_drag) in
                        &mut tone_items
                    {
                        ui.allocate_ui(egui::vec2(quarter_w, 38.0), |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 3.0;
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(*lbl)
                                            .strong()
                                            .size(9.5)
                                            .color(pal.text_muted),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new(val_txt.as_str())
                                                    .monospace()
                                                    .size(10.0)
                                                    .color(acc_txt),
                                            );
                                        },
                                    );
                                });
                                let sl = ramp_seek_bar(
                                    ui,
                                    val_ref,
                                    *min_v,
                                    *max_v,
                                    quarter_w,
                                    true,
                                    self.accent,
                                    pal,
                                );
                                if sl.double_clicked() {
                                    **val_ref = *def_v;
                                    dsp_changed = true;
                                    dsp_save = true;
                                } else if sl.changed() {
                                    if *enable_eq_on_drag && !self.dsp_config.enabled {
                                        self.dsp_config.enabled = true;
                                    }
                                    dsp_changed = true;
                                }
                                if sl.drag_stopped() || sl.clicked() {
                                    dsp_save = true;
                                }
                            });
                        });
                    }
                });
            });

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            open = false;
        }
        self.show_eq_window = open;
        if dsp_changed {
            self.apply_dsp_change(dsp_save);
        } else if dsp_save {
            self.simpan_config();
        }
    }

    fn open_tag_editor(&mut self, track_idx: usize) {
        let Some(t) = self.playlist.get(track_idx) else {
            return;
        };
        let clean_artist = if t.artis == "Unknown Artist" {
            String::new()
        } else {
            t.artis.clone()
        };
        let default_q = if clean_artist.is_empty() {
            t.judul.clone()
        } else {
            format!("{} {}", t.judul, clean_artist)
        };
        self.tag_editor = Some(TagEditorState {
            track_idx,
            path: t.path.clone(),
            title: t.judul.clone(),
            artist: t.artis.clone(),
            album: t.album.clone(),
            genre: t.genre.clone(),
            year_str: t.tahun.map(|y| y.to_string()).unwrap_or_default(),
            track_str: t.track_number.map(|n| n.to_string()).unwrap_or_default(),
            new_cover_path: None,
            new_cover_bytes: None,
            active_picker_tab: 0,
            cover_search_query: default_q.clone(),
            cover_rx: None,
            cover_results: Vec::new(),
            cover_error: None,
            meta_search_query: default_q,
            meta_rx: None,
            meta_results: Vec::new(),
            meta_error: None,
        });
    }

    fn render_tag_editor_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette, now_time: f64) {
        let Some(mut ed) = self.tag_editor.take() else {
            return;
        };

        // Poll hasil pencarian Cover Online
        if let Some(rx) = &ed.cover_rx {
            if let Ok(res) = rx.try_recv() {
                ed.cover_rx = None;
                match res {
                    Ok(cands) => {
                        ed.cover_error = None;
                        ed.cover_results = cands
                            .into_iter()
                            .enumerate()
                            .map(|(idx, c)| {
                                let tex = ctx.load_texture(
                                    format!("online_cover_{}_{}", ed.track_idx, idx),
                                    c.thumb_image.clone(),
                                    egui::TextureOptions::LINEAR,
                                );
                                (c, tex)
                            })
                            .collect();
                    }
                    Err(e) => {
                        ed.cover_results.clear();
                        ed.cover_error = Some(e);
                    }
                }
            }
        }

        // Poll hasil pencarian Metadata Online
        if let Some(rx) = &ed.meta_rx {
            if let Ok(res) = rx.try_recv() {
                ed.meta_rx = None;
                match res {
                    Ok(cands) => {
                        ed.meta_error = None;
                        ed.meta_results = cands;
                    }
                    Err(e) => {
                        ed.meta_results.clear();
                        ed.meta_error = Some(e);
                    }
                }
            }
        }

        let mut open = true;
        let mut cancel_clicked = false;
        let mut should_save = false;
        let lang = self.language;
        let acc_fill = self.accent.fill_accent(pal.mode);
        let acc_txt = self.accent.text_accent(pal.mode);
        let def_pos = ctx.screen_rect().center() - egui::vec2(250.0, 260.0);

        egui::Window::new(tr(lang, "Edit Tag & Cover Art", "Edit Tags & Cover Art"))
            .open(&mut open)
            .collapsible(false)
            .movable(true)
            .resizable(true)
            .default_pos(def_pos)
            .default_size(egui::vec2(500.0, 520.0))
            .min_width(360.0)
            .min_height(300.0)
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(pal.glass_modal)
                    .stroke(egui::Stroke::new(1.2_f32, pal.glass_border_strong))
                    .rounding(egui::Rounding::same(16.0))
                    .shadow(egui::epaint::Shadow {
                        offset: egui::vec2(0.0, 10.0),
                        blur: 28.0,
                        spread: 2.0,
                        color: egui::Color32::from_black_alpha(130),
                    })
                    .inner_margin(egui::Margin::same(16.0)),
            )
            .show(ctx, |ui| {
                let footer_h = 36.0;
                let body_h = (ui.available_height() - footer_h - 10.0).max(160.0);

                egui::ScrollArea::vertical()
                    .id_salt("ramp_tag_editor_body_scroll")
                    .max_height(body_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.label(
                                egui::RichText::new(
                                    ed.path
                                        .file_name()
                                        .map(|n| n.to_string_lossy().to_string())
                                        .unwrap_or_default(),
                                )
                                .size(11.0)
                                .color(pal.text_muted),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let meta_active = ed.active_picker_tab == 2;
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new(tr(
                                                lang,
                                                "🔍 Cari Metadata Online",
                                                "🔍 Search Metadata Online",
                                            ))
                                                .strong()
                                                .size(11.0)
                                                .color(if meta_active { pal.text_on_accent } else { acc_txt }),
                                        )
                                        .fill(if meta_active { acc_fill } else { self.accent.soft_bg(pal.mode) })
                                        .stroke(egui::Stroke::new(1.0_f32, self.accent.border_tint(pal.mode)))
                                        .rounding(egui::Rounding::same(10.0)),
                                    )
                                    .clicked()
                                {
                                    if meta_active {
                                        ed.active_picker_tab = 0;
                                    } else {
                                        ed.active_picker_tab = 2;
                                        if ed.meta_results.is_empty() && ed.meta_rx.is_none() {
                                            ed.meta_rx = Some(spawn_metadata_search(
                                                ed.meta_search_query.clone(),
                                                ctx.clone(),
                                            ));
                                        }
                                    }
                                }
                            });
                        });
                        ui.add_space(SPACE_SM);

                        let field_w = (ui.available_width() - 96.0).max(160.0);
                        egui::Grid::new("ramp_tag_editor_grid")
                            .num_columns(2)
                            .spacing([10.0, 8.0])
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new(tr(lang, "Judul", "Title")).size(12.0).color(pal.text_secondary));
                                ui.add(egui::TextEdit::singleline(&mut ed.title).desired_width(field_w));
                                ui.end_row();

                                ui.label(egui::RichText::new(tr(lang, "Artis", "Artist")).size(12.0).color(pal.text_secondary));
                                ui.add(egui::TextEdit::singleline(&mut ed.artist).desired_width(field_w));
                                ui.end_row();

                                ui.label(egui::RichText::new("Album").size(12.0).color(pal.text_secondary));
                                ui.add(egui::TextEdit::singleline(&mut ed.album).desired_width(field_w));
                                ui.end_row();

                                ui.label(egui::RichText::new("Genre").size(12.0).color(pal.text_secondary));
                                ui.add(egui::TextEdit::singleline(&mut ed.genre).desired_width(field_w));
                                ui.end_row();

                                ui.label(egui::RichText::new(tr(lang, "Tahun / Track", "Year / Track")).size(12.0).color(pal.text_secondary));
                                let half_fw = ((field_w - 8.0) * 0.5).max(70.0);
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut ed.year_str)
                                            .hint_text(tr(lang, "Tahun", "Year"))
                                            .desired_width(half_fw),
                                    );
                                    ui.add(
                                        egui::TextEdit::singleline(&mut ed.track_str)
                                            .hint_text(tr(lang, "No. Track", "Track #"))
                                            .desired_width(half_fw),
                                    );
                                });
                                ui.end_row();
                            });

                        ui.add_space(SPACE_SM);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            let preview_rect = ui.allocate_exact_size(egui::vec2(68.0, 68.0), egui::Sense::hover()).0;
                            ui.painter().rect(
                                preview_rect,
                                egui::Rounding::same(10.0),
                                pal.glass_card,
                                egui::Stroke::new(1.0_f32, pal.glass_border),
                            );
                            if let Some((_, _, _, _, ref tex)) = ed.new_cover_bytes {
                                ui.painter().image(
                                    tex.id(),
                                    preview_rect.shrink(2.0),
                                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                    egui::Color32::WHITE,
                                );
                            } else if ed.new_cover_path.is_none() {
                                if let Some(tex) = self.thumb_cache.get_or_request(&ed.path) {
                                    ui.painter().image(
                                        tex.id(),
                                        preview_rect.shrink(2.0),
                                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                        egui::Color32::WHITE,
                                    );
                                } else {
                                    ui.painter().text(
                                        preview_rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "♪",
                                        egui::FontId::proportional(24.0),
                                        pal.text_muted,
                                    );
                                }
                            } else {
                                ui.painter().text(
                                    preview_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "FILE",
                                    egui::FontId::proportional(13.0),
                                    acc_txt,
                                );
                            }

                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 6.0;
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(tr(
                                                    lang,
                                                    "Pilih File Cover...",
                                                    "Choose Cover File...",
                                                ))
                                                .size(11.5)
                                                .color(pal.text_primary),
                                            )
                                            .fill(pal.glass_pill)
                                            .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                            .rounding(egui::Rounding::same(10.0)),
                                        )
                                        .clicked()
                                    {
                                        if let Some(img_path) = rfd::FileDialog::new()
                                            .add_filter(
                                                tr(lang, "Gambar", "Images"),
                                                &["png", "jpg", "jpeg", "webp"],
                                            )
                                            .pick_file()
                                        {
                                            ed.new_cover_path = Some(img_path);
                                            ed.new_cover_bytes = None;
                                        }
                                    }

                                    let cover_active = ed.active_picker_tab == 1;
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(tr(
                                                    lang,
                                                    "🔍 Cari Cover Online",
                                                    "🔍 Search Cover Online",
                                                ))
                                                .strong()
                                                .size(11.5)
                                                .color(if cover_active { pal.text_on_accent } else { acc_txt }),
                                            )
                                            .fill(if cover_active { acc_fill } else { self.accent.soft_bg(pal.mode) })
                                            .stroke(egui::Stroke::new(1.0_f32, self.accent.border_tint(pal.mode)))
                                            .rounding(egui::Rounding::same(10.0)),
                                        )
                                        .clicked()
                                    {
                                        if cover_active {
                                            ed.active_picker_tab = 0;
                                        } else {
                                            ed.active_picker_tab = 1;
                                            if ed.cover_results.is_empty() && ed.cover_rx.is_none() {
                                                ed.cover_rx = Some(spawn_cover_search(
                                                    ed.cover_search_query.clone(),
                                                    ctx.clone(),
                                                ));
                                            }
                                        }
                                    }
                                });

                                if let Some((_, w, h, lbl, _)) = &ed.new_cover_bytes {
                                    let lbl_s = format!(
                                        "{}: {} ({} × {} px)",
                                        tr(lang, "Dipilih", "Selected"),
                                        lbl,
                                        w,
                                        h
                                    );
                                    ui.horizontal(|ui| {
                                        ui.label(egui::RichText::new(lbl_s).size(11.0).color(acc_txt));
                                        if ui
                                            .small_button("×")
                                            .on_hover_text(tr(lang, "Batalkan cover", "Clear cover"))
                                            .clicked()
                                        {
                                            ed.new_cover_bytes = None;
                                        }
                                    });
                                } else {
                                    let cover_name = ed.new_cover_path.as_ref().map(|cp| {
                                        cp.file_name()
                                            .map(|n| n.to_string_lossy().to_string())
                                            .unwrap_or_default()
                                    });
                                    if let Some(cname) = cover_name {
                                        ui.horizontal(|ui| {
                                            ui.label(egui::RichText::new(cname).size(11.0).color(acc_txt));
                                            if ui
                                                .small_button("×")
                                                .on_hover_text(tr(
                                                    lang,
                                                    "Batalkan cover baru",
                                                    "Clear new cover",
                                                ))
                                                .clicked()
                                            {
                                                ed.new_cover_path = None;
                                            }
                                        });
                                    } else {
                                        ui.label(
                                            egui::RichText::new(tr(
                                                lang,
                                                "Pilih dari file lokal atau cari online",
                                                "Pick a local file or search online",
                                            ))
                                            .size(10.5)
                                            .color(pal.text_muted),
                                        );
                                    }
                                }
                            });
                        });

                        // === PANEL PICKER ONLINE (COVER ART / METADATA) ===
                        if ed.active_picker_tab == 1 {
                            ui.add_space(SPACE_SM);
                            ui.separator();
                            ui.add_space(SPACE_XS);
                            let q_w = (ui.available_width() - 96.0).max(120.0);
                            ui.horizontal(|ui| {
                                let te = ui.add(
                                    egui::TextEdit::singleline(&mut ed.cover_search_query)
                                        .hint_text(tr(
                                            lang,
                                            "Kata kunci cover (Judul / Artis / Album)...",
                                            "Cover keywords (Title / Artist / Album)...",
                                        ))
                                        .desired_width(q_w),
                                );
                                let enter = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                let searching = ed.cover_rx.is_some();
                                if (enter
                                    || ui
                                        .add_enabled(
                                            !searching,
                                            egui::Button::new(
                                                egui::RichText::new(if searching {
                                                    tr(lang, "Mencari...", "Searching...")
                                                } else {
                                                    tr(lang, "Cari Cover", "Search Cover")
                                                })
                                                .strong()
                                                .size(11.5)
                                                .color(pal.text_on_accent),
                                            )
                                            .fill(acc_fill)
                                            .rounding(egui::Rounding::same(10.0)),
                                        )
                                        .clicked())
                                    && !searching
                                {
                                    ed.cover_rx = Some(spawn_cover_search(
                                        ed.cover_search_query.clone(),
                                        ctx.clone(),
                                    ));
                                }
                            });
                            ui.add_space(SPACE_XS);

                            if ed.cover_rx.is_some() {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(
                                        egui::RichText::new(tr(
                                            lang,
                                            "Mengambil cover resolusi tinggi...",
                                            "Fetching high-resolution covers...",
                                        ))
                                        .size(11.5)
                                        .color(pal.text_secondary),
                                    );
                                });
                            } else if let Some(err) = &ed.cover_error {
                                ui.label(egui::RichText::new(err).size(11.5).color(pal.danger_red));
                            } else if !ed.cover_results.is_empty() {
                                let mut picked_cover: Option<usize> = None;
                                let avail_grid_w = (ui.available_width() - 6.0).max(220.0);
                                let cols = ((avail_grid_w / 138.0).floor() as usize).clamp(2, 4);
                                let gap = 8.0_f32;
                                let card_w = ((avail_grid_w - gap * (cols as f32 - 1.0)) / cols as f32).max(100.0);

                                for chunk in (0..ed.cover_results.len()).collect::<Vec<_>>().chunks(cols) {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = gap;
                                        for &ci in chunk {
                                            let (ref cand, ref tex) = ed.cover_results[ci];
                                            let (rect, resp) = ui.allocate_exact_size(
                                                egui::vec2(card_w, card_w + 28.0),
                                                egui::Sense::click(),
                                            );
                                            ui.painter().rect(
                                                rect,
                                                egui::Rounding::same(10.0),
                                                if resp.hovered() { pal.glass_card_hover } else { pal.glass_card },
                                                egui::Stroke::new(
                                                    1.0_f32,
                                                    if resp.hovered() { acc_fill } else { pal.glass_border },
                                                ),
                                            );
                                            let img_r = egui::Rect::from_min_size(
                                                rect.min + egui::vec2(6.0, 6.0),
                                                egui::vec2(card_w - 12.0, card_w - 12.0),
                                            );
                                            ui.painter().image(
                                                tex.id(),
                                                img_r,
                                                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                                egui::Color32::WHITE,
                                            );
                                            let res_r = egui::Rect::from_min_size(
                                                egui::pos2(img_r.left() + 4.0, img_r.bottom() - 20.0),
                                                egui::vec2(78.0, 16.0),
                                            );
                                            ui.painter().rect_filled(
                                                res_r,
                                                egui::Rounding::same(5.0),
                                                egui::Color32::from_black_alpha(195),
                                            );
                                            ui.painter().text(
                                                res_r.center(),
                                                egui::Align2::CENTER_CENTER,
                                                format!("{}×{}", cand.width, cand.height),
                                                egui::FontId::monospace(9.5),
                                                egui::Color32::WHITE,
                                            );
                                            let lbl_r = egui::Rect::from_min_max(
                                                egui::pos2(rect.left() + 6.0, img_r.bottom() + 2.0),
                                                egui::pos2(rect.right() - 6.0, rect.bottom() - 2.0),
                                            );
                                            ui.painter().with_clip_rect(lbl_r).text(
                                                egui::pos2(lbl_r.left(), lbl_r.center().y),
                                                egui::Align2::LEFT_CENTER,
                                                &cand.album,
                                                egui::FontId::proportional(10.5),
                                                pal.text_primary,
                                            );
                                            if resp
                                                .on_hover_text(format!(
                                                    "{} — {}\n{}×{} px ({})",
                                                    cand.album,
                                                    cand.artist,
                                                    cand.width,
                                                    cand.height,
                                                    tr(lang, "Klik untuk pilih", "Click to select")
                                                ))
                                                .clicked()
                                            {
                                                picked_cover = Some(ci);
                                            }
                                        }
                                    });
                                    ui.add_space(6.0);
                                }
                                if let Some(ci) = picked_cover {
                                    let (ref cand, ref tex) = ed.cover_results[ci];
                                    ed.new_cover_bytes = Some((
                                        cand.bytes.clone(),
                                        cand.width,
                                        cand.height,
                                        cand.album.clone(),
                                        tex.clone(),
                                    ));
                                    ed.new_cover_path = None;
                                    ed.active_picker_tab = 0;
                                }
                            }
                        } else if ed.active_picker_tab == 2 {
                            ui.add_space(SPACE_SM);
                            ui.separator();
                            ui.add_space(SPACE_XS);
                            let q_w = (ui.available_width() - 90.0).max(120.0);
                            ui.horizontal(|ui| {
                                let te = ui.add(
                                    egui::TextEdit::singleline(&mut ed.meta_search_query)
                                        .hint_text(tr(
                                            lang,
                                            "Kata kunci lagu (Judul / Artis)...",
                                            "Track keywords (Title / Artist)...",
                                        ))
                                        .desired_width(q_w),
                                );
                                let enter = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                let searching = ed.meta_rx.is_some();
                                if (enter
                                    || ui
                                        .add_enabled(
                                            !searching,
                                            egui::Button::new(
                                                egui::RichText::new(if searching {
                                                    tr(lang, "Mencari...", "Searching...")
                                                } else {
                                                    tr(lang, "Cari Tag", "Search Tags")
                                                })
                                                .strong()
                                                .size(11.5)
                                                .color(pal.text_on_accent),
                                            )
                                            .fill(acc_fill)
                                            .rounding(egui::Rounding::same(10.0)),
                                        )
                                        .clicked())
                                    && !searching
                                {
                                    ed.meta_rx = Some(spawn_metadata_search(
                                        ed.meta_search_query.clone(),
                                        ctx.clone(),
                                    ));
                                }
                            });
                            ui.add_space(SPACE_XS);

                            if ed.meta_rx.is_some() {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(
                                        egui::RichText::new(tr(
                                            lang,
                                            "Mencari metadata lagu online...",
                                            "Searching track metadata online...",
                                        ))
                                        .size(11.5)
                                        .color(pal.text_secondary),
                                    );
                                });
                            } else if let Some(err) = &ed.meta_error {
                                ui.label(egui::RichText::new(err).size(11.5).color(pal.danger_red));
                            } else if !ed.meta_results.is_empty() {
                                let mut picked_meta: Option<usize> = None;
                                for (mi, m) in ed.meta_results.iter().enumerate() {
                                    let (rect, resp) = ui.allocate_exact_size(
                                        egui::vec2(ui.available_width(), 44.0),
                                        egui::Sense::click(),
                                    );
                                    ui.painter().rect(
                                        rect,
                                        egui::Rounding::same(9.0),
                                        if resp.hovered() { pal.glass_card_hover } else { pal.glass_card },
                                        egui::Stroke::new(
                                            1.0_f32,
                                            if resp.hovered() { acc_fill } else { pal.glass_border },
                                        ),
                                    );
                                    let txt_clip = rect.shrink2(egui::vec2(10.0, 2.0));
                                    ui.painter().with_clip_rect(txt_clip).text(
                                        egui::pos2(rect.left() + 10.0, rect.top() + 13.0),
                                        egui::Align2::LEFT_CENTER,
                                        format!("{} — {}", m.title, m.artist),
                                        egui::FontId::proportional(12.0),
                                        pal.text_primary,
                                    );
                                    let yr = m.year.map(|y| y.to_string()).unwrap_or_else(|| "-".to_string());
                                    let dur_s = format_durasi(Duration::from_secs(m.duration_secs));
                                    ui.painter().with_clip_rect(txt_clip).text(
                                        egui::pos2(rect.left() + 10.0, rect.top() + 30.0),
                                        egui::Align2::LEFT_CENTER,
                                        format!("{} • {} • {} • {}", m.album, yr, m.genre, dur_s),
                                        egui::FontId::proportional(10.5),
                                        pal.text_secondary,
                                    );
                                    if resp.clicked() {
                                        picked_meta = Some(mi);
                                    }
                                    ui.add_space(4.0);
                                }
                                if let Some(mi) = picked_meta {
                                    let m = &ed.meta_results[mi];
                                    ed.title = m.title.clone();
                                    ed.artist = m.artist.clone();
                                    ed.album = m.album.clone();
                                    if !m.genre.is_empty() {
                                        ed.genre = m.genre.clone();
                                    }
                                    if let Some(y) = m.year {
                                        ed.year_str = y.to_string();
                                    }
                                    if let Some(tn) = m.track_number {
                                        ed.track_str = tn.to_string();
                                    }
                                    ed.active_picker_tab = 0;
                                }
                            }
                        }
                    });

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(tr(lang, "Simpan ke File", "Save to File"))
                                    .strong()
                                    .size(12.0)
                                    .color(pal.text_on_accent),
                            )
                            .fill(acc_fill)
                            .rounding(egui::Rounding::same(12.0)),
                        )
                        .clicked()
                    {
                        should_save = true;
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(tr(lang, "Batal", "Cancel"))
                                    .size(12.0)
                                    .color(pal.text_secondary),
                            )
                            .fill(pal.glass_pill)
                            .rounding(egui::Rounding::same(12.0)),
                        )
                        .clicked()
                    {
                        cancel_clicked = true;
                    }
                });
            });

        if cancel_clicked || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            open = false;
        }

        if should_save {
            let year = ed.year_str.trim().parse::<u32>().ok();
            let track_num = ed.track_str.trim().parse::<u32>().ok();
            let cover_bytes_ref = ed.new_cover_bytes.as_ref().map(|(b, _, _, _, _)| b.as_slice());
            match save_track_tags(
                &ed.path,
                ed.title.trim(),
                ed.artist.trim(),
                ed.album.trim(),
                ed.genre.trim(),
                year,
                track_num,
                ed.new_cover_path.as_deref(),
                cover_bytes_ref,
            ) {
                Ok(updated) => {
                    self.thumb_cache.invalidate(&ed.path);
                    if let Some(slot) = self.playlist.get_mut(ed.track_idx) {
                        *slot = updated.clone();
                    }
                    if self.index_aktif == Some(ed.track_idx) {
                        self.art_rx = Some(spawn_now_playing_art(ed.path.clone(), ctx.clone()));
                    }
                    self.cache_dirty = true;
                    self.playlist_cache_dirty = true;
                    self.stats_cache_dirty = true;
                    save_library_cache_async(
                        library_cache_path(),
                        self.daftar_folder.clone(),
                        self.playlist.clone(),
                    );
                    self.show_notice(
                        format!(
                            "{} \"{}\"",
                            tr(lang, "Tag berhasil disimpan:", "Tags saved:"),
                            updated.judul
                        ),
                        now_time,
                    );
                    open = false;
                }
                Err(err) => {
                    self.show_notice(
                        format!(
                            "{}: {}",
                            tr(lang, "Gagal simpan tag", "Failed to save tags"),
                            err
                        ),
                        now_time,
                    );
                }
            }
        }

        if open {
            self.tag_editor = Some(ed);
        }
    }

    fn open_batch_tag_editor(&mut self, indices: Vec<usize>) {
        if indices.is_empty() {
            return;
        }
        self.batch_indices = indices;
        self.batch_artist.clear();
        self.batch_album.clear();
        self.batch_genre.clear();
        self.batch_year.clear();
        self.batch_cover_path = None;
        self.batch_editor_open = true;
    }

    fn render_batch_tag_editor_modal(
        &mut self,
        ctx: &egui::Context,
        pal: &ThemePalette,
        now_time: f64,
    ) {
        if !self.batch_editor_open {
            return;
        }
        let lang = self.language;
        let acc_fill = self.accent.fill_accent(pal.mode);
        let acc_txt = self.accent.text_accent(pal.mode);
        let mut open = true;
        let mut do_apply = false;

        let def_pos = ctx.screen_rect().center() - egui::vec2(220.0, 175.0);
        egui::Window::new(tr(
            lang,
            "Edit Tag & Cover Massal (Batch)",
            "Batch Tag & Cover Editor",
        ))
        .open(&mut open)
        .collapsible(false)
        .movable(true)
        .resizable(false)
        .default_pos(def_pos)
        .default_size(egui::vec2(440.0, 340.0))
        .frame(
            egui::Frame::window(&ctx.style())
                .fill(pal.glass_modal)
                .stroke(egui::Stroke::new(1.2_f32, pal.glass_border_strong))
                .rounding(egui::Rounding::same(16.0))
                .inner_margin(egui::Margin::same(16.0)),
        )
        .show(ctx, |ui| {
            ui.label(
                egui::RichText::new(format!(
                    "{} {} {} — {}",
                    tr(lang, "Menerapkan ke", "Applying to"),
                    self.batch_indices.len(),
                    tr(lang, "lagu", "tracks"),
                    tr(
                        lang,
                        "kosongkan kolom yang tidak ingin diubah.",
                        "leave fields blank to keep existing values.",
                    )
                ))
                .size(11.5)
                .color(pal.text_secondary),
            );
            ui.add_space(SPACE_SM);

            let fw = (ui.available_width() - 90.0).max(160.0);
            egui::Grid::new("ramp_batch_tag_grid")
                .num_columns(2)
                .spacing([10.0, 8.0])
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(tr(lang, "Artis", "Artist")).size(12.0));
                    ui.add(egui::TextEdit::singleline(&mut self.batch_artist).desired_width(fw));
                    ui.end_row();

                    ui.label(egui::RichText::new("Album").size(12.0));
                    ui.add(egui::TextEdit::singleline(&mut self.batch_album).desired_width(fw));
                    ui.end_row();

                    ui.label(egui::RichText::new("Genre").size(12.0));
                    ui.add(egui::TextEdit::singleline(&mut self.batch_genre).desired_width(fw));
                    ui.end_row();

                    ui.label(egui::RichText::new(tr(lang, "Tahun", "Year")).size(12.0));
                    ui.add(egui::TextEdit::singleline(&mut self.batch_year).desired_width(fw));
                    ui.end_row();
                });

            ui.add_space(SPACE_SM);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(tr(
                                lang,
                                "Pilih Cover Baru...",
                                "Choose New Cover...",
                            ))
                            .size(11.5)
                            .color(pal.text_primary),
                        )
                        .fill(pal.glass_pill)
                        .rounding(egui::Rounding::same(10.0)),
                    )
                    .clicked()
                {
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter(tr(lang, "Gambar", "Images"), &["png", "jpg", "jpeg", "webp"])
                        .pick_file()
                    {
                        self.batch_cover_path = Some(p);
                    }
                }
                if let Some(ref cp) = self.batch_cover_path {
                    ui.label(
                        egui::RichText::new(
                            cp.file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_default(),
                        )
                        .size(11.0)
                        .color(acc_txt),
                    );
                }
            });

            ui.add_space(SPACE_MD);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(tr(lang, "Terapkan ke Semua", "Apply to All"))
                                .strong()
                                .size(12.0)
                                .color(pal.text_on_accent),
                        )
                        .fill(acc_fill)
                        .rounding(egui::Rounding::same(12.0)),
                    )
                    .clicked()
                {
                    do_apply = true;
                }
            });
        });

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            open = false;
        }
        if do_apply {
            let new_art = self.batch_artist.trim().to_string();
            let new_alb = self.batch_album.trim().to_string();
            let new_gen = self.batch_genre.trim().to_string();
            let new_yr = self.batch_year.trim().parse::<u32>().ok();
            let cov_path = self.batch_cover_path.clone();
            let mut ok_cnt = 0usize;
            for &idx in &self.batch_indices {
                if let Some(cur) = self.playlist.get(idx).cloned() {
                    let t_title = cur.judul.clone();
                    let t_art = if new_art.is_empty() { cur.artis.clone() } else { new_art.clone() };
                    let t_alb = if new_alb.is_empty() { cur.album.clone() } else { new_alb.clone() };
                    let t_gen = if new_gen.is_empty() { cur.genre.clone() } else { new_gen.clone() };
                    let t_yr = new_yr.or(cur.tahun);
                    if let Ok(updated) = save_track_tags(
                        &cur.path,
                        &t_title,
                        &t_art,
                        &t_alb,
                        &t_gen,
                        t_yr,
                        cur.track_number,
                        cov_path.as_deref(),
                        None,
                    ) {
                        self.thumb_cache.invalidate(&cur.path);
                        if let Some(slot) = self.playlist.get_mut(idx) {
                            *slot = updated;
                        }
                        ok_cnt += 1;
                    }
                }
            }
            if ok_cnt > 0 {
                self.cache_dirty = true;
                self.playlist_cache_dirty = true;
                self.stats_cache_dirty = true;
                save_library_cache_async(
                    library_cache_path(),
                    self.daftar_folder.clone(),
                    self.playlist.clone(),
                );
            }
            self.show_notice(
                format!(
                    "{} {} {}",
                    tr(lang, "Batch tag disimpan untuk", "Batch tags saved for"),
                    ok_cnt,
                    tr(lang, "lagu.", "tracks.")
                ),
                now_time,
            );
            open = false;
        }
        self.batch_editor_open = open;
    }

    fn render_lyrics_picker_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette, now_time: f64) {
        if !self.lyrics_picker_open {
            return;
        }
        let mut open = true;
        let acc_fill = self.accent.fill_accent(pal.mode);
        let acc_txt = self.accent.text_accent(pal.mode);
        let mut chosen_idx: Option<usize> = None;

        let lang = self.language;
        let def_pos = ctx.screen_rect().center() - egui::vec2(260.0, 220.0);
        egui::Window::new(tr(
            lang,
            "Pilih & Tanamkan Lirik (LRCLIB)",
            "Choose & Embed Lyrics (LRCLIB)",
        ))
            .open(&mut open)
            .collapsible(false)
            .movable(true)
            .resizable(true)
            .default_pos(def_pos)
            .default_size(egui::vec2(520.0, 440.0))
            .min_width(360.0)
            .min_height(260.0)
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(pal.glass_modal)
                    .stroke(egui::Stroke::new(1.2_f32, pal.glass_border_strong))
                    .rounding(egui::Rounding::same(16.0))
                    .shadow(egui::epaint::Shadow {
                        offset: egui::vec2(0.0, 10.0),
                        blur: 28.0,
                        spread: 2.0,
                        color: egui::Color32::from_black_alpha(130),
                    })
                    .inner_margin(egui::Margin::same(16.0)),
            )
            .show(ctx, |ui| {
                let q_w = (ui.available_width() - 96.0).max(120.0);
                ui.horizontal(|ui| {
                    let te = ui.add(
                        egui::TextEdit::singleline(&mut self.lyrics_picker_query)
                            .hint_text(tr(
                                lang,
                                "Cari judul & artis di LRCLIB...",
                                "Search title & artist on LRCLIB...",
                            ))
                            .desired_width(q_w),
                    );
                    let enter = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let searching = self.lrc_rx.is_some();
                    if (enter
                        || ui
                            .add_enabled(
                                !searching,
                                egui::Button::new(
                                    egui::RichText::new(if searching {
                                        tr(lang, "Mencari...", "Searching...")
                                    } else {
                                        tr(lang, "Cari Ulang", "Search")
                                    })
                                    .strong()
                                    .size(11.5)
                                    .color(pal.text_on_accent),
                                )
                                .fill(acc_fill)
                                .rounding(egui::Rounding::same(10.0)),
                            )
                            .clicked())
                        && !searching
                    {
                        if let Some(p) = self.lyrics_picker_path.clone() {
                            self.lyrics_candidates.clear();
                            self.lyrics_search_error = None;
                            self.lrc_rx = Some(spawn_lrclib_search(
                                p,
                                self.lyrics_picker_query.clone(),
                                ctx.clone(),
                            ));
                        }
                    }
                });

                ui.add_space(SPACE_SM);

                if self.lrc_rx.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            egui::RichText::new(tr(
                                lang,
                                "Mencari daftar lirik di LRCLIB...",
                                "Searching lyrics on LRCLIB...",
                            ))
                            .size(12.0)
                            .color(pal.text_secondary),
                        );
                    });
                } else if let Some(err) = &self.lyrics_search_error {
                    ui.label(egui::RichText::new(err).size(12.0).color(pal.danger_red));
                } else if self.lyrics_candidates.is_empty() {
                    ui.label(
                        egui::RichText::new(tr(lang, "Belum ada hasil.", "No results yet."))
                            .size(12.0)
                            .color(pal.text_secondary),
                    );
                } else {
                    ui.label(
                        egui::RichText::new(format!(
                            "{} {} {}",
                            tr(lang, "Ditemukan", "Found"),
                            self.lyrics_candidates.len(),
                            tr(
                                lang,
                                "pilihan — pilih yang paling cocok untuk ditanamkan ke file lagu:",
                                "matches — pick the best one to embed into the audio file:",
                            )
                        ))
                        .size(11.0)
                        .color(pal.text_muted),
                    );
                    ui.add_space(6.0);

                    egui::ScrollArea::vertical()
                        .id_salt("ramp_lyrics_picker_scroll")
                        .max_height((ui.available_height() - 6.0).max(120.0))
                        .show(ui, |ui| {
                            for (i, c) in self.lyrics_candidates.iter().enumerate() {
                                let synced = c.is_synced();
                                let dur_s = format_durasi(Duration::from_secs(c.duration.max(0.0) as u64));
                                let preview = c.preview_lines();

                                egui::Frame::none()
                                    .fill(pal.glass_card)
                                    .stroke(egui::Stroke::new(
                                        1.0_f32,
                                        if synced { self.accent.border_tint(pal.mode) } else { pal.glass_border },
                                    ))
                                    .rounding(egui::Rounding::same(10.0))
                                    .inner_margin(egui::Margin::same(10.0))
                                    .show(ui, |ui| {
                                        ui.vertical(|ui| {
                                            ui.horizontal(|ui| {
                                                let badge_w = if synced { 74.0 } else { 42.0 };
                                                let btn_w = 122.0;
                                                let title_w = (ui.available_width() - badge_w - btn_w - 16.0).max(80.0);
                                                egui::Frame::none()
                                                    .fill(if synced { pal.hires_gold_bg } else { pal.glass_pill })
                                                    .rounding(egui::Rounding::same(6.0))
                                                    .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            egui::RichText::new(if synced {
                                                                "SYNCED LRC"
                                                            } else {
                                                                tr(lang, "TEKS", "TEXT")
                                                            })
                                                                .strong()
                                                                .size(9.5)
                                                                .color(if synced { pal.hires_gold } else { pal.text_muted }),
                                                        );
                                                    });
                                                ui.allocate_ui(egui::vec2(title_w, 18.0), |ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            egui::RichText::new(format!("{} — {}", c.track_name, c.artist_name))
                                                                .strong()
                                                                .size(12.5)
                                                                .color(pal.text_primary),
                                                        )
                                                        .truncate(),
                                                    );
                                                });
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                egui::RichText::new(tr(
                                                                    lang,
                                                                    "Pilih & Tanamkan",
                                                                    "Pick & Embed",
                                                                ))
                                                                    .strong()
                                                                    .size(11.0)
                                                                    .color(pal.text_on_accent),
                                                            )
                                                            .fill(acc_fill)
                                                            .rounding(egui::Rounding::same(9.0)),
                                                        )
                                                        .clicked()
                                                    {
                                                        chosen_idx = Some(i);
                                                    }
                                                });
                                            });
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(format!("{} • {}", c.album_name, dur_s))
                                                        .size(10.5)
                                                        .color(acc_txt),
                                                )
                                                .truncate(),
                                            );
                                            if !preview.is_empty() {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(preview)
                                                            .size(10.5)
                                                            .color(pal.text_secondary),
                                                    )
                                                    .truncate(),
                                                );
                                            }
                                        });
                                    });
                                ui.add_space(5.0);
                            }
                        });
                }
            });

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            open = false;
        }

        if let Some(ci) = chosen_idx {
            if let Some(cand) = self.lyrics_candidates.get(ci).cloned() {
                if let Some(raw_text) = cand.raw_best_text() {
                    let parsed = parse_lyrics_text(raw_text, "Tag Embedded (LRCLIB)");
                    if let Some(path) = self.lyrics_picker_path.clone() {
                        let embed_res = embed_lyrics_to_track(&path, raw_text);
                        if self.index_aktif.and_then(|i| self.playlist.get(i)).map(|t| t.path == path).unwrap_or(false) {
                            self.lyrics = if embed_res.is_ok() {
                                load_lyrics_for_track(&path)
                            } else {
                                parsed
                            };
                            self.reset_lyrics_overlays();
                            self.lyrics_scroll_y = 0.0;
                            self.lyrics_target_y = 0.0;
                            self.lyrics_manual_until = 0.0;
                            self.lyric_anim_active = None;
                            self.lyric_anim_prev = None;
                            self.lyric_slide_t = 1.0;
                            self.lyric_focus_smooth = -1.0;
                        }
                        match embed_res {
                            Ok(()) => {
                                self.show_notice(
                                    tr(
                                        lang,
                                        "Lirik dipilih & berhasil ditanamkan ke dalam file lagu!",
                                        "Lyrics selected & embedded into the audio file!",
                                    )
                                    .to_string(),
                                    now_time,
                                );
                            }
                            Err(e) => {
                                self.show_notice(
                                    format!(
                                        "{}: {}",
                                        tr(
                                            lang,
                                            "Lirik diterapkan, namun gagal embed ke file",
                                            "Lyrics applied, but failed to embed",
                                        ),
                                        e
                                    ),
                                    now_time,
                                );
                            }
                        }
                    }
                    open = false;
                }
            }
        }

        self.lyrics_picker_open = open;
    }

    fn rebuild_stats_cache_if_needed(&mut self) {
        if !self.stats_cache_dirty {
            return;
        }
        self.stats_cache_dirty = false;

        let mut total_bytes: u64 = 0;
        let mut tiers = [0usize; 4]; // [HiRes, Lossless, HighQuality, Standard]
        let mut track_plays: Vec<(usize, u32)> = Vec::new();
        let mut artist_plays: HashMap<String, u32> = HashMap::new();

        for (i, t) in self.playlist.iter().enumerate() {
            total_bytes += t.file_size;
            match t.quality {
                QualityTier::HiRes => tiers[0] += 1,
                QualityTier::Lossless => tiers[1] += 1,
                QualityTier::HighQuality => tiers[2] += 1,
                QualityTier::Standard => tiers[3] += 1,
            }
            if let Some(&c) = self.play_counts.get(&t.path) {
                if c > 0 {
                    track_plays.push((i, c));
                    *artist_plays.entry(t.artis.clone()).or_insert(0) += c;
                }
            }
        }

        if track_plays.len() > 15 {
            track_plays.select_nth_unstable_by(14, |a, b| b.1.cmp(&a.1));
            track_plays.truncate(15);
        }
        track_plays.sort_by(|a, b| b.1.cmp(&a.1));

        let mut top_artists: Vec<(String, u32)> = artist_plays.into_iter().collect();
        if top_artists.len() > 15 {
            top_artists.select_nth_unstable_by(14, |a, b| b.1.cmp(&a.1));
            top_artists.truncate(15);
        }
        top_artists.sort_by(|a, b| b.1.cmp(&a.1));

        self.cached_stats_size_gb = total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        self.cached_stats_tiers = tiers;
        self.cached_top_tracks = track_plays;
        self.cached_top_artists = top_artists;
    }

    fn render_statistics_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pal: &ThemePalette) {
        self.rebuild_stats_cache_if_needed();
        let lang = self.language;
        let acc = self.accent.fill_accent(pal.mode);
        let acc_txt = self.accent.text_accent(pal.mode);

        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr(
                    lang,
                    "Statistik & Wawasan Pustaka",
                    "Library Statistics & Insights",
                ))
                .strong()
                .size(20.0)
                .color(pal.text_primary),
            );
        });
        ui.add_space(SPACE_MD);

        let total_tracks = self.playlist.len();
        let total_plays: u32 = self.play_counts.values().sum();
        let hours = self.total_listening_secs / 3600;
        let mins = (self.total_listening_secs % 3600) / 60;
        let total_size_gb = self.cached_stats_size_gb;
        let [hires_cnt, sq_cnt, hq_cnt, std_cnt] = self.cached_stats_tiers;

        // === 1. EMPAT KARTU RINGKASAN BENTO (STRICT TOP-DOWN) ===
        let avail_w = (ui.available_width() - 4.0).max(320.0);
        let card_w = ((avail_w - SPACE_MD * 3.0) / 4.0).floor().max(110.0);
        let card_h = 88.0;
        let cards = [
            (
                tr(lang, "TOTAL LAGU", "TOTAL TRACKS"),
                format!("{}", total_tracks),
                format!("{:.2} GB", total_size_gb),
            ),
            (
                tr(lang, "WAKTU MENDENGAR", "LISTENING TIME"),
                format!("{}{} {}m", hours, tr(lang, "j", "h"), mins),
                format!(
                    "{} {}",
                    self.total_listening_secs,
                    tr(lang, "detik total", "seconds total")
                ),
            ),
            (
                tr(lang, "TOTAL PEMUTARAN", "TOTAL PLAYS"),
                format!("{}", total_plays),
                format!(
                    "{} {}",
                    self.play_counts.len(),
                    tr(lang, "lagu pernah diputar", "tracks played")
                ),
            ),
            (
                tr(lang, "KOLEKSI HI-RES / SQ", "HI-RES / SQ COLLECTION"),
                format!("{}", hires_cnt + sq_cnt),
                format!("{} Hi-Res • {} SQ", hires_cnt, sq_cnt),
            ),
        ];

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = SPACE_MD;
            for (lbl, val, sub) in cards {
                let inner_w = (card_w - 28.0).max(80.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(card_w, card_h),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        egui::Frame::none()
                            .fill(pal.glass_card)
                            .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                            .rounding(egui::Rounding::same(14.0))
                            .inner_margin(egui::Margin::same(14.0))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.set_width(inner_w);
                                    ui.set_min_height(card_h - 28.0);
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(lbl)
                                                .strong()
                                                .size(10.0)
                                                .color(pal.text_muted),
                                        )
                                        .truncate(),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(val)
                                                .strong()
                                                .size(22.0)
                                                .color(acc_txt),
                                        )
                                        .truncate(),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(sub)
                                                .size(11.0)
                                                .color(pal.text_secondary),
                                        )
                                        .truncate(),
                                    );
                                });
                            });
                    },
                );
            }
        });

        ui.add_space(SPACE_MD);

        // === 2. BAR DISTRIBUSI KUALITAS AUDIO ===
        let inner_bar_w = (avail_w - 28.0).max(160.0);
        egui::Frame::none()
            .fill(pal.glass_card)
            .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
            .rounding(egui::Rounding::same(14.0))
            .inner_margin(egui::Margin::same(14.0))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(inner_bar_w);
                    ui.label(
                        egui::RichText::new(tr(
                            lang,
                            "DISTRIBUSI KUALITAS AUDIO",
                            "AUDIO QUALITY DISTRIBUTION",
                        ))
                        .strong()
                        .size(10.5)
                        .color(pal.text_muted),
                    );
                    ui.add_space(8.0);
                    let total_f = total_tracks.max(1) as f32;
                    let (bar_rect, _) = ui.allocate_exact_size(
                        egui::vec2(inner_bar_w, 14.0),
                        egui::Sense::hover(),
                    );
                    ui.painter().rect_filled(bar_rect, egui::Rounding::same(7.0), pal.glass_pill);
                    let segs = [
                        (hires_cnt, pal.hires_gold, "Hi-Res"),
                        (sq_cnt, pal.sq_teal, "SQ Lossless"),
                        (hq_cnt, acc, "HQ"),
                        (std_cnt, pal.text_muted, "Standard"),
                    ];
                    let mut x = bar_rect.min.x;
                    for (cnt, col, _) in segs {
                        if cnt == 0 {
                            continue;
                        }
                        let w = (cnt as f32 / total_f) * bar_rect.width();
                        let r = egui::Rect::from_min_max(
                            egui::pos2(x, bar_rect.min.y),
                            egui::pos2((x + w).min(bar_rect.max.x), bar_rect.max.y),
                        );
                        ui.painter().rect_filled(r, egui::Rounding::same(4.0), col);
                        x += w;
                    }
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;
                        ui.spacing_mut().item_spacing.y = 4.0;
                        for (cnt, col, name) in segs {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                let (dot, _) = ui.allocate_exact_size(
                                    egui::vec2(10.0, 10.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().circle_filled(dot.center(), 4.5, col);
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{}: {} ({:.0}%)",
                                        name,
                                        cnt,
                                        cnt as f32 / total_f * 100.0
                                    ))
                                    .size(11.5)
                                    .color(pal.text_secondary),
                                );
                            });
                        }
                    });
                });
            });

        ui.add_space(SPACE_MD);

        // === 3. TOP LAGU & TOP ARTIS (2 KOLOM PRESISI) ===
        let top_tracks = self.cached_top_tracks.clone();
        let top_artists = self.cached_top_artists.clone();
        let max_track_play = top_tracks.first().map(|x| x.1).unwrap_or(1).max(1) as f32;
        let max_artist_play = top_artists.first().map(|x| x.1).unwrap_or(1).max(1) as f32;

        egui::ScrollArea::vertical()
            .id_salt("ramp_stats_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let inner_scroll_w = (ui.available_width() - 8.0).max(320.0);
                let col_w = ((inner_scroll_w - SPACE_MD) * 0.5).floor().max(180.0);
                let row_w = (col_w - 28.0).max(140.0);

                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = SPACE_MD;

                    // Kolom Kiri: Top Lagu
                    ui.allocate_ui_with_layout(
                        egui::vec2(col_w, 0.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            egui::Frame::none()
                                .fill(pal.glass_card)
                                .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                .rounding(egui::Rounding::same(14.0))
                                .inner_margin(egui::Margin::same(14.0))
                                .show(ui, |ui| {
                                    ui.vertical(|ui| {
                                        ui.set_width(row_w);
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(tr(
                                                    lang,
                                                    "TOP LAGU",
                                                    "TOP TRACKS",
                                                ))
                                                .strong()
                                                .size(11.0)
                                                .color(pal.text_muted),
                                            );
                                            if !top_tracks.is_empty() {
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    egui::RichText::new(tr(
                                                                        lang,
                                                                        "▶ Putar Top Mix",
                                                                        "▶ Play Top Mix",
                                                                    ))
                                                                    .strong()
                                                                    .size(10.5)
                                                                    .color(pal.text_on_accent),
                                                                )
                                                                .fill(acc)
                                                                .rounding(egui::Rounding::same(10.0)),
                                                            )
                                                            .clicked()
                                                        {
                                                            let q: Vec<usize> = top_tracks
                                                                .iter()
                                                                .map(|(i, _)| *i)
                                                                .collect();
                                                            if let Some(&first) = q.first() {
                                                                self.putar_dengan_konteks(ctx, first, q);
                                                            }
                                                        }
                                                    },
                                                );
                                            }
                                        });
                                        ui.add_space(8.0);
                                        if top_tracks.is_empty() {
                                            ui.label(
                                                egui::RichText::new(tr(
                                                    lang,
                                                    "Belum ada data pemutaran. Putar lagu untuk mulai mencatat statistik.",
                                                    "No playback data yet. Play some tracks to start tracking stats.",
                                                ))
                                                .size(12.0)
                                                .color(pal.text_secondary),
                                            );
                                        } else {
                                            let mut play_pick: Option<usize> = None;
                                            for (rank, (ti, cnt)) in top_tracks.iter().enumerate() {
                                                if let Some(t) = self.playlist.get(*ti) {
                                                    let (row_rect, resp) = ui.allocate_exact_size(
                                                        egui::vec2(row_w, 30.0),
                                                        egui::Sense::click(),
                                                    );
                                                    let frac = (*cnt as f32 / max_track_play)
                                                        .clamp(0.06, 1.0);
                                                    let bar_r = egui::Rect::from_min_max(
                                                        row_rect.min,
                                                        egui::pos2(
                                                            row_rect.min.x + row_rect.width() * frac,
                                                            row_rect.max.y,
                                                        ),
                                                    );
                                                    ui.painter().rect_filled(
                                                        bar_r,
                                                        egui::Rounding::same(7.0),
                                                        if resp.hovered() {
                                                            self.accent.border_tint(pal.mode).linear_multiply(0.35)
                                                        } else {
                                                            self.accent.soft_bg(pal.mode)
                                                        },
                                                    );
                                                    if resp.hovered() {
                                                        ui.painter().rect_stroke(
                                                            row_rect,
                                                            egui::Rounding::same(7.0),
                                                            egui::Stroke::new(1.0_f32, self.accent.border_tint(pal.mode)),
                                                        );
                                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                                    }
                                                    let rank_col = if rank < 3 {
                                                        pal.hires_gold
                                                    } else {
                                                        acc_txt
                                                    };
                                                    ui.painter().text(
                                                        egui::pos2(row_rect.left() + 8.0, row_rect.center().y),
                                                        egui::Align2::LEFT_CENTER,
                                                        format!("{:02}", rank + 1),
                                                        egui::FontId::monospace(11.0),
                                                        rank_col,
                                                    );
                                                    let txt_clip = egui::Rect::from_min_max(
                                                        egui::pos2(row_rect.left() + 30.0, row_rect.top()),
                                                        egui::pos2(
                                                            (row_rect.right() - 44.0)
                                                                .max(row_rect.left() + 50.0),
                                                            row_rect.bottom(),
                                                        ),
                                                    );
                                                    ui.painter().with_clip_rect(txt_clip).text(
                                                        egui::pos2(row_rect.left() + 30.0, row_rect.center().y),
                                                        egui::Align2::LEFT_CENTER,
                                                        format!("{} — {}", t.judul, t.artis),
                                                        egui::FontId::proportional(12.0),
                                                        pal.text_primary,
                                                    );
                                                    ui.painter().text(
                                                        egui::pos2(row_rect.right() - 8.0, row_rect.center().y),
                                                        egui::Align2::RIGHT_CENTER,
                                                        format!("{}×", cnt),
                                                        egui::FontId::proportional(11.5),
                                                        pal.text_secondary,
                                                    );
                                                    if resp.clicked() {
                                                        play_pick = Some(*ti);
                                                    }
                                                    ui.add_space(4.0);
                                                }
                                            }
                                            if let Some(ti) = play_pick {
                                                let q: Vec<usize> =
                                                    top_tracks.iter().map(|(i, _)| *i).collect();
                                                self.putar_dengan_konteks(ctx, ti, q);
                                            }
                                        }
                                    });
                                });
                        },
                    );

                    // Kolom Kanan: Top Artis
                    ui.allocate_ui_with_layout(
                        egui::vec2(col_w, 0.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            egui::Frame::none()
                                .fill(pal.glass_card)
                                .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                .rounding(egui::Rounding::same(14.0))
                                .inner_margin(egui::Margin::same(14.0))
                                .show(ui, |ui| {
                                    ui.vertical(|ui| {
                                        ui.set_width(row_w);
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(tr(
                                                    lang,
                                                    "TOP ARTIS",
                                                    "TOP ARTISTS",
                                                ))
                                                .strong()
                                                .size(11.0)
                                                .color(pal.text_muted),
                                            );
                                        });
                                        ui.add_space(8.0);
                                        if top_artists.is_empty() {
                                            ui.label(
                                                egui::RichText::new(tr(
                                                    lang,
                                                    "Belum ada data artis.",
                                                    "No artist data yet.",
                                                ))
                                                .size(12.0)
                                                .color(pal.text_secondary),
                                            );
                                        } else {
                                            let mut open_artist: Option<String> = None;
                                            for (rank, (art, cnt)) in top_artists.iter().enumerate() {
                                                let (row_rect, resp) = ui.allocate_exact_size(
                                                    egui::vec2(row_w, 30.0),
                                                    egui::Sense::click(),
                                                );
                                                let frac = (*cnt as f32 / max_artist_play)
                                                    .clamp(0.06, 1.0);
                                                let bar_r = egui::Rect::from_min_max(
                                                    row_rect.min,
                                                    egui::pos2(
                                                        row_rect.min.x + row_rect.width() * frac,
                                                        row_rect.max.y,
                                                    ),
                                                );
                                                ui.painter().rect_filled(
                                                    bar_r,
                                                    egui::Rounding::same(7.0),
                                                    if resp.hovered() {
                                                        pal.glass_card_hover
                                                    } else {
                                                        pal.glass_pill
                                                    },
                                                );
                                                if resp.hovered() {
                                                    ui.painter().rect_stroke(
                                                        row_rect,
                                                        egui::Rounding::same(7.0),
                                                        egui::Stroke::new(1.0_f32, self.accent.border_tint(pal.mode)),
                                                    );
                                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                                }
                                                let rank_col = if rank < 3 {
                                                    pal.hires_gold
                                                } else {
                                                    acc_txt
                                                };
                                                ui.painter().text(
                                                    egui::pos2(row_rect.left() + 8.0, row_rect.center().y),
                                                    egui::Align2::LEFT_CENTER,
                                                    format!("{:02}", rank + 1),
                                                    egui::FontId::monospace(11.0),
                                                    rank_col,
                                                );
                                                let txt_clip = egui::Rect::from_min_max(
                                                    egui::pos2(row_rect.left() + 30.0, row_rect.top()),
                                                    egui::pos2(
                                                        (row_rect.right() - 44.0)
                                                            .max(row_rect.left() + 50.0),
                                                        row_rect.bottom(),
                                                    ),
                                                );
                                                ui.painter().with_clip_rect(txt_clip).text(
                                                    egui::pos2(row_rect.left() + 30.0, row_rect.center().y),
                                                    egui::Align2::LEFT_CENTER,
                                                    art,
                                                    egui::FontId::proportional(12.0),
                                                    pal.text_primary,
                                                );
                                                ui.painter().text(
                                                    egui::pos2(row_rect.right() - 8.0, row_rect.center().y),
                                                    egui::Align2::RIGHT_CENTER,
                                                    format!("{}×", cnt),
                                                    egui::FontId::proportional(11.5),
                                                    pal.text_secondary,
                                                );
                                                if resp.clicked() {
                                                    open_artist = Some(art.clone());
                                                }
                                                ui.add_space(4.0);
                                            }
                                            if let Some(art) = open_artist {
                                                self.tab_aktif = NavTab::Artis;
                                                self.grup_dipilih = Some(art);
                                                self.cache_dirty = true;
                                            }
                                        }
                                    });
                                });
                        },
                    );
                });
            });
    }

    fn render_settings_tab(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        pal: &ThemePalette,
        now_time: f64,
    ) {
        let acc = self.accent.fill_accent(pal.mode);
        let acc_txt = self.accent.text_accent(pal.mode);

        let lang = self.language;
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr(lang, "Pengaturan RAMP", "RAMP Settings"))
                    .strong()
                    .size(20.0)
                    .color(pal.text_primary),
            );
            ui.label(
                egui::RichText::new(tr(
                    lang,
                    "• Konfigurasi Audio & Tampilan Lengkap",
                    "• Complete Audio & UI Configuration",
                ))
                .size(12.0)
                .color(pal.text_muted),
            );
        });
        ui.add_space(SPACE_MD);

        let avail = ui.available_size();
        let left_w = 196.0_f32;
        let right_w = (avail.x - left_w - SPACE_MD - 4.0).max(260.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = SPACE_MD;

            // Kolom Kiri: Kategori Pengaturan (Strict top-down)
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, avail.y),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    egui::Frame::none()
                        .fill(pal.glass_card)
                        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                        .rounding(egui::Rounding::same(14.0))
                        .inner_margin(egui::Margin::same(10.0))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(left_w - 20.0);
                                ui.set_min_height((avail.y - 24.0).max(200.0));
                                let cats = [
                                    (0u8, tr(lang, "🔊  Audio & Output", "🔊  Audio & Output")),
                                    (1u8, tr(lang, "🎨  Tampilan & Tema", "🎨  Look & Feel")),
                                    (2u8, tr(lang, "📁  Pustaka & Scan", "📁  Library & Scan")),
                                    (3u8, tr(lang, "🎵  Lirik & Metadata", "🎵  Lyrics & Metadata")),
                                    (4u8, tr(lang, "⌨  Pintasan & Info", "⌨  Shortcuts & About")),
                                ];
                                for (id, label) in cats {
                                    let active = self.settings_cat == id;
                                    if ui
                                        .add_sized(
                                            egui::vec2(left_w - 20.0, 36.0),
                                            egui::Button::new(
                                                egui::RichText::new(label)
                                                    .strong()
                                                    .size(12.5)
                                                    .color(if active {
                                                        pal.text_on_accent
                                                    } else {
                                                        pal.text_primary
                                                    }),
                                            )
                                            .fill(if active { acc } else { pal.glass_pill })
                                            .rounding(egui::Rounding::same(10.0)),
                                        )
                                        .clicked()
                                    {
                                        self.settings_cat = id;
                                    }
                                    ui.add_space(4.0);
                                }
                            });
                        });
                },
            );

            // Kolom Kanan: Isi Kategori Pengaturan (Strict top-down)
            ui.allocate_ui_with_layout(
                egui::vec2(right_w, avail.y),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("ramp_settings_detail_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let card_w = (right_w - 16.0).max(220.0);
                            let inner_w = (card_w - 28.0).max(180.0);

                            match self.settings_cat {
                                0 => {
                                    // === 1. AUDIO & OUTPUT ===
                                    egui::Frame::none()
                                        .fill(pal.glass_card)
                                        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                        .rounding(egui::Rounding::same(14.0))
                                        .inner_margin(egui::Margin::same(14.0))
                                        .show(ui, |ui| {
                                            ui.vertical(|ui| {
                                                ui.set_width(inner_w);
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(tr(
                                                            lang,
                                                            "PERANGKAT OUTPUT AUDIO (DAC / SPEAKER / TWS)",
                                                            "AUDIO OUTPUT DEVICE (DAC / SPEAKERS / TWS)",
                                                        ))
                                                        .strong()
                                                        .size(11.0)
                                                        .color(pal.text_muted),
                                                    );
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(egui::Align::Center),
                                                        |ui| {
                                                            if ui
                                                                .add(
                                                                    egui::Button::new(
                                                                        egui::RichText::new("↻ Refresh")
                                                                            .size(11.0)
                                                                            .color(acc_txt),
                                                                    )
                                                                    .fill(pal.glass_pill)
                                                                    .rounding(egui::Rounding::same(8.0)),
                                                                )
                                                                .clicked()
                                                            {
                                                                self.available_output_devices =
                                                                    Self::enumerate_output_devices();
                                                            }
                                                        },
                                                    );
                                                });
                                                ui.add_space(8.0);
                                                let cur_dev = self
                                                    .audio_output_device
                                                    .clone()
                                                    .unwrap_or_else(|| {
                                                        tr(lang, "Default Sistem", "System Default")
                                                            .to_string()
                                                    });
                                                let mut chosen_dev: Option<Option<String>> = None;
                                                egui::ComboBox::from_id_salt("ramp_settings_output_dev")
                                                    .selected_text(&cur_dev)
                                                    .width((inner_w - 8.0).max(160.0))
                                                    .show_ui(ui, |ui| {
                                                        if ui
                                                            .selectable_label(
                                                                self.audio_output_device.is_none(),
                                                                tr(
                                                                    lang,
                                                                    "Default Sistem (Otomatis)",
                                                                    "System Default (Automatic)",
                                                                ),
                                                            )
                                                            .clicked()
                                                        {
                                                            chosen_dev = Some(None);
                                                        }
                                                        for d in &self.available_output_devices {
                                                            let sel = self
                                                                .audio_output_device
                                                                .as_deref()
                                                                == Some(d.as_str());
                                                            if ui.selectable_label(sel, d).clicked() {
                                                                chosen_dev = Some(Some(d.clone()));
                                                            }
                                                        }
                                                    });
                                                if let Some(target_dev) = chosen_dev {
                                                    self.switch_audio_output_device(
                                                        ctx, target_dev, now_time,
                                                    );
                                                }
                                                ui.add_space(4.0);
                                                ui.label(
                                                    egui::RichText::new(tr(
                                                        lang,
                                                        "Mendukung hot-switch perangkat output tanpa menghentikan lagu.",
                                                        "Supports hot-switching output devices without stopping playback.",
                                                    ))
                                                    .size(11.0)
                                                    .color(pal.text_secondary),
                                                );
                                            });
                                        });

                                    ui.add_space(SPACE_MD);

                                    egui::Frame::none()
                                        .fill(pal.glass_card)
                                        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                        .rounding(egui::Rounding::same(14.0))
                                        .inner_margin(egui::Margin::same(14.0))
                                        .show(ui, |ui| {
                                            ui.vertical(|ui| {
                                                ui.set_width(inner_w);
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(
                                                        egui::RichText::new("DSP, EQUALIZER & REPLAYGAIN")
                                                            .strong()
                                                            .size(11.0)
                                                            .color(pal.text_muted),
                                                    );
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(egui::Align::Center),
                                                        |ui| {
                                                            ui.spacing_mut().item_spacing.x = 6.0;
                                                            if ui
                                                                .add(
                                                                    egui::Button::new(
                                                                        egui::RichText::new(tr(
                                                                            lang,
                                                                            "Buka Studio EQ (E)",
                                                                            "Open EQ Studio (E)",
                                                                        ))
                                                                        .strong()
                                                                        .size(11.0)
                                                                        .color(pal.text_on_accent),
                                                                    )
                                                                    .fill(acc)
                                                                    .rounding(egui::Rounding::same(9.0)),
                                                                )
                                                                .clicked()
                                                            {
                                                                self.show_eq_window = true;
                                                            }
                                                            if ui
                                                                .add(
                                                                    egui::Button::new(
                                                                        egui::RichText::new(tr(
                                                                            lang,
                                                                            "Reset DSP ke Flat",
                                                                            "Reset DSP to Flat",
                                                                        ))
                                                                        .size(11.0)
                                                                        .color(pal.text_primary),
                                                                    )
                                                                    .fill(pal.glass_pill)
                                                                    .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                                                    .rounding(egui::Rounding::same(9.0)),
                                                                )
                                                                .clicked()
                                                            {
                                                                self.dsp_config.preset = EqPreset::Flat;
                                                                self.dsp_config.bands_db = [0.0; EQ_BANDS];
                                                                self.dsp_config.preamp_db = 0.0;
                                                                self.dsp_config.balance = 0.0;
                                                                self.dsp_config.active_profile_name = None;
                                                                self.apply_dsp_change(true);
                                                                self.show_notice(
                                                                    tr(
                                                                        lang,
                                                                        "DSP direset ke Flat (0.0 dB).",
                                                                        "DSP reset to Flat (0.0 dB).",
                                                                    )
                                                                    .to_string(),
                                                                    now_time,
                                                                );
                                                            }
                                                        },
                                                    );
                                                });
                                                ui.add_space(8.0);
                                                let mut dsp_save = false;
                                                if ui
                                                    .checkbox(
                                                        &mut self.dsp_config.enabled,
                                                        tr(
                                                            lang,
                                                            "Aktifkan 10-Band RBJ Biquad Equalizer",
                                                            "Enable 10-Band RBJ Biquad Equalizer",
                                                        ),
                                                    )
                                                    .changed()
                                                {
                                                    dsp_save = true;
                                                }
                                                ui.add_space(6.0);
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        egui::RichText::new("Preamp Gain:")
                                                            .size(12.0)
                                                            .color(pal.text_secondary),
                                                    );
                                                    if ui
                                                        .add(
                                                            egui::Slider::new(
                                                                &mut self.dsp_config.preamp_db,
                                                                -12.0..=12.0,
                                                            )
                                                            .suffix(" dB")
                                                            .step_by(0.5),
                                                        )
                                                        .changed()
                                                    {
                                                        dsp_save = true;
                                                    }
                                                });
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        egui::RichText::new("Balance L/R:")
                                                            .size(12.0)
                                                            .color(pal.text_secondary),
                                                    );
                                                    if ui
                                                        .add(
                                                            egui::Slider::new(
                                                                &mut self.dsp_config.balance,
                                                                -1.0..=1.0,
                                                            )
                                                            .step_by(0.05),
                                                        )
                                                        .changed()
                                                    {
                                                        dsp_save = true;
                                                    }
                                                });
                                                ui.add_space(6.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(
                                                        egui::RichText::new("ReplayGain:")
                                                            .size(12.0)
                                                            .color(pal.text_secondary),
                                                    );
                                                    for mode in [
                                                        ReplayGainMode::Off,
                                                        ReplayGainMode::Track,
                                                        ReplayGainMode::Album,
                                                    ] {
                                                        if ui
                                                            .selectable_value(
                                                                &mut self.dsp_config.replay_gain,
                                                                mode,
                                                                mode.label_lang(lang),
                                                            )
                                                            .changed()
                                                        {
                                                            dsp_save = true;
                                                        }
                                                    }
                                                });
                                                if dsp_save {
                                                    self.apply_dsp_change(true);
                                                }
                                            });
                                        });

                                    ui.add_space(SPACE_MD);

                                    egui::Frame::none()
                                        .fill(pal.glass_card)
                                        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                        .rounding(egui::Rounding::same(14.0))
                                        .inner_margin(egui::Margin::same(14.0))
                                        .show(ui, |ui| {
                                            ui.vertical(|ui| {
                                                ui.set_width(inner_w);
                                                ui.label(
                                                    egui::RichText::new(tr(
                                                        lang,
                                                        "PEMUTARAN & TRANSISI",
                                                        "PLAYBACK & TRANSITIONS",
                                                    ))
                                                    .strong()
                                                    .size(11.0)
                                                    .color(pal.text_muted),
                                                );
                                                ui.add_space(8.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(tr(
                                                            lang,
                                                            "Kecepatan Putar:",
                                                            "Playback Speed:",
                                                        ))
                                                        .size(12.0)
                                                        .color(pal.text_secondary),
                                                    );
                                                    for spd in [0.5_f32, 0.75, 1.0, 1.25, 1.5, 2.0] {
                                                        let sel =
                                                            (self.playback_speed - spd).abs() < 0.01;
                                                        if ui
                                                            .selectable_label(sel, format!("{:.2}×", spd))
                                                            .clicked()
                                                        {
                                                            self.playback_speed = spd;
                                                            self.sink.set_speed(spd);
                                                            self.simpan_config();
                                                        }
                                                    }
                                                });
                                                ui.add_space(6.0);
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(tr(
                                                            lang,
                                                            "Crossfade Antar Lagu:",
                                                            "Crossfade Between Tracks:",
                                                        ))
                                                        .size(12.0)
                                                        .color(pal.text_secondary),
                                                    );
                                                    if ui
                                                        .add(
                                                            egui::Slider::new(
                                                                &mut self.dsp_config.crossfade_secs,
                                                                0.0..=12.0,
                                                            )
                                                            .suffix(" s")
                                                            .step_by(0.5),
                                                        )
                                                        .changed()
                                                    {
                                                        self.apply_dsp_change(true);
                                                    }
                                                });
                                                ui.add_space(4.0);
                                                if ui
                                                    .checkbox(
                                                        &mut self.micro_fade_in,
                                                        tr(
                                                            lang,
                                                            "Micro Fade-In Anti-Click (~22 ms) saat mulai & seek",
                                                            "Anti-Click Micro Fade-In (~22 ms) on start & seek",
                                                        ),
                                                    )
                                                    .changed()
                                                {
                                                    self.simpan_config();
                                                }
                                                ui.label(
                                                    egui::RichText::new(tr(
                                                        lang,
                                                        "Perubahan berlaku untuk pemutaran lagu berikutnya / saat ganti output.",
                                                        "Changes apply on the next track or when switching output devices.",
                                                    ))
                                                    .size(10.5)
                                                    .color(pal.text_muted),
                                                );
                                            });
                                        });
                                }
                                1 => {
                                    // === 2. TAMPILAN & TEMA ===
                                    egui::Frame::none()
                                        .fill(pal.glass_card)
                                        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                        .rounding(egui::Rounding::same(14.0))
                                        .inner_margin(egui::Margin::same(14.0))
                                        .show(ui, |ui| {
                                            ui.vertical(|ui| {
                                                ui.set_width(inner_w);
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(tr(
                                                            lang,
                                                            "BAHASA, TEMA & WARNA AKSEN",
                                                            "LANGUAGE, THEME & ACCENT",
                                                        ))
                                                        .strong()
                                                        .size(11.0)
                                                        .color(pal.text_muted),
                                                    );
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(egui::Align::Center),
                                                        |ui| {
                                                            if ui
                                                                .add(
                                                                    egui::Button::new(
                                                                        egui::RichText::new(tr(
                                                                            lang,
                                                                            "Reset Tampilan Default",
                                                                            "Reset Look to Default",
                                                                        ))
                                                                        .size(11.0)
                                                                        .color(pal.text_primary),
                                                                    )
                                                                    .fill(pal.glass_pill)
                                                                    .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                                                    .rounding(egui::Rounding::same(9.0)),
                                                                )
                                                                .clicked()
                                                            {
                                                                self.theme_mode = ThemeMode::Dark;
                                                                self.accent = AccentTheme::Cyan;
                                                                self.enable_bg_blur = true;
                                                                self.enable_seek_wave = true;
                                                                self.mini_always_on_top = true;
                                                                self.now_playing_mode = NowPlayingMode::Cover;
                                                                self.set_list_view_mode(ListViewMode::DetailList, now_time);
                                                                self.simpan_config();
                                                                self.show_notice(
                                                                    tr(
                                                                        self.language,
                                                                        "Tampilan dikembalikan ke default.",
                                                                        "Appearance reset to default.",
                                                                    )
                                                                    .to_string(),
                                                                    now_time,
                                                                );
                                                            }
                                                        },
                                                    );
                                                });
                                                ui.add_space(8.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(tr(lang, "Bahasa:", "Language:"))
                                                            .size(12.0)
                                                            .color(pal.text_secondary),
                                                    );
                                                    for l in AppLanguage::ALL {
                                                        let active = self.language == l;
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    egui::RichText::new(l.native_name())
                                                                        .strong()
                                                                        .size(11.5)
                                                                        .color(if active {
                                                                            pal.text_on_accent
                                                                        } else {
                                                                            pal.text_primary
                                                                        }),
                                                                )
                                                                .fill(if active { acc } else { pal.glass_pill })
                                                                .stroke(egui::Stroke::new(
                                                                    1.0_f32,
                                                                    if active { acc } else { pal.glass_border },
                                                                ))
                                                                .rounding(egui::Rounding::same(10.0)),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.language = l;
                                                            self.cache_dirty = true;
                                                            self.simpan_config();
                                                            self.show_notice(
                                                                tr(
                                                                    l,
                                                                    "Bahasa diubah ke Bahasa Indonesia.",
                                                                    "Language switched to English.",
                                                                )
                                                                .to_string(),
                                                                now_time,
                                                            );
                                                        }
                                                    }
                                                });
                                                ui.add_space(8.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(tr(lang, "Mode Tema:", "Theme Mode:"))
                                                            .size(12.0)
                                                            .color(pal.text_secondary),
                                                    );
                                                    for (tm, lbl) in [
                                                        (ThemeMode::Dark, tr(lang, "🌙 Gelap (Dark)", "🌙 Dark")),
                                                        (ThemeMode::Light, tr(lang, "☀ Terang (Light)", "☀ Light")),
                                                    ] {
                                                        if ui
                                                            .selectable_label(self.theme_mode == tm, lbl)
                                                            .clicked()
                                                        {
                                                            self.theme_mode = tm;
                                                            self.simpan_config();
                                                        }
                                                    }
                                                });
                                                ui.add_space(8.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(tr(
                                                            lang,
                                                            "Warna Aksen:",
                                                            "Accent Color:",
                                                        ))
                                                        .size(12.0)
                                                        .color(pal.text_secondary),
                                                    );
                                                    for ac in [
                                                        AccentTheme::Cyan,
                                                        AccentTheme::Gold,
                                                        AccentTheme::Emerald,
                                                        AccentTheme::Crimson,
                                                    ] {
                                                        let c = ac.fill_accent(pal.mode);
                                                        let active = self.accent == ac;
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    egui::RichText::new(ac.label())
                                                                        .strong()
                                                                        .size(11.5)
                                                                        .color(if active {
                                                                            pal.text_on_accent
                                                                        } else {
                                                                            pal.text_primary
                                                                        }),
                                                                )
                                                                .fill(if active { c } else { pal.glass_pill })
                                                                .stroke(egui::Stroke::new(1.5_f32, c))
                                                                .rounding(egui::Rounding::same(10.0)),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.accent = ac;
                                                            self.simpan_config();
                                                        }
                                                    }
                                                    let mut custom_rgb = match self.accent {
                                                        AccentTheme::Custom(rgb) => rgb,
                                                        other => {
                                                            let p = other.primary();
                                                            [p.r(), p.g(), p.b()]
                                                        }
                                                    };
                                                    ui.label(
                                                        egui::RichText::new(tr(lang, "Kustom:", "Custom:"))
                                                            .size(11.5)
                                                            .color(pal.text_secondary),
                                                    );
                                                    if ui.color_edit_button_srgb(&mut custom_rgb).changed() {
                                                        self.accent = AccentTheme::Custom(custom_rgb);
                                                        self.simpan_config();
                                                    }
                                                });
                                            });
                                        });

                                    ui.add_space(SPACE_MD);

                                    egui::Frame::none()
                                        .fill(pal.glass_card)
                                        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                        .rounding(egui::Rounding::same(14.0))
                                        .inner_margin(egui::Margin::same(14.0))
                                        .show(ui, |ui| {
                                            ui.vertical(|ui| {
                                                ui.set_width(inner_w);
                                                ui.label(
                                                    egui::RichText::new(tr(
                                                        lang,
                                                        "ANIMASI, NOW PLAYING & TATA LETAK",
                                                        "ANIMATIONS, NOW PLAYING & LAYOUT",
                                                    ))
                                                    .strong()
                                                    .size(11.0)
                                                    .color(pal.text_muted),
                                                );
                                                ui.add_space(8.0);
                                                if ui
                                                    .checkbox(
                                                        &mut self.enable_bg_blur,
                                                        tr(
                                                            lang,
                                                            "Backdrop Cover Art Blur (Glassmorphism Ambient)",
                                                            "Blurred Cover Art Backdrop (Ambient Glassmorphism)",
                                                        ),
                                                    )
                                                    .changed()
                                                {
                                                    self.simpan_config();
                                                }
                                                if ui
                                                    .checkbox(
                                                        &mut self.enable_seek_wave,
                                                        tr(
                                                            lang,
                                                            "Animasi Gelombang Seek Bar (One UI Wave)",
                                                            "Wavy Seek Bar Animation (One UI Wave)",
                                                        ),
                                                    )
                                                    .changed()
                                                {
                                                    self.simpan_config();
                                                }
                                                if ui
                                                    .checkbox(
                                                        &mut self.mini_always_on_top,
                                                        tr(
                                                            lang,
                                                            "Mini Player Always-on-Top (PIN)",
                                                            "Mini Player Always-on-Top (PIN)",
                                                        ),
                                                    )
                                                    .changed()
                                                {
                                                    self.simpan_config();
                                                }
                                                let mut fs_checked = self.is_fullscreen;
                                                if ui
                                                    .checkbox(
                                                        &mut fs_checked,
                                                        tr(
                                                            lang,
                                                            "Mode Layar Penuh (F11)",
                                                            "Fullscreen Mode (F11)",
                                                        ),
                                                    )
                                                    .changed()
                                                {
                                                    self.set_fullscreen(ctx, fs_checked, now_time);
                                                }
                                                ui.add_space(8.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(tr(
                                                            lang,
                                                            "Mode Now Playing:",
                                                            "Now Playing Mode:",
                                                        ))
                                                        .size(12.0)
                                                        .color(pal.text_secondary),
                                                    );
                                                    for m in NowPlayingMode::ALL {
                                                        if ui
                                                            .selectable_label(
                                                                self.now_playing_mode == m,
                                                                m.label_lang(lang),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.now_playing_mode = m;
                                                            self.simpan_config();
                                                        }
                                                    }
                                                });
                                                ui.add_space(6.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(tr(
                                                            lang,
                                                            "Kepadatan Pustaka:",
                                                            "Library Density:",
                                                        ))
                                                        .size(12.0)
                                                        .color(pal.text_secondary),
                                                    );
                                                    for m in ListViewMode::ALL {
                                                        if ui
                                                            .selectable_label(
                                                                self.list_view_mode == m,
                                                                m.label_lang(lang),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.set_list_view_mode(m, now_time);
                                                        }
                                                    }
                                                });
                                                ui.add_space(8.0);
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(tr(
                                                            lang,
                                                            "Skala Antarmuka (UI Scale):",
                                                            "Interface Scale:",
                                                        ))
                                                        .size(12.0)
                                                        .color(pal.text_secondary),
                                                    );
                                                    if ui
                                                        .add(
                                                            egui::Slider::new(
                                                                &mut self.ui_scale,
                                                                0.85..=1.25,
                                                            )
                                                            .step_by(0.05),
                                                        )
                                                        .changed()
                                                    {
                                                        self.simpan_config();
                                                    }
                                                });
                                            });
                                        });
                                }
                                2 => {
                                    // === 3. PUSTAKA & PEMINDAIAN ===
                                    egui::Frame::none()
                                        .fill(pal.glass_card)
                                        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                        .rounding(egui::Rounding::same(14.0))
                                        .inner_margin(egui::Margin::same(14.0))
                                        .show(ui, |ui| {
                                            ui.vertical(|ui| {
                                                ui.set_width(inner_w);
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(tr(
                                                            lang,
                                                            "FOLDER MUSIK PUSTAKA",
                                                            "LIBRARY MUSIC FOLDERS",
                                                        ))
                                                        .strong()
                                                        .size(11.0)
                                                        .color(pal.text_muted),
                                                    );
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(egui::Align::Center),
                                                        |ui| {
                                                            ui.spacing_mut().item_spacing.x = 6.0;
                                                            if ui
                                                                .add(
                                                                    egui::Button::new(
                                                                        egui::RichText::new(tr(
                                                                            lang,
                                                                            "↻ Scan Ulang",
                                                                            "↻ Rescan",
                                                                        ))
                                                                        .size(11.0)
                                                                        .color(pal.text_primary),
                                                                    )
                                                                    .fill(pal.glass_pill)
                                                                    .rounding(egui::Rounding::same(9.0)),
                                                                )
                                                                .clicked()
                                                            {
                                                                self.mulai_scan_async(ctx);
                                                            }
                                                            if ui
                                                                .add(
                                                                    egui::Button::new(
                                                                        egui::RichText::new(tr(
                                                                            lang,
                                                                            "+ Tambah Folder",
                                                                            "+ Add Folder",
                                                                        ))
                                                                        .strong()
                                                                        .size(11.0)
                                                                        .color(pal.text_on_accent),
                                                                    )
                                                                    .fill(acc)
                                                                    .rounding(egui::Rounding::same(9.0)),
                                                                )
                                                                .clicked()
                                                            {
                                                                if let Some(folder) =
                                                                    FileDialog::new().pick_folder()
                                                                {
                                                                    self.tambah_folder(ctx, folder);
                                                                }
                                                            }
                                                        },
                                                    );
                                                });
                                                ui.add_space(8.0);
                                                if self.daftar_folder.is_empty() {
                                                    ui.label(
                                                        egui::RichText::new(tr(
                                                            lang,
                                                            "Belum ada folder musik.",
                                                            "No music folders yet.",
                                                        ))
                                                        .size(12.0)
                                                        .color(pal.text_secondary),
                                                    );
                                                } else {
                                                    let mut rm_idx: Option<usize> = None;
                                                    for (fi, f) in self.daftar_folder.iter().enumerate() {
                                                        ui.horizontal(|ui| {
                                                            let lbl_w = (inner_w - 66.0).max(100.0);
                                                            ui.allocate_ui(
                                                                egui::vec2(lbl_w, 20.0),
                                                                |ui| {
                                                                    ui.add(
                                                                        egui::Label::new(
                                                                            egui::RichText::new(format!(
                                                                                "📂 {}",
                                                                                f.display()
                                                                            ))
                                                                            .size(12.0)
                                                                            .color(pal.text_primary),
                                                                        )
                                                                        .truncate(),
                                                                    );
                                                                },
                                                            );
                                                            ui.with_layout(
                                                                egui::Layout::right_to_left(
                                                                    egui::Align::Center,
                                                                ),
                                                                |ui| {
                                                                    if ui
                                                                        .small_button(tr(
                                                                            lang,
                                                                            "Hapus",
                                                                            "Remove",
                                                                        ))
                                                                        .clicked()
                                                                    {
                                                                        rm_idx = Some(fi);
                                                                    }
                                                                },
                                                            );
                                                        });
                                                    }
                                                    if let Some(fi) = rm_idx {
                                                        self.daftar_folder.remove(fi);
                                                        self.simpan_config();
                                                        self.mulai_scan_async(ctx);
                                                    }
                                                }
                                                ui.add_space(10.0);
                                                ui.separator();
                                                ui.add_space(8.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(tr(
                                                            lang,
                                                            "Urutan Default:",
                                                            "Default Sort:",
                                                        ))
                                                        .size(12.0)
                                                        .color(pal.text_secondary),
                                                    );
                                                    let mut sort_changed = false;
                                                    egui::ComboBox::from_id_salt("ramp_settings_sort_by")
                                                        .selected_text(self.sort_by.label_lang(lang))
                                                        .width(156.0)
                                                        .show_ui(ui, |ui| {
                                                            for opsi in SortBy::ALL {
                                                                if ui
                                                                    .selectable_value(
                                                                        &mut self.sort_by,
                                                                        opsi,
                                                                        opsi.label_lang(lang),
                                                                    )
                                                                    .changed()
                                                                {
                                                                    sort_changed = true;
                                                                }
                                                            }
                                                        });
                                                    let dir_lbl = match (self.sort_by, self.sort_asc) {
                                                        (SortBy::BaruDitambahkan, true) => {
                                                            tr(lang, "Terbaru", "Newest")
                                                        }
                                                        (SortBy::BaruDitambahkan, false) => {
                                                            tr(lang, "Terlama", "Oldest")
                                                        }
                                                        (_, true) => "A–Z",
                                                        (_, false) => "Z–A",
                                                    };
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                egui::RichText::new(dir_lbl)
                                                                    .size(11.5)
                                                                    .color(pal.text_primary),
                                                            )
                                                            .fill(pal.glass_pill)
                                                            .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                                            .rounding(egui::Rounding::same(9.0)),
                                                        )
                                                        .clicked()
                                                    {
                                                        self.sort_asc = !self.sort_asc;
                                                        sort_changed = true;
                                                    }
                                                    if sort_changed {
                                                        self.terapkan_sortir();
                                                        self.simpan_config();
                                                    }
                                                });
                                                ui.add_space(10.0);
                                                ui.separator();
                                                ui.add_space(8.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                egui::RichText::new(tr(
                                                                    lang,
                                                                    "Bersihkan Cache Thumbnail",
                                                                    "Clear Thumbnail Cache",
                                                                ))
                                                                .size(11.5)
                                                                .color(pal.text_primary),
                                                            )
                                                            .fill(pal.glass_pill)
                                                            .rounding(egui::Rounding::same(10.0)),
                                                        )
                                                        .clicked()
                                                    {
                                                        self.thumb_cache.clear();
                                                        self.show_notice(
                                                            tr(
                                                                lang,
                                                                "Cache thumbnail dibersihkan.",
                                                                "Thumbnail cache cleared.",
                                                            )
                                                            .to_string(),
                                                            now_time,
                                                        );
                                                    }
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                egui::RichText::new(tr(
                                                                    lang,
                                                                    "Reset Statistik Putar",
                                                                    "Reset Play Stats",
                                                                ))
                                                                .size(11.5)
                                                                .color(pal.danger_red),
                                                            )
                                                            .fill(pal.glass_pill)
                                                            .rounding(egui::Rounding::same(10.0)),
                                                        )
                                                        .on_hover_text(tr(
                                                            lang,
                                                            "Hapus jumlah putar, total waktu dengar, dan riwayat terakhir diputar",
                                                            "Clear play counts, total listening time, and recently played history",
                                                        ))
                                                        .clicked()
                                                    {
                                                        self.play_counts.clear();
                                                        self.total_listening_secs = 0;
                                                        self.listen_acc_sec = 0.0;
                                                        self.recently_played.clear();
                                                        self.stats_cache_dirty = true;
                                                        self.simpan_config();
                                                        self.show_notice(
                                                            tr(
                                                                lang,
                                                                "Statistik pemutaran direset.",
                                                                "Play statistics reset.",
                                                            )
                                                            .to_string(),
                                                            now_time,
                                                        );
                                                    }
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                egui::RichText::new(tr(
                                                                    lang,
                                                                    "📂 Buka Lokasi Config",
                                                                    "📂 Open Config Folder",
                                                                ))
                                                                .size(11.5)
                                                                .color(acc_txt),
                                                            )
                                                            .fill(pal.glass_pill)
                                                            .rounding(egui::Rounding::same(10.0)),
                                                        )
                                                        .clicked()
                                                    {
                                                        self.open_track_in_explorer(
                                                            &config_file_path(),
                                                            now_time,
                                                        );
                                                    }
                                                    ui.label(
                                                        egui::RichText::new(format!(
                                                            "Total: {} {} • {} Hi-Res • {} SQ",
                                                            self.playlist.len(),
                                                            tr(lang, "lagu", "tracks"),
                                                            self.hires_total,
                                                            self.sq_total
                                                        ))
                                                        .size(11.5)
                                                        .color(pal.text_secondary),
                                                    );
                                                });
                                                ui.add_space(8.0);
                                                if ui
                                                    .checkbox(
                                                        &mut self.auto_watch_folders,
                                                        tr(
                                                            lang,
                                                            "Pantau Folder Otomatis (Auto-Scan saat ada lagu baru)",
                                                            "Auto-Watch Folders (Auto-scan on library changes)",
                                                        ),
                                                    )
                                                    .changed()
                                                {
                                                    self.simpan_config();
                                                }
                                                ui.add_space(6.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                egui::RichText::new(tr(
                                                                    lang,
                                                                    "🔍 Cek Duplikat & File Hilang",
                                                                    "🔍 Check Duplicates & Missing Files",
                                                                ))
                                                                .size(11.5)
                                                                .color(pal.text_primary),
                                                            )
                                                            .fill(pal.glass_pill)
                                                            .rounding(egui::Rounding::same(10.0)),
                                                        )
                                                        .clicked()
                                                    {
                                                        let mut seen: HashMap<(String, String), usize> =
                                                            HashMap::new();
                                                        let mut dups = Vec::new();
                                                        let mut missing = Vec::new();
                                                        for (i, t) in self.playlist.iter().enumerate() {
                                                            if !t.path.exists() {
                                                                missing.push(i);
                                                            }
                                                            let key = (t.judul_low.clone(), t.artis_low.clone());
                                                            if seen.contains_key(&key) {
                                                                dups.push(i);
                                                            } else {
                                                                seen.insert(key, i);
                                                            }
                                                        }
                                                        self.library_health_report =
                                                            Some((dups.len(), missing.len(), dups, missing));
                                                    }
                                                    if let Some((dc, mc, _, _)) = &self.library_health_report {
                                                        ui.label(
                                                            egui::RichText::new(format!(
                                                                "{}: {}  •  {}: {}",
                                                                tr(lang, "Duplikat", "Duplicates"),
                                                                dc,
                                                                tr(lang, "Hilang", "Missing"),
                                                                mc
                                                            ))
                                                            .size(11.5)
                                                            .color(if *dc > 0 || *mc > 0 {
                                                                pal.hires_gold
                                                            } else {
                                                                acc_txt
                                                            }),
                                                        );
                                                    }
                                                });
                                            });
                                        });
                                }
                                3 => {
                                    // === 4. LIRIK & METADATA ===
                                    egui::Frame::none()
                                        .fill(pal.glass_card)
                                        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                        .rounding(egui::Rounding::same(14.0))
                                        .inner_margin(egui::Margin::same(14.0))
                                        .show(ui, |ui| {
                                            ui.vertical(|ui| {
                                                ui.set_width(inner_w);
                                                ui.label(
                                                    egui::RichText::new(tr(
                                                        lang,
                                                        "SUMBER LIRIK, COVER & METADATA ONLINE",
                                                        "ONLINE LYRICS, COVER & METADATA SOURCES",
                                                    ))
                                                    .strong()
                                                    .size(11.0)
                                                    .color(pal.text_muted),
                                                );
                                                ui.add_space(8.0);
                                                ui.label(
                                                    egui::RichText::new(tr(
                                                        lang,
                                                        "• Cover Album & Metadata Online: Apple iTunes Search API (hingga 1000×1000 px, pilih manual).",
                                                        "• Album Cover & Online Metadata: Apple iTunes Search API (up to 1000×1000 px, manual picker).",
                                                    ))
                                                    .size(12.0)
                                                    .color(pal.text_primary),
                                                );
                                                ui.label(
                                                    egui::RichText::new(tr(
                                                        lang,
                                                        "• Lirik Tersinkron & Embedded: LRCLIB API (pilih manual, ditanamkan langsung ke tag file lagu).",
                                                        "• Synced & Embedded Lyrics: LRCLIB API (manual picker, embedded directly into audio file tags).",
                                                    ))
                                                    .size(12.0)
                                                    .color(pal.text_primary),
                                                );
                                                ui.add_space(10.0);
                                                if let Some(idx) = self.index_aktif {
                                                    ui.horizontal_wrapped(|ui| {
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    egui::RichText::new(tr(
                                                                        lang,
                                                                        "🏷 Edit Tag & Cover Lagu Aktif",
                                                                        "🏷 Edit Current Track Tags & Cover",
                                                                    ))
                                                                    .strong()
                                                                    .size(11.5)
                                                                    .color(pal.text_on_accent),
                                                                )
                                                                .fill(acc)
                                                                .rounding(egui::Rounding::same(10.0)),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.open_tag_editor(idx);
                                                        }
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    egui::RichText::new(tr(
                                                                        lang,
                                                                        "🔍 Cari & Tanamkan Lirik Lagu Aktif",
                                                                        "🔍 Search & Embed Current Track Lyrics",
                                                                    ))
                                                                    .size(11.5)
                                                                    .color(acc_txt),
                                                                )
                                                                .fill(pal.glass_pill)
                                                                .rounding(egui::Rounding::same(10.0)),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.trigger_lrclib_fetch(ctx, now_time);
                                                        }
                                                    });
                                                } else {
                                                    ui.label(
                                                        egui::RichText::new(tr(
                                                            lang,
                                                            "Putar lagu terlebih dahulu untuk mengedit tag/lirik lagu aktif.",
                                                            "Play a track first to edit its tags or lyrics.",
                                                        ))
                                                        .size(11.5)
                                                        .color(pal.text_muted),
                                                    );
                                                }
                                                ui.add_space(12.0);
                                                ui.separator();
                                                ui.add_space(8.0);
                                                ui.label(
                                                    egui::RichText::new(tr(
                                                        lang,
                                                        "TERJEMAHAN LIRIK & ROMAJI JEPANG",
                                                        "LYRICS TRANSLATION & JAPANESE ROMAJI",
                                                    ))
                                                    .strong()
                                                    .size(11.0)
                                                    .color(pal.text_muted),
                                                );
                                                ui.add_space(6.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.spacing_mut().item_spacing =
                                                        egui::vec2(SPACE_SM, 6.0);
                                                    ui.label(
                                                        egui::RichText::new(tr(
                                                            lang,
                                                            "Tampilan Terjemahan:",
                                                            "Translation Display:",
                                                        ))
                                                        .size(12.0)
                                                        .color(pal.text_secondary),
                                                    );
                                                    for (mode, lbl) in [
                                                        (
                                                            LyricsDisplayMode::DualLine,
                                                            tr(
                                                                lang,
                                                                "2 Baris (Asli + Terjemahan)",
                                                                "Dual-Line (Original + Translation)",
                                                            ),
                                                        ),
                                                        (
                                                            LyricsDisplayMode::Replace,
                                                            tr(
                                                                lang,
                                                                "Ganti Teks (Terjemahan Saja)",
                                                                "Replace Text (Translation Only)",
                                                            ),
                                                        ),
                                                    ] {
                                                        let active = self.lyrics_display_mode == mode;
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    egui::RichText::new(lbl)
                                                                        .size(11.5)
                                                                        .color(if active {
                                                                            pal.text_on_accent
                                                                        } else {
                                                                            pal.text_primary
                                                                        }),
                                                                )
                                                                .fill(if active {
                                                                    acc
                                                                } else {
                                                                    pal.glass_pill
                                                                })
                                                                .rounding(egui::Rounding::same(10.0)),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.lyrics_display_mode = mode;
                                                            self.simpan_config();
                                                        }
                                                    }
                                                });
                                                ui.add_space(6.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.spacing_mut().item_spacing =
                                                        egui::vec2(SPACE_SM, 6.0);
                                                    ui.label(
                                                        egui::RichText::new(tr(
                                                            lang,
                                                            "Bahasa Target Terjemahan:",
                                                            "Target Translation Language:",
                                                        ))
                                                        .size(12.0)
                                                        .color(pal.text_secondary),
                                                    );
                                                    for tl in [
                                                        LyricsTranslateLang::Auto,
                                                        LyricsTranslateLang::Indonesian,
                                                        LyricsTranslateLang::English,
                                                    ] {
                                                        let active = self.lyrics_translate_lang == tl;
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    egui::RichText::new(tl.label(lang))
                                                                        .size(11.5)
                                                                        .color(if active {
                                                                            pal.text_on_accent
                                                                        } else {
                                                                            pal.text_primary
                                                                        }),
                                                                )
                                                                .fill(if active {
                                                                    acc
                                                                } else {
                                                                    pal.glass_pill
                                                                })
                                                                .rounding(egui::Rounding::same(10.0)),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.lyrics_translate_lang = tl;
                                                            self.lyrics_translated_key.clear();
                                                            self.simpan_config();
                                                            if self.lyrics_show_translation {
                                                                self.trigger_lyrics_translation(
                                                                    ctx,
                                                                    now_time,
                                                                );
                                                            }
                                                        }
                                                    }
                                                });
                                                ui.add_space(6.0);
                                                if ui
                                                    .checkbox(
                                                        &mut self.lyrics_romaji_default,
                                                        tr(
                                                            lang,
                                                            "Otomatis aktifkan Romaji untuk lagu Jepang (Offline Kanji → Romaji)",
                                                            "Automatically enable Romaji for Japanese tracks (Offline Kanji → Romaji)",
                                                        ),
                                                    )
                                                    .changed()
                                                {
                                                    if self.lyrics_romaji_default
                                                        && self.lyrics_has_japanese()
                                                    {
                                                        self.ensure_romaji_computed();
                                                        self.lyrics_show_romaji = true;
                                                    }
                                                    self.simpan_config();
                                                }
                                                ui.add_space(12.0);
                                                ui.separator();
                                                ui.add_space(8.0);
                                                ui.label(
                                                    egui::RichText::new("SCROBBLING (LISTENBRAINZ)")
                                                        .strong()
                                                        .size(11.0)
                                                        .color(pal.text_muted),
                                                );
                                                ui.add_space(6.0);
                                                if ui
                                                    .checkbox(
                                                        &mut self.listenbrainz_enabled,
                                                        tr(
                                                            lang,
                                                            "Aktifkan Scrobbling ListenBrainz otomatis (>50% lagu)",
                                                            "Enable automatic ListenBrainz Scrobbling (>50% played)",
                                                        ),
                                                    )
                                                    .changed()
                                                {
                                                    self.simpan_config();
                                                }
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        egui::RichText::new("User Token:")
                                                            .size(11.5)
                                                            .color(pal.text_secondary),
                                                    );
                                                    if ui
                                                        .add(
                                                            egui::TextEdit::singleline(
                                                                &mut self.listenbrainz_token,
                                                            )
                                                            .password(true)
                                                            .hint_text("ListenBrainz token...")
                                                            .desired_width((inner_w - 110.0).max(140.0)),
                                                        )
                                                        .changed()
                                                    {
                                                        self.simpan_config();
                                                    }
                                                });
                                            });
                                        });
                                }
                                _ => {
                                    // === 5. PINTASAN & TENTANG ===
                                    egui::Frame::none()
                                        .fill(pal.glass_card)
                                        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                        .rounding(egui::Rounding::same(14.0))
                                        .inner_margin(egui::Margin::same(14.0))
                                        .show(ui, |ui| {
                                            ui.vertical(|ui| {
                                                ui.set_width(inner_w);
                                                ui.label(
                                                    egui::RichText::new(
                                                        "RAMP — RUST AUDIOPHILE MUSIC PLAYER v0.1.4",
                                                    )
                                                    .strong()
                                                    .size(12.5)
                                                    .color(acc_txt),
                                                );
                                                ui.add_space(4.0);
                                                ui.label(
                                                    egui::RichText::new(
                                                        "Audio Engine: Symphonia + Rodio + 10-Band RBJ Biquad DSP",
                                                    )
                                                    .size(11.5)
                                                    .color(pal.text_primary),
                                                );
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "{}: {}",
                                                        tr(lang, "File Konfigurasi", "Config File"),
                                                        config_file_path().display()
                                                    ))
                                                    .size(11.0)
                                                    .color(pal.text_secondary),
                                                );
                                                ui.add_space(10.0);
                                                ui.label(
                                                    egui::RichText::new(tr(
                                                        lang,
                                                        "PINTASAN KEYBOARD",
                                                        "KEYBOARD SHORTCUTS",
                                                    ))
                                                    .strong()
                                                    .size(11.0)
                                                    .color(pal.text_muted),
                                                );
                                                ui.add_space(6.0);
                                                for (k, d) in [
                                                    ("Space", tr(lang, "Putar / Jeda", "Play / Pause")),
                                                    ("Left / Right", tr(lang, "Mundur / Maju 5 detik", "Seek -5s / +5s")),
                                                    ("Shift + Left / Right", tr(lang, "Lagu Sebelumnya / Berikutnya", "Previous / Next Track")),
                                                    ("Up / Down / M", tr(lang, "Volume ±2 step / Mute", "Volume ±2 steps / Mute")),
                                                    ("F11", tr(lang, "Masuk / Keluar Layar Penuh", "Toggle Fullscreen Mode")),
                                                    ("E / Q / F / T", tr(lang, "Equalizer / Antrean / Favorit / Tema", "Equalizer / Queue / Favorite / Theme")),
                                                    ("Ctrl + F / Ctrl + M", tr(lang, "Cari Pustaka / Mode Mini Player", "Search Library / Mini Player Mode")),
                                                    ("Ctrl + Scroll", tr(lang, "Zoom kepadatan tampilan 6 tingkat", "6-level density zoom")),
                                                    ("1 / 2 / 3 / 4 / 5", tr(lang, "Cover / Vinyl / VU Meter / Spectrum / Lirik & Info", "Cover / Vinyl / VU Meter / Spectrum / Lyrics & Info")),
                                                    ("A-B (Transport)", tr(lang, "Tandai A, B, lalu ulang segmen", "Set A, B, then loop segment")),
                                                    ("Speed (Transport)", tr(lang, "Kecepatan putar 0.5× – 2.0×", "Playback speed 0.5× – 2.0×")),
                                                    ("System Tray", tr(lang, "Buka, Play/Pause, Next/Prev, Mini, Keluar", "Open, Play/Pause, Next/Prev, Mini, Exit")),
                                                ] {
                                                    ui.horizontal(|ui| {
                                                        ui.allocate_ui(
                                                            egui::vec2(170.0, 18.0),
                                                            |ui| {
                                                                ui.label(
                                                                    egui::RichText::new(k)
                                                                        .monospace()
                                                                        .size(11.5)
                                                                        .color(acc_txt),
                                                                );
                                                            },
                                                        );
                                                        ui.label(
                                                            egui::RichText::new(d)
                                                                .size(11.5)
                                                                .color(pal.text_primary),
                                                        );
                                                    });
                                                }
                                            });
                                        });
                                }
                            }
                        });
                },
            );
        });
    }

    fn render_folder_tree_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pal: &ThemePalette) {
        let acc_fill = self.accent.fill_accent(pal.mode);
        let acc_txt = self.accent.text_accent(pal.mode);
        let now_time = ctx.input(|i| i.time);

        if self.folder_tree_dir.is_none() {
            if let Some(first_root) = self.daftar_folder.first() {
                self.folder_tree_dir = Some(first_root.clone());
            } else if let Some(first_dir) = self.playlist.iter().find_map(|t| t.path.parent().map(|p| p.to_path_buf())) {
                self.folder_tree_dir = Some(first_dir);
            }
        }

        let current_dir = self.folder_tree_dir.clone();
        let q_low = self.cari.trim().to_lowercase();

        let lang = self.language;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new(tr(lang, "🏠 Root Pustaka", "🏠 Library Root"))
                            .size(12.0)
                            .color(if current_dir.is_none() { acc_txt } else { pal.text_primary }),
                    )
                    .fill(pal.glass_elevated)
                    .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                    .rounding(egui::Rounding::same(12.0)),
                )
                .clicked()
            {
                self.folder_tree_dir = None;
            }

            if let Some(cur) = &current_dir {
                if let Some(parent) = cur.parent() {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(tr(lang, "⬆ Naik", "⬆ Up"))
                                    .size(11.5)
                                    .color(pal.text_primary),
                            )
                            .fill(pal.glass_pill)
                            .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                            .rounding(egui::Rounding::same(12.0)),
                        )
                        .clicked()
                    {
                        self.folder_tree_dir = Some(parent.to_path_buf());
                    }
                }
                ui.label(
                    egui::RichText::new(format!("📂 {}", cur.display()))
                        .strong()
                        .size(12.5)
                        .color(acc_txt),
                );
            }
        });
        ui.add_space(SPACE_SM);

        let mut subdirs: Vec<(PathBuf, usize)> = Vec::new();
        let mut direct_tracks: Vec<usize> = Vec::new();

        if let Some(cur) = &current_dir {
            let mut sub_counts: HashMap<PathBuf, usize> = HashMap::new();
            for (i, t) in self.playlist.iter().enumerate() {
                if !q_low.is_empty()
                    && !t.judul_low.contains(&q_low)
                    && !t.artis_low.contains(&q_low)
                    && !t.album_low.contains(&q_low)
                {
                    continue;
                }
                if let Some(p) = t.path.parent() {
                    if p == cur {
                        direct_tracks.push(i);
                    } else if let Ok(rel) = p.strip_prefix(cur) {
                        if let Some(first_comp) = rel.components().next() {
                            let child = cur.join(first_comp.as_os_str());
                            *sub_counts.entry(child).or_insert(0) += 1;
                        }
                    }
                }
            }
            subdirs = sub_counts.into_iter().collect();
            subdirs.sort_by(|a, b| a.0.cmp(&b.0));
        } else {
            for root in &self.daftar_folder {
                let cnt = self
                    .playlist
                    .iter()
                    .filter(|t| t.path.starts_with(root))
                    .count();
                subdirs.push((root.clone(), cnt));
            }
        }

        if !direct_tracks.is_empty() {
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(format!(
                            "{} ({} {})",
                            tr(lang, "▶ Putar Folder Ini", "▶ Play This Folder"),
                            direct_tracks.len(),
                            tr(lang, "lagu", "tracks")
                        ))
                                .strong()
                                .size(12.0)
                                .color(pal.text_on_accent),
                        )
                        .fill(acc_fill)
                        .rounding(egui::Rounding::same(14.0)),
                    )
                    .clicked()
                {
                    if let Some(&first) = direct_tracks.first() {
                        self.putar_dengan_konteks(ctx, first, direct_tracks.clone());
                    }
                }
            });
            ui.add_space(SPACE_SM);
        }

        let mut click_play: Option<usize> = None;
        let mut play_next_ti: Option<usize> = None;
        let mut add_queue_ti: Option<usize> = None;
        let mut add_pl_ti: Option<usize> = None;
        let mut toggle_fav_path: Option<PathBuf> = None;
        let mut explorer_path: Option<PathBuf> = None;
        let mut edit_tag_ti: Option<usize> = None;

        egui::ScrollArea::vertical().id_salt("ramp_folder_tree_scroll").show(ui, |ui| {
            for (sub, cnt) in &subdirs {
                let name = sub
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| sub.display().to_string());
                let (rect, resp) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 40.0),
                    egui::Sense::click(),
                );
                ui.painter().rect(
                    rect,
                    egui::Rounding::same(10.0),
                    if resp.hovered() { pal.glass_card_hover } else { pal.glass_card },
                    egui::Stroke::new(1.0_f32, pal.glass_border),
                );
                let folder_clip = egui::Rect::from_min_max(
                    egui::pos2(rect.left() + 10.0, rect.top()),
                    egui::pos2((rect.right() - 88.0).max(rect.left() + 60.0), rect.bottom()),
                );
                ui.painter().with_clip_rect(folder_clip).text(
                    egui::pos2(rect.left() + 12.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    format!("📁  {}", name),
                    egui::FontId::proportional(13.0),
                    pal.text_primary,
                );
                ui.painter().text(
                    egui::pos2(rect.right() - 12.0, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    format!("{} {}", cnt, tr(lang, "lagu", "tracks")),
                    egui::FontId::proportional(11.5),
                    pal.text_secondary,
                );
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    self.folder_tree_dir = Some(sub.clone());
                }
                ui.add_space(4.0);
            }

            if !direct_tracks.is_empty() {
                ui.add_space(6.0);
                for &ti in &direct_tracks {
                    let Some(t) = self.playlist.get(ti) else { continue; };
                    let is_curr = self.index_aktif == Some(ti);
                    let is_fav = self.favorites.contains(&t.path);
                    let (rect, resp) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 40.0),
                        egui::Sense::click(),
                    );
                    ui.painter().rect(
                        rect,
                        egui::Rounding::same(10.0),
                        if is_curr {
                            self.accent.soft_bg(pal.mode)
                        } else if resp.hovered() {
                            pal.glass_card_hover
                        } else {
                            pal.glass_pill
                        },
                        egui::Stroke::new(
                            1.0_f32,
                            if is_curr { self.accent.border_tint(pal.mode) } else { pal.glass_divider },
                        ),
                    );
                    let track_clip = egui::Rect::from_min_max(
                        egui::pos2(rect.left() + 10.0, rect.top()),
                        egui::pos2((rect.right() - 108.0).max(rect.left() + 60.0), rect.bottom()),
                    );
                    ui.painter().with_clip_rect(track_clip).text(
                        egui::pos2(rect.left() + 12.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        if is_curr {
                            format!("▶  {} — {}", t.judul, t.artis)
                        } else {
                            format!("{} — {}", t.judul, t.artis)
                        },
                        egui::FontId::proportional(12.5),
                        if is_curr { acc_txt } else { pal.text_primary },
                    );
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let q_lbl = match t.quality {
                        QualityTier::HiRes => "HI-RES",
                        QualityTier::Lossless => "SQ",
                        QualityTier::HighQuality => "HQ",
                        QualityTier::Standard => "STD",
                    };
                    ui.painter().text(
                        egui::pos2(rect.right() - 12.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        format!("{}  {}", q_lbl, &t.durasi_str),
                        egui::FontId::monospace(11.0),
                        pal.text_secondary,
                    );

                    let mut ctx_act = TrackViewAction {
                        play_track: None,
                        play_next: None,
                        add_to_queue: None,
                        toggle_fav: None,
                        add_to_playlist: None,
                        open_in_explorer: None,
                        edit_tags: None,
                    };
                    attach_track_context_menu(
                        &resp,
                        ti,
                        &t.path,
                        is_fav,
                        self.language,
                        &mut ctx_act,
                    );
                    if let Some(v) = ctx_act.play_track { click_play = Some(v); }
                    if let Some(v) = ctx_act.play_next { play_next_ti = Some(v); }
                    if let Some(v) = ctx_act.add_to_queue { add_queue_ti = Some(v); }
                    if let Some(v) = ctx_act.add_to_playlist { add_pl_ti = Some(v); }
                    if let Some(v) = ctx_act.toggle_fav { toggle_fav_path = Some(v); }
                    if let Some(v) = ctx_act.open_in_explorer { explorer_path = Some(v); }
                    if let Some(v) = ctx_act.edit_tags { edit_tag_ti = Some(v); }

                    if resp.clicked() {
                        click_play = Some(ti);
                    }
                    ui.add_space(3.0);
                }
            }
        });

        if let Some(p) = toggle_fav_path { self.toggle_favorite_path(p); }
        if let Some(ti) = add_pl_ti { self.add_to_playlist_track = Some(ti); }
        if let Some(ti) = play_next_ti { self.queue_play_next(ti, now_time); }
        if let Some(ti) = add_queue_ti { self.queue_append_track(ti, now_time); }
        if let Some(p) = explorer_path { self.open_track_in_explorer(&p, now_time); }
        if let Some(ti) = edit_tag_ti { self.open_tag_editor(ti); }
        if let Some(ti) = click_play {
            self.putar_dengan_konteks(ctx, ti, direct_tracks);
        }
    }

    /// Tampilan Mode Mini Player Kompak (Glassmorphism + Always-on-Top + One UI Wavy Seek)
    fn render_mini_player(
        &mut self,
        ctx: &egui::Context,
        pal: &ThemePalette,
        is_playing: bool,
        now_time: f64,
    ) {
        let acc_fill = self.accent.fill_accent(pal.mode);
        let acc_txt = self.accent.text_accent(pal.mode);
        let acc_soft = self.accent.soft_bg(pal.mode);
        let acc_border = self.accent.border_tint(pal.mode);

        let active_track = self.index_aktif.and_then(|i| self.playlist.get(i)).cloned();

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(egui::Color32::TRANSPARENT)
                    .inner_margin(egui::Margin::same(SPACE_SM)),
            )
            .show(ctx, |ui| {
                let card_resp = glass_panel_frame(pal.glass_panel, egui::Margin::same(12.0), pal)
                    .show(ui, |ui| {
                        let avail_w = ui.available_width();
                        ui.set_min_size(ui.available_size());

                        // === BARIS 1: COVER + INFO LAGU + AKSI MINI ===
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;

                            // Cover Art 62x62 dengan hover play/pause & double-click expand
                            let (art_rect, art_resp) = ui
                                .allocate_exact_size(egui::vec2(62.0, 62.0), egui::Sense::click());
                            if self.album_art.is_some() || self.album_art_prev.is_some() {
                                paint_cover_crossfade(
                                    ui,
                                    art_rect,
                                    self.album_art_prev.as_ref(),
                                    self.album_art.as_ref(),
                                    self.art_fade,
                                    10.0,
                                );
                            } else {
                                ui.painter().rect(
                                    art_rect,
                                    egui::Rounding::same(10.0),
                                    pal.glass_card,
                                    egui::Stroke::new(1.0_f32, pal.glass_border),
                                );
                                ui.painter().text(
                                    art_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "RAMP",
                                    egui::FontId::proportional(12.0),
                                    acc_txt,
                                );
                            }
                            ui.painter().rect_stroke(
                                art_rect,
                                egui::Rounding::same(10.0),
                                egui::Stroke::new(
                                    1.0_f32,
                                    if art_resp.hovered() {
                                        acc_fill
                                    } else {
                                        pal.glass_border_strong
                                    },
                                ),
                            );
                            if art_resp.double_clicked() {
                                self.set_mini_player_mode(ctx, false);
                            } else if art_resp.clicked() {
                                self.toggle_play_pause(ctx);
                            }
                            art_resp.on_hover_text(tr(
                                self.language,
                                "Klik: Putar/Jeda • Klik ganda: Kembali ke Jendela Penuh",
                                "Click: Play/Pause • Double-click: Expand to Full Window",
                            ));

                            // Judul, Artis, & Quality Badge
                            let right_btns_w = 112.0;
                            let info_w = (avail_w - 62.0 - 10.0 - right_btns_w - 8.0).max(90.0);
                            ui.allocate_ui_with_layout(
                                egui::vec2(info_w, 62.0),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    if let Some(ref tr) = active_track {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 5.0;
                                            ramp_quality_badge(ui, tr.quality, pal, true);
                                            if is_playing {
                                                ramp_animated_eq(
                                                    ui,
                                                    true,
                                                    now_time,
                                                    self.accent,
                                                    pal,
                                                );
                                            }
                                        });
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&tr.judul)
                                                    .strong()
                                                    .size(13.5)
                                                    .color(pal.text_primary),
                                            )
                                            .truncate(),
                                        );
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&tr.artis)
                                                    .size(11.5)
                                                    .color(pal.text_secondary),
                                            )
                                            .truncate(),
                                        );
                                    } else {
                                        ui.add_space(10.0);
                                        ui.label(
                                            egui::RichText::new("RAMP Mini Player")
                                                .strong()
                                                .size(13.5)
                                                .color(pal.text_primary),
                                        );
                                        ui.label(
                                            egui::RichText::new(tr(
                                                self.language,
                                                "Belum ada lagu diputar",
                                                "Nothing playing",
                                            ))
                                            .size(11.0)
                                            .color(pal.text_muted),
                                        );
                                    }
                                },
                            );

                            // Tombol Aksi Kanan Atas: PIN, EQ, Favorit, Expand
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;

                                if ramp_mini_player_button(
                                    ui,
                                    true,
                                    self.accent,
                                    pal,
                                    self.language,
                                )
                                .clicked()
                                {
                                    self.set_mini_player_mode(ctx, false);
                                }

                                // Pin Always-on-Top
                                let pinned = self.mini_always_on_top;
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("PIN").strong().size(9.5).color(
                                                if pinned { acc_txt } else { pal.text_muted },
                                            ),
                                        )
                                        .fill(if pinned { acc_soft } else { pal.glass_card })
                                        .stroke(egui::Stroke::new(
                                            1.0_f32,
                                            if pinned { acc_border } else { pal.glass_border },
                                        ))
                                        .rounding(egui::Rounding::same(8.0))
                                        .min_size(egui::vec2(30.0, 28.0)),
                                    )
                                    .on_hover_text(if pinned {
                                        tr(
                                            self.language,
                                            "Always-on-Top AKTIF (klik untuk matikan)",
                                            "Always-on-Top ON (click to disable)",
                                        )
                                    } else {
                                        tr(
                                            self.language,
                                            "Sematkan di atas jendela lain (Always-on-Top)",
                                            "Pin above other windows (Always-on-Top)",
                                        )
                                    })
                                    .clicked()
                                {
                                    self.toggle_mini_always_on_top(ctx);
                                }

                                // Toggle EQ Cepat
                                let eq_on = self.dsp_config.enabled;
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("EQ").strong().size(9.5).color(
                                                if eq_on {
                                                    pal.hires_gold
                                                } else {
                                                    pal.text_muted
                                                },
                                            ),
                                        )
                                        .fill(if eq_on {
                                            pal.hires_gold_bg
                                        } else {
                                            pal.glass_card
                                        })
                                        .stroke(egui::Stroke::new(
                                            1.0_f32,
                                            if eq_on {
                                                pal.hires_gold.linear_multiply(0.6)
                                            } else {
                                                pal.glass_border
                                            },
                                        ))
                                        .rounding(egui::Rounding::same(8.0))
                                        .min_size(egui::vec2(28.0, 28.0)),
                                    )
                                    .on_hover_text(tr(
                                        self.language,
                                        "Klik: ON/OFF Equalizer (E)",
                                        "Click: Toggle Equalizer (E)",
                                    ))
                                    .clicked()
                                {
                                    self.dsp_config.enabled = !self.dsp_config.enabled;
                                    self.apply_dsp_change(true);
                                    self.show_notice(
                                        if self.dsp_config.enabled {
                                            format!(
                                                "{} ({})",
                                                tr(self.language, "EQ Aktif", "EQ Active"),
                                                self.dsp_config.preset.label()
                                            )
                                        } else {
                                            "EQ Bypass (OFF)".to_string()
                                        },
                                        now_time,
                                    );
                                }
                            });
                        });

                        ui.add_space(SPACE_SM);

                        // === BARIS 2: ONE UI WAVY SEEK BAR ===
                        let total = active_track
                            .as_ref()
                            .map(|t| t.durasi)
                            .unwrap_or(Duration::ZERO);
                        let total_detik = total.as_secs_f32().max(1.0);
                        let mut pos_detik = self
                            .sedang_seek
                            .unwrap_or_else(|| self.sink.get_pos().as_secs_f32())
                            .min(total_detik);

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(
                                egui::RichText::new(format_durasi(Duration::from_secs_f32(
                                    pos_detik,
                                )))
                                .monospace()
                                .size(10.0)
                                .color(pal.text_secondary),
                            );
                            let seek_w = (avail_w - 86.0).max(80.0);
                            let slider = ramp_oneui_seek_bar(
                                ui,
                                &mut pos_detik,
                                0.0,
                                total_detik,
                                seek_w,
                                self.index_aktif.is_some(),
                                self.seek_wave_amp,
                                now_time,
                                self.accent,
                                pal,
                            );
                            if slider.dragged() {
                                self.sedang_seek = Some(pos_detik);
                            } else if slider.drag_stopped() || slider.clicked() {
                                let _ = self.sink.try_seek(Duration::from_secs_f32(pos_detik));
                                self.sedang_seek = None;
                            }
                            ui.label(
                                egui::RichText::new(format_durasi(total))
                                    .monospace()
                                    .size(10.0)
                                    .color(pal.text_secondary),
                            );
                        });

                        ui.add_space(6.0);

                        // === BARIS 3: TRANSPORT KOMPAK + FAVORIT + VOLUME ===
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;

                            if let Some(ref tr) = active_track {
                                let is_fav = self.favorites.contains(&tr.path);
                                if ramp_heart_button(ui, is_fav, 26.0, pal, self.language).clicked()
                                {
                                    self.toggle_favorite_path(tr.path.clone());
                                }
                            }

                            if ramp_shuffle_button(ui, self.shuffle, self.accent, pal, self.language)
                                .clicked()
                            {
                                self.shuffle = !self.shuffle;
                                self.simpan_config();
                            }

                            if ramp_skip_button(ui, false, 28.0, pal).clicked() {
                                self.putar_sebelumnya(ctx);
                            }

                            if ramp_play_button(ui, is_playing, 36.0, self.accent, pal).clicked() {
                                self.toggle_play_pause(ctx);
                            }

                            if ramp_skip_button(ui, true, 28.0, pal).clicked() {
                                if let Some(next_idx) = self.hitung_lagu_berikutnya(true) {
                                    self.putar_lagu_internal(ctx, next_idx, true);
                                }
                            }

                            if ramp_repeat_button(ui, self.repeat, self.accent, pal, self.language)
                                .clicked()
                            {
                                self.repeat = match self.repeat {
                                    RepeatMode::Off => RepeatMode::All,
                                    RepeatMode::All => RepeatMode::One,
                                    RepeatMode::One => RepeatMode::Off,
                                };
                                self.simpan_config();
                            }

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let disp_vol = if self.muted { 0.0 } else { self.volume };
                                    let steps = volume_to_steps(disp_vol);
                                    ui.label(
                                        egui::RichText::new(format!("{:03}", steps))
                                            .monospace()
                                            .strong()
                                            .size(10.5)
                                            .color(if self.muted {
                                                pal.danger_red
                                            } else {
                                                acc_txt
                                            }),
                                    );

                                    let mut sv = disp_vol;
                                    let sl = ramp_seek_bar(
                                        ui,
                                        &mut sv,
                                        0.0,
                                        1.5,
                                        68.0,
                                        true,
                                        self.accent,
                                        pal,
                                    );
                                    if sl.changed() {
                                        self.volume = sv;
                                        self.muted = false;
                                        self.apply_effective_volume();
                                    }
                                    if sl.drag_stopped() || sl.clicked() {
                                        self.simpan_config();
                                    }
                                },
                            );
                        });
                    });
                paint_glass_specular_top(ui.painter(), card_resp.response.rect, PANEL_RADIUS, pal);

                // Notice toast di mode Mini Player
                if let Some((msg, until)) = &self.notice_toast {
                    if now_time < *until {
                        let rem = (*until - now_time) as f32;
                        let alpha = (rem / 0.45).clamp(0.0, 1.0);
                        paint_notice_toast(
                            ctx,
                            card_resp.response.rect,
                            msg,
                            alpha,
                            self.accent,
                            pal,
                        );
                        ctx.request_repaint_after(Duration::from_millis(33));
                    } else {
                        self.notice_toast = None;
                    }
                }
            });
    }
}

impl eframe::App for RampApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.set_zoom_factor(self.ui_scale.clamp(0.85, 1.25));
        self.poll_background_tasks(ctx);

        let pal = ThemePalette::for_mode(self.theme_mode);
        let acc_fill = self.accent.fill_accent(pal.mode);
        let acc_txt = self.accent.text_accent(pal.mode);

        // Gambar latar belakang ambient Glassmorphism dengan animasi cross-fade halus
        draw_glass_backdrop(
            ctx,
            if self.enable_bg_blur {
                self.bg_blur_prev.as_ref()
            } else {
                None
            },
            if self.enable_bg_blur {
                self.bg_blur.as_ref()
            } else {
                None
            },
            self.bg_fade,
            &pal,
            self.accent,
        );

        let is_playing = self.index_aktif.is_some() && !self.sink.is_paused();
        let now_loop = ctx.input(|i| i.time);
        self.handle_sleep_timer_and_smtc(ctx, is_playing, now_loop);
        let is_playing = self.index_aktif.is_some() && !self.sink.is_paused();

        let any_animating = self.bg_fade < 1.0
            || self.art_fade < 1.0
            || self.view_transition < 1.0
            || self.lyric_slide_t < 1.0
            || self.pl_drag_src.is_some()
            || (self.view_zoom_visual - self.list_view_mode.index() as f32).abs() > 0.005
            || self.zoom_toast_alpha > 0.01
            || self.vinyl_swap_anim < 0.999
            || self.np_slide_t < 1.0
            || self.np_swipe_dx.abs() > 0.5
            || (!is_playing && (self.seek_wave_amp > 0.01 || self.vinyl_arm_pos > 0.01))
            || (is_playing && self.vinyl_arm_pos < 0.99);

        // Crossfade Dual-Sink Ramp + ListenBrainz Scrobbling + Auto-Next
        let base_vol = if self.muted { 0.0 } else { self.volume };
        if let Some((old_sink, t0, dur)) = self.fade_out_sink.take() {
            let t = ((now_loop - t0) / dur.max(0.2)).clamp(0.0, 1.0) as f32;
            old_sink.set_volume(base_vol * (1.0 - t));
            self.sink.set_volume(base_vol * t);
            if t < 1.0 {
                self.fade_out_sink = Some((old_sink, t0, dur));
            } else {
                old_sink.stop();
                self.apply_effective_volume();
            }
        }

        if is_playing {
            let cur_pos_s = self.sink.get_pos().as_secs_f32();
            if let Some(ai) = self.index_aktif {
                if let Some(tr) = self.playlist.get(ai).cloned() {
                    let dur_s = tr.durasi.as_secs_f32();
                    if self.listenbrainz_enabled
                        && !self.listenbrainz_token.trim().is_empty()
                        && !self.scrobbled_current_track
                        && dur_s > 10.0
                        && cur_pos_s >= (dur_s * 0.5).min(240.0).max(15.0)
                    {
                        self.scrobbled_current_track = true;
                        spawn_listenbrainz_submit(
                            self.listenbrainz_token.clone(),
                            tr.artis,
                            tr.judul,
                            tr.album,
                            tr.durasi.as_millis() as u64,
                        );
                    }

                    let xf = self.dsp_config.crossfade_secs;
                    if xf > 0.25
                        && self.fade_out_sink.is_none()
                        && !self.sleep_end_of_track
                        && self.ab_loop_b.is_none()
                        && self.repeat != RepeatMode::One
                        && dur_s > xf + 2.0
                        && (dur_s - cur_pos_s) <= xf
                        && (dur_s - cur_pos_s) > 0.05
                    {
                        if let Some(next_idx) = self.hitung_lagu_berikutnya(false) {
                            if let Ok(new_sink) = Sink::try_new(&self.stream_handle) {
                                new_sink.set_volume(0.0);
                                let old_sink = std::mem::replace(&mut self.sink, new_sink);
                                self.fade_out_sink = Some((old_sink, now_loop, xf as f64));
                                self.putar_lagu_internal(ctx, next_idx, true);
                                self.sink.set_volume(0.0);
                            }
                        }
                    }
                }
            }

            if self.sink.empty() {
                if self.sleep_end_of_track {
                    self.sleep_end_of_track = false;
                    self.sleep_until = None;
                    self.index_aktif = None;
                    self.meter.reset();
                    self.status = "Sleep Timer: Musik berhenti di akhir lagu.".to_string();
                } else if let Some(next_idx) = self.hitung_lagu_berikutnya(false) {
                    self.putar_lagu_internal(ctx, next_idx, true);
                } else {
                    self.index_aktif = None;
                    self.meter.reset();
                    if self.bg_blur.is_some() {
                        self.bg_blur_prev = self.bg_blur.take();
                        self.art_color_prev = self.art_color_curr.take();
                        self.bg_fade = 0.0;
                    }
                    if self.album_art.is_some() {
                        self.album_art_prev = self.album_art.take();
                        self.art_fade = 0.0;
                    }
                    self.status = "Semua lagu dalam antrean selesai diputar.".to_string();
                }
            } else if any_animating || self.tab_aktif == NavTab::NowPlaying || self.queue_drag_src.is_some() {
                ctx.request_repaint_after(Duration::from_millis(16));
            } else {
                // 30 FPS halus agar gelombang progress bar One UI tetap mengalir mulus di pustaka
                ctx.request_repaint_after(Duration::from_millis(33));
            }
        } else if any_animating {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if self.scan_rx.is_some()
            || self.art_rx.is_some()
            || self.lrc_rx.is_some()
            || self
                .tag_editor
                .as_ref()
                .is_some_and(|e| e.cover_rx.is_some() || e.meta_rx.is_some())
        {
            ctx.request_repaint_after(Duration::from_millis(80));
        }

        self.update_visual_telemetry(ctx, is_playing);

        // Drag & Drop Folder, File Audio, atau File Playlist (.m3u8 / .m3u / .json)
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        let mut need_rescan = false;
        let drop_now = ctx.input(|i| i.time);
        for file in dropped {
            if let Some(path) = file.path {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                if path.is_dir() && !self.daftar_folder.contains(&path) {
                    self.daftar_folder.push(path);
                    need_rescan = true;
                } else if path.is_file() && matches!(ext.as_str(), "m3u8" | "m3u" | "json") {
                    self.import_playlist_from_path(&path, drop_now);
                } else if is_supported_audio_file(&path) && !self.extra_files.contains(&path) {
                    self.extra_files.push(path);
                    need_rescan = true;
                }
            }
        }
        if need_rescan {
            self.simpan_config();
            self.mulai_scan_async(ctx);
        }

        // Shortcut Keyboard & Zoom Pustaka (Ctrl+Scroll / Ctrl+= / Ctrl+-)
        let now_time = ctx.input(|i| i.time);
        if self.tab_aktif != NavTab::NowPlaying {
            let ctrl_held = ctx.input(|i| i.modifiers.ctrl);
            let zoom_delta = ctx.input(|i| i.zoom_delta());
            let scroll_y = ctx.input(|i| i.raw_scroll_delta.y);

            if (now_time - self.last_zoom_step_time) > 0.16 {
                if zoom_delta > 1.03 || (ctrl_held && scroll_y > 1.0) {
                    let next = self.list_view_mode.zoom_in();
                    self.set_list_view_mode(next, now_time);
                } else if zoom_delta < 0.97 || (ctrl_held && scroll_y < -1.0) {
                    let next = self.list_view_mode.zoom_out();
                    self.set_list_view_mode(next, now_time);
                }
            }

            if ctrl_held
                && ctx.input(|i| i.key_pressed(egui::Key::Equals) || i.key_pressed(egui::Key::Plus))
            {
                let next = self.list_view_mode.zoom_in();
                self.set_list_view_mode(next, now_time);
            }
            if ctrl_held && ctx.input(|i| i.key_pressed(egui::Key::Minus)) {
                let next = self.list_view_mode.zoom_out();
                self.set_list_view_mode(next, now_time);
            }
        }

        let ctrl_f = ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::F));
        if ctrl_f {
            if self.mini_player_mode {
                self.set_mini_player_mode(ctx, false);
            }
            if self.tab_aktif == NavTab::NowPlaying {
                self.tab_aktif = NavTab::SemuaLagu;
                self.cache_dirty = true;
            }
            self.focus_search_next = true;
        }

        let ctrl_m = ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::M));
        if ctrl_m {
            let next_mini = !self.mini_player_mode;
            self.set_mini_player_mode(ctx, next_mini);
        }

        if !ctx.wants_keyboard_input() {
            let shift_or_ctrl = ctx.input(|i| i.modifiers.shift || i.modifiers.ctrl);

            if ctx.input(|i| i.key_pressed(egui::Key::Space)) {
                self.toggle_play_pause(ctx);
            }
            if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
                if shift_or_ctrl {
                    self.putar_sebelumnya(ctx);
                } else {
                    self.seek_relative(-5.0);
                }
            }
            if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
                if shift_or_ctrl {
                    if let Some(next_idx) = self.hitung_lagu_berikutnya(true) {
                        self.putar_lagu_internal(ctx, next_idx, true);
                    }
                } else {
                    self.seek_relative(5.0);
                }
            }
            if ctx.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                let steps = (volume_to_steps(self.volume) + 2).min(MAX_VOLUME_STEPS);
                self.volume = steps_to_volume(steps);
                self.muted = false;
                self.apply_effective_volume();
                self.simpan_config();
            }
            if ctx.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                let steps = volume_to_steps(self.volume).saturating_sub(2);
                self.volume = steps_to_volume(steps);
                self.apply_effective_volume();
                self.simpan_config();
            }
            if ctx.input(|i| !i.modifiers.ctrl && i.key_pressed(egui::Key::M)) {
                self.muted = !self.muted;
                self.apply_effective_volume();
            }
            if ctx.input(|i| !i.modifiers.ctrl && i.key_pressed(egui::Key::E)) {
                if self.mini_player_mode {
                    self.dsp_config.enabled = !self.dsp_config.enabled;
                    self.apply_dsp_change(true);
                    self.show_notice(
                        if self.dsp_config.enabled {
                            format!("EQ Aktif ({})", self.dsp_config.preset.label())
                        } else {
                            "EQ Bypass (OFF)".to_string()
                        },
                        now_time,
                    );
                } else {
                    self.show_eq_window = !self.show_eq_window;
                }
            }
            if ctx.input(|i| !i.modifiers.ctrl && i.key_pressed(egui::Key::Q)) {
                if !self.mini_player_mode {
                    self.show_queue_drawer = !self.show_queue_drawer;
                }
            }
            if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
                self.set_fullscreen(ctx, !self.is_fullscreen, now_time);
            }
            if ctx.input(|i| i.key_pressed(egui::Key::T)) {
                let next_mode = match self.theme_mode {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::Dark,
                };
                self.set_theme_mode(ctx, next_mode);
            }
            if ctx.input(|i| i.key_pressed(egui::Key::F)) {
                if let Some(path) = self
                    .index_aktif
                    .and_then(|i| self.playlist.get(i))
                    .map(|t| t.path.clone())
                {
                    self.toggle_favorite_path(path);
                }
            }
            if self.is_fullscreen
            && !self.show_eq_window
            && !self.buka_kelola_folder
            && self.add_to_playlist_track.is_none()
            && self.tag_editor.is_none()
            && !self.lyrics_picker_open
            && !self.batch_editor_open
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.set_fullscreen(ctx, false, now_time);
        } else if self.tab_aktif == NavTab::NowPlaying {
                for (key, mode) in [
                    (egui::Key::Num1, NowPlayingMode::Cover),
                    (egui::Key::Num2, NowPlayingMode::Vinyl),
                    (egui::Key::Num3, NowPlayingMode::VuMeter),
                    (egui::Key::Num4, NowPlayingMode::Spectrum),
                    (egui::Key::Num5, NowPlayingMode::Lyrics),
                ] {
                    if ctx.input(|i| i.key_pressed(key)) {
                        self.now_playing_mode = mode;
                        self.simpan_config();
                    }
                }
                if !self.show_eq_window
                    && !self.buka_kelola_folder
                    && self.add_to_playlist_track.is_none()
                    && ctx.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    self.exit_now_playing_to_previous();
                }
            }
        }

        self.rebuild_view_cache_if_needed();
        self.rebuild_playlist_resolution_if_needed();

        if self.mini_player_mode {
            self.render_mini_player(ctx, &pal, is_playing, now_time);
            return;
        }

        self.render_folder_modal(ctx, &pal);
        self.render_add_to_playlist_modal(ctx, &pal, now_time);
        self.render_tag_editor_modal(ctx, &pal, now_time);
        self.render_batch_tag_editor_modal(ctx, &pal, now_time);
        self.render_lyrics_picker_modal(ctx, &pal, now_time);
        self.render_eq_modal(ctx, &pal);

        // === FLOATING GLASS TRANSPORT DOCK BAWAH ===
        egui::TopBottomPanel::bottom("ramp_transport_bar")
            .exact_height(96.0)
            .frame(
                egui::Frame::none()
                    .fill(egui::Color32::TRANSPARENT)
                    .inner_margin(egui::Margin {
                        left: SPACE_MD,
                        right: SPACE_MD,
                        top: 0.0,
                        bottom: SPACE_MD,
                    }),
            )
            .show(ctx, |ui| {
                let dock_resp =
                    glass_panel_frame(pal.glass_bar, egui::Margin::symmetric(16.0, 10.0), &pal)
                        .show(ui, |ui| {
                            let total_w = ui.available_width();
                            ui.set_min_width(total_w);
                            let left_w = (total_w * 0.25).clamp(188.0, 280.0);
                            let right_w = (total_w * 0.34).clamp(346.0, 380.0);
                            let center_w = (total_w - left_w - right_w - SPACE_MD * 2.0).max(270.0);

                            let (bar_rect, _) = ui.allocate_exact_size(
                                egui::vec2(total_w, 64.0),
                                egui::Sense::hover(),
                            );
                            let left_rect =
                                egui::Rect::from_min_size(bar_rect.min, egui::vec2(left_w, 64.0));
                            let center_rect = egui::Rect::from_min_size(
                                egui::pos2(bar_rect.left() + left_w + SPACE_MD, bar_rect.top()),
                                egui::vec2(center_w, 64.0),
                            );
                            let right_rect = egui::Rect::from_min_size(
                                egui::pos2(bar_rect.right() - right_w, bar_rect.top()),
                                egui::vec2(right_w, 64.0),
                            );

                            // KOLOM KIRI: Cover + Judul + Artis + Quality Badge (Fixed Rect + Clip)
                            let mut left_child = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(left_rect)
                                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                            );
                            left_child.set_clip_rect(left_rect.intersect(ui.clip_rect()));
                            left_child.spacing_mut().item_spacing.x = 0.0;
                            {
                                let ui = &mut left_child;
                                let (art_rect, art_resp) = ui.allocate_exact_size(
                                    egui::vec2(54.0, 54.0),
                                    egui::Sense::click(),
                                );
                                if self.album_art.is_some() || self.album_art_prev.is_some() {
                                    let drew = paint_cover_crossfade(
                                        ui,
                                        art_rect,
                                        self.album_art_prev.as_ref(),
                                        self.album_art.as_ref(),
                                        self.art_fade,
                                        9.0,
                                    );
                                    if !drew {
                                        ui.painter().rect(
                                            art_rect,
                                            egui::Rounding::same(9.0),
                                            pal.glass_card,
                                            egui::Stroke::new(1.0_f32, pal.glass_border),
                                        );
                                    }
                                    ui.painter().rect_stroke(
                                        art_rect,
                                        egui::Rounding::same(9.0),
                                        egui::Stroke::new(
                                            1.0_f32,
                                            if art_resp.hovered() {
                                                acc_fill
                                            } else {
                                                pal.glass_border_strong
                                            },
                                        ),
                                    );
                                } else {
                                    ui.painter().rect(
                                        art_rect,
                                        egui::Rounding::same(9.0),
                                        pal.glass_card,
                                        egui::Stroke::new(1.0_f32, pal.glass_border),
                                    );
                                    ui.painter().text(
                                        art_rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "RAMP",
                                        egui::FontId::proportional(11.0),
                                        acc_txt,
                                    );
                                }

                                let art_tip = if self.tab_aktif == NavTab::NowPlaying {
                                    tr(
                                        self.language,
                                        "Klik untuk kembali ke tampilan sebelumnya (Esc)",
                                        "Click to return to playback origin (Esc)",
                                    )
                                } else {
                                    tr(
                                        self.language,
                                        "Klik untuk membuka tampilan Now Playing",
                                        "Click to open Now Playing",
                                    )
                                };
                                if art_resp.on_hover_text(art_tip).clicked() {
                                    self.toggle_now_playing();
                                }

                                let info_w = (left_w - 64.0).max(80.0);
                                let info_rect = egui::Rect::from_min_size(
                                    egui::pos2(left_rect.left() + 64.0, left_rect.top()),
                                    egui::vec2(info_w, 64.0),
                                );
                                let mut info_child = ui.new_child(
                                    egui::UiBuilder::new()
                                        .max_rect(info_rect)
                                        .layout(egui::Layout::top_down(egui::Align::LEFT)),
                                );
                                info_child.set_clip_rect(
                                    info_rect
                                        .expand2(egui::vec2(2.0, 2.0))
                                        .intersect(ui.clip_rect()),
                                );
                                info_child.set_max_width(info_w);

                                let active_track = self
                                    .index_aktif
                                    .and_then(|i| self.playlist.get(i))
                                    .cloned();
                                {
                                    let ui = &mut info_child;
                                    if let Some(track) = active_track {
                                        let is_fav = self.favorites.contains(&track.path);
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        ui.add_space(3.0);
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            let title_max = (info_w - 50.0).max(40.0);
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(title_max, 18.0),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.set_max_width(title_max);
                                                    ui.add(
                                                        egui::Label::new(
                                                            egui::RichText::new(&track.judul)
                                                                .strong()
                                                                .size(13.0)
                                                                .color(pal.text_primary),
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(&track.judul);
                                                },
                                            );
                                            if ramp_heart_button(
                                                ui,
                                                is_fav,
                                                20.0,
                                                &pal,
                                                self.language,
                                            )
                                            .clicked()
                                            {
                                                self.toggle_favorite_path(track.path.clone());
                                            }
                                            if ramp_add_playlist_button(
                                                ui,
                                                20.0,
                                                self.accent,
                                                &pal,
                                                self.language,
                                            )
                                            .clicked()
                                            {
                                                self.add_to_playlist_track = self.index_aktif;
                                            }
                                        });
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&track.artis)
                                                    .size(11.0)
                                                    .color(pal.text_secondary),
                                            )
                                            .truncate(),
                                        );
                                        let spec_resp = ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            ramp_quality_badge(ui, track.quality, &pal, true);
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(&track.tech_spec_short)
                                                        .monospace()
                                                        .size(10.0)
                                                        .color(pal.text_muted),
                                                )
                                                .truncate(),
                                            );
                                        }).response.interact(egui::Sense::click());
                                        if spec_resp.hovered() {
                                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                        }
                                        let sig_pop_id =
                                            ui.make_persistent_id("ramp_audio_signal_path_popup");
                                        if spec_resp
                                            .clone()
                                            .on_hover_text(tr(
                                                self.language,
                                                "Klik untuk melihat Audio Signal Path",
                                                "Click to view Audio Signal Path",
                                            ))
                                            .clicked()
                                        {
                                            ui.memory_mut(|m| m.toggle_popup(sig_pop_id));
                                        }
                                        egui::popup_above_or_below_widget(
                                            ui,
                                            sig_pop_id,
                                            &spec_resp,
                                            egui::AboveOrBelow::Above,
                                            egui::PopupCloseBehavior::CloseOnClickOutside,
                                            |ui| {
                                                ui.set_min_width(252.0);
                                                let lang = self.language;
                                                ui.label(
                                                    egui::RichText::new(tr(
                                                        lang,
                                                        "AUDIO SIGNAL PATH",
                                                        "AUDIO SIGNAL PATH",
                                                    ))
                                                    .strong()
                                                    .size(11.0)
                                                    .color(acc_txt),
                                                );
                                                ui.separator();
                                                let ch_lbl = if track.channels == Some(1) {
                                                    "Mono"
                                                } else {
                                                    "Stereo"
                                                };
                                                let mb = track.file_size as f64 / (1024.0 * 1024.0);
                                                let eq_state = if self.dsp_config.enabled {
                                                    format!("ON • {}", self.dsp_config.preset.label())
                                                } else {
                                                    "BYPASS".to_string()
                                                };
                                                let out_lbl = self
                                                    .audio_output_device
                                                    .as_deref()
                                                    .unwrap_or(tr(
                                                        lang,
                                                        "Default Sistem",
                                                        "System Default",
                                                    ));
                                                for (k, v) in [
                                                    (
                                                        "SOURCE",
                                                        format!(
                                                            "{} • {} • {} • {:.1} MB",
                                                            track.format_audio,
                                                            track.tech_spec_short,
                                                            ch_lbl,
                                                            mb
                                                        ),
                                                    ),
                                                    (
                                                        "DECODER",
                                                        format!(
                                                            "Symphonia PCM ({:.2}×)",
                                                            self.playback_speed
                                                        ),
                                                    ),
                                                    (
                                                        "DSP EQ",
                                                        format!(
                                                            "{} • Preamp {:+.1} dB • RG: {}",
                                                            eq_state,
                                                            self.dsp_config.preamp_db,
                                                            self.dsp_config.replay_gain.label_lang(lang)
                                                        ),
                                                    ),
                                                    (
                                                        "TRANSITION",
                                                        if self.micro_fade_in {
                                                            "Micro Fade-In ~22 ms (ON)".to_string()
                                                        } else {
                                                            "OFF (Direct)".to_string()
                                                        },
                                                    ),
                                                    ("OUTPUT", out_lbl.to_string()),
                                                ] {
                                                    ui.label(
                                                        egui::RichText::new(k)
                                                            .strong()
                                                            .size(9.5)
                                                            .color(pal.text_muted),
                                                    );
                                                    ui.label(
                                                        egui::RichText::new(v)
                                                            .monospace()
                                                            .size(10.5)
                                                            .color(pal.text_primary),
                                                    );
                                                    ui.add_space(3.0);
                                                }
                                            },
                                        );
                                    } else {
                                        ui.add_space(10.0);
                                        ui.label(
                                            egui::RichText::new("RAMP")
                                                .strong()
                                                .size(13.5)
                                                .color(pal.text_primary),
                                        );
                                        ui.label(
                                            egui::RichText::new(tr(
                                                self.language,
                                                "Belum ada lagu diputar",
                                                "Nothing playing",
                                            ))
                                            .size(11.5)
                                            .color(pal.text_muted),
                                        );
                                    }
                                }
                            }

                            // KOLOM TENGAH: Tombol Transport & Seek Bar Presisi Tengah (Fixed Rect + Clip)
                            let mut center_child = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(center_rect)
                                    .layout(egui::Layout::top_down(egui::Align::LEFT)),
                            );
                            center_child.set_clip_rect(
                                center_rect
                                    .expand2(egui::vec2(4.0, 6.0))
                                    .intersect(ui.clip_rect()),
                            );
                            {
                                let ui = &mut center_child;
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.allocate_ui(egui::vec2(center_w, 40.0), |ui| {
                                    ui.horizontal_centered(|ui| {
                                        ui.spacing_mut().item_spacing.x = 0.0;
                                                    let group_w = 30.0
                                                        + 10.0
                                                        + 30.0
                                                        + 12.0
                                                        + 38.0
                                                        + 12.0
                                                        + 30.0
                                                        + 10.0
                                                        + 30.0
                                                        + 8.0
                                                        + 32.0
                                                        + 6.0
                                                        + 34.0;
                                                    let pad = ((center_w - group_w) * 0.5).max(0.0);
                                                    ui.add_space(pad);

                                                    if ramp_shuffle_button(
                                                        ui,
                                                        self.shuffle,
                                                        self.accent,
                                                        &pal,
                                                        self.language,
                                                    )
                                                    .clicked()
                                                    {
                                                        self.shuffle = !self.shuffle;
                                                        self.simpan_config();
                                                    }
                                                    ui.add_space(10.0);

                                                    if ramp_skip_button(ui, false, 30.0, &pal)
                                                        .on_hover_text(tr(
                                                            self.language,
                                                            "Sebelumnya (Shift+Kiri)",
                                                            "Previous (Shift+Left)",
                                                        ))
                                                        .clicked()
                                                    {
                                                        self.putar_sebelumnya(ctx);
                                                    }
                                                    ui.add_space(12.0);

                                                    let sedang_pause = self.sink.is_paused()
                                                        || self.index_aktif.is_none();
                                                    if ramp_play_button(
                                                        ui,
                                                        sedang_pause,
                                                        38.0,
                                                        self.accent,
                                                        &pal,
                                                    )
                                                    .on_hover_text(tr(
                                                        self.language,
                                                        "Play / Pause (Spasi)",
                                                        "Play / Pause (Space)",
                                                    ))
                                                    .clicked()
                                                    {
                                                        self.toggle_play_pause(ctx);
                                                    }
                                                    ui.add_space(12.0);

                                                    if ramp_skip_button(ui, true, 30.0, &pal)
                                                        .on_hover_text(tr(
                                                            self.language,
                                                            "Berikutnya (Shift+Kanan)",
                                                            "Next (Shift+Right)",
                                                        ))
                                                        .clicked()
                                                    {
                                                        if let Some(next_idx) =
                                                            self.hitung_lagu_berikutnya(true)
                                                        {
                                                            self.putar_lagu_internal(
                                                                ctx, next_idx, true,
                                                            );
                                                        }
                                                    }
                                                    ui.add_space(10.0);

                                                    if ramp_repeat_button(
                                                        ui,
                                                        self.repeat,
                                                        self.accent,
                                                        &pal,
                                                        self.language,
                                                    )
                                                    .clicked()
                                                    {
                                                        self.repeat = match self.repeat {
                                                            RepeatMode::Off => RepeatMode::All,
                                                            RepeatMode::All => RepeatMode::One,
                                                            RepeatMode::One => RepeatMode::Off,
                                                        };
                                                        self.simpan_config();
                                                    }

                                                    ui.add_space(8.0);
                                                    // A-B Loop Repeat
                                                    if ramp_ab_loop_button(
                                                        ui,
                                                        self.ab_loop_a,
                                                        self.ab_loop_b,
                                                        self.accent,
                                                        &pal,
                                                        self.language,
                                                    )
                                                    .clicked()
                                                    {
                                                        let pos_s = self.sink.get_pos().as_secs_f32();
                                                        match (self.ab_loop_a, self.ab_loop_b) {
                                                            (None, _) => {
                                                                self.ab_loop_a = Some(pos_s);
                                                                self.show_notice(
                                                                    format!(
                                                                        "{} ({})",
                                                                        tr(self.language, "A-B Loop: Titik A diset", "A-B Loop: Point A set"),
                                                                        format_durasi(Duration::from_secs_f32(pos_s))
                                                                    ),
                                                                    now_time,
                                                                );
                                                            }
                                                            (Some(a), None) => {
                                                                if pos_s > a + 0.3 {
                                                                    self.ab_loop_b = Some(pos_s);
                                                                    let _ = self.sink.try_seek(Duration::from_secs_f32(a));
                                                                    self.show_notice(
                                                                        format!(
                                                                            "{}: {} - {}",
                                                                            tr(self.language, "A-B Loop aktif", "A-B Loop active"),
                                                                            format_durasi(Duration::from_secs_f32(a)),
                                                                            format_durasi(Duration::from_secs_f32(pos_s))
                                                                        ),
                                                                        now_time,
                                                                    );
                                                                } else {
                                                                    self.ab_loop_a = None;
                                                                    self.ab_loop_b = None;
                                                                }
                                                            }
                                                            (Some(_), Some(_)) => {
                                                                self.ab_loop_a = None;
                                                                self.ab_loop_b = None;
                                                                self.show_notice(
                                                                    tr(self.language, "A-B Loop dimatikan.", "A-B Loop turned off.").to_string(),
                                                                    now_time,
                                                                );
                                                            }
                                                        }
                                                    }

                                                    ui.add_space(6.0);
                                                    // Kecepatan Pemutaran (0.5x - 2.0x)
                                                    let spd_lbl = if (self.playback_speed - 1.0).abs() < 0.01 {
                                                        "1×".to_string()
                                                    } else {
                                                        format!("{:.2}×", self.playback_speed)
                                                            .trim_end_matches('0')
                                                            .trim_end_matches('.')
                                                            .to_string()
                                                    };
                                                    let spd_active = (self.playback_speed - 1.0).abs() >= 0.01;
                                                    let spd_btn = ui.add(
                                                        egui::Button::new(
                                                            egui::RichText::new(spd_lbl)
                                                                .strong()
                                                                .size(10.5)
                                                                .color(if spd_active { acc_txt } else { pal.text_secondary }),
                                                        )
                                                        .fill(if spd_active { self.accent.soft_bg(pal.mode) } else { pal.glass_card })
                                                        .stroke(egui::Stroke::new(1.0_f32, if spd_active { self.accent.border_tint(pal.mode) } else { pal.glass_border }))
                                                        .rounding(egui::Rounding::same(8.0))
                                                        .min_size(egui::vec2(34.0, 26.0)),
                                                    ).on_hover_text(tr(self.language, "Kecepatan Pemutaran (0.5× – 2.0×)", "Playback Speed (0.5× – 2.0×)"));
                                                    let spd_pop_id = ui.make_persistent_id("ramp_speed_popup");
                                                    if spd_btn.clicked() {
                                                        ui.memory_mut(|m| m.toggle_popup(spd_pop_id));
                                                    }
                                                    egui::popup_above_or_below_widget(
                                                        ui,
                                                        spd_pop_id,
                                                        &spd_btn,
                                                        egui::AboveOrBelow::Above,
                                                        egui::PopupCloseBehavior::CloseOnClick,
                                                        |ui| {
                                                            ui.set_min_width(110.0);
                                                            ui.label(egui::RichText::new(tr(self.language, "Kecepatan", "Speed")).strong().size(11.0).color(pal.text_muted));
                                                            for spd in [0.5_f32, 0.75, 1.0, 1.25, 1.5, 2.0] {
                                                                let sel = (self.playback_speed - spd).abs() < 0.01;
                                                                if ui.selectable_label(sel, format!("{:.2}×", spd)).clicked() {
                                                                    self.playback_speed = spd;
                                                                    self.sink.set_speed(spd);
                                                                    self.simpan_config();
                                                                }
                                                            }
                                                        },
                                                    );
                                                });
                                            });

                                            let total = self
                                                .index_aktif
                                                .and_then(|i| self.playlist.get(i))
                                                .map(|t| t.durasi)
                                                .unwrap_or(Duration::ZERO);
                                            let total_detik = total.as_secs_f32().max(0.1);
                                            let mut posisi_detik = self
                                                .sedang_seek
                                                .unwrap_or_else(|| {
                                                    self.sink.get_pos().as_secs_f32()
                                                })
                                                .clamp(0.0, total_detik);

                                            ui.allocate_ui(egui::vec2(center_w, 22.0), |ui| {
                                                ui.horizontal_centered(|ui| {
                                                    ui.spacing_mut().item_spacing.x = SPACE_SM;
                                                    ui.allocate_ui(egui::vec2(40.0, 20.0), |ui| {
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                ui.label(
                                                                    egui::RichText::new(
                                                                        format_durasi(
                                                                            Duration::from_secs_f32(
                                                                                posisi_detik,
                                                                            ),
                                                                        ),
                                                                    )
                                                                    .monospace()
                                                                    .size(10.5)
                                                                    .color(pal.text_secondary),
                                                                );
                                                            },
                                                        );
                                                    });

                                                    let seek_w =
                                                        (center_w - 40.0 - 40.0 - 16.0).max(80.0);
                                                    let wave_time = ctx.input(|i| i.time);
                                                    let slider = ramp_oneui_seek_bar(
                                                        ui,
                                                        &mut posisi_detik,
                                                        0.0,
                                                        total_detik,
                                                        seek_w,
                                                        self.index_aktif.is_some(),
                                                        self.seek_wave_amp,
                                                        wave_time,
                                                        self.accent,
                                                        &pal,
                                                    );
                                                    if slider.dragged() {
                                                        self.sedang_seek = Some(posisi_detik);
                                                    } else if slider.drag_stopped()
                                                        || slider.clicked()
                                                    {
                                                        let _ = self.sink.try_seek(
                                                            Duration::from_secs_f32(posisi_detik),
                                                        );
                                                        self.sedang_seek = None;
                                                    }

                                                    ui.allocate_ui(egui::vec2(40.0, 20.0), |ui| {
                                                        ui.label(
                                                            egui::RichText::new(format_durasi(
                                                                total,
                                                            ))
                                                            .monospace()
                                                            .size(10.5)
                                                            .color(pal.text_secondary),
                                                        );
                                                    });
                                                });
                                            });
                            }

                            // KOLOM KANAN: Sleep Timer + EQ + Mini Player + Queue Toggle + Kontrol Volume 120-Step (Fixed Rect + Clip)
                            let mut right_child = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(right_rect)
                                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                            );
                            right_child.set_clip_rect(right_rect.intersect(ui.clip_rect()));
                            {
                                let ui = &mut right_child;
                                ui.spacing_mut().item_spacing.x = 0.0;
                                            let controls_w = 30.0
                                                + 6.0
                                                + 30.0
                                                + 6.0
                                                + 30.0
                                                + 6.0
                                                + 30.0
                                                + 6.0
                                                + 30.0
                                                + 8.0
                                                + 162.0;
                                            let pad = (right_w - controls_w).max(0.0);
                                            if pad > 0.0 {
                                                ui.add_space(pad);
                                            }

                                            let sleep_active =
                                                self.sleep_until.is_some() || self.sleep_end_of_track;
                                            let rem_lbl = if self.sleep_end_of_track {
                                                Some(
                                                    tr(self.language, "Akhir Lagu", "End of Track")
                                                        .to_string(),
                                                )
                                            } else {
                                                self.sleep_until.map(|u| {
                                                    let secs = (u - now_time).max(0.0).ceil() as u64;
                                                    format!("{}:{:02}", secs / 60, secs % 60)
                                                })
                                            };
                                            let sleep_btn = ramp_sleep_timer_button(
                                                ui,
                                                sleep_active,
                                                rem_lbl.as_deref(),
                                                self.accent,
                                                &pal,
                                                self.language,
                                            );
                                            let sleep_pop_id =
                                                ui.make_persistent_id("ramp_sleep_timer_popup");
                                            if sleep_btn.clicked() {
                                                ui.memory_mut(|m| m.toggle_popup(sleep_pop_id));
                                            }
                                            egui::popup_above_or_below_widget(
                                                ui,
                                                sleep_pop_id,
                                                &sleep_btn,
                                                egui::AboveOrBelow::Above,
                                                egui::PopupCloseBehavior::CloseOnClick,
                                                |ui| {
                                                    ui.set_min_width(172.0);
                                                    ui.label(
                                                        egui::RichText::new("Sleep Timer")
                                                            .strong()
                                                            .size(12.0)
                                                            .color(pal.text_primary),
                                                    );
                                                    if let Some(ref lbl) = rem_lbl {
                                                        ui.label(
                                                            egui::RichText::new(format!(
                                                                "{}: {}",
                                                                tr(self.language, "Sisa", "Remaining"),
                                                                lbl
                                                            ))
                                                            .size(11.0)
                                                            .color(pal.hires_gold),
                                                        );
                                                    }
                                                    ui.separator();
                                                    for mins in [15_u64, 30, 45, 60] {
                                                        if ui
                                                            .button(format!(
                                                                "⏱  {} {}",
                                                                mins,
                                                                tr(self.language, "Menit", "Minutes")
                                                            ))
                                                            .clicked()
                                                        {
                                                            self.sleep_until = Some(
                                                                now_time + (mins * 60) as f64,
                                                            );
                                                            self.sleep_end_of_track = false;
                                                            self.apply_effective_volume();
                                                            self.show_notice(
                                                                format!(
                                                                    "Sleep Timer: {} {}",
                                                                    mins,
                                                                    tr(self.language, "menit", "min")
                                                                ),
                                                                now_time,
                                                            );
                                                        }
                                                    }
                                                    if ui
                                                        .button(tr(
                                                            self.language,
                                                            "🎵  Akhir Lagu Ini",
                                                            "🎵  End of This Track",
                                                        ))
                                                        .clicked()
                                                    {
                                                        self.sleep_until = None;
                                                        self.sleep_end_of_track = true;
                                                        self.apply_effective_volume();
                                                        self.show_notice(
                                                            tr(
                                                                self.language,
                                                                "Sleep Timer: Berhenti di akhir lagu",
                                                                "Sleep Timer: Stop at end of track",
                                                            )
                                                            .to_string(),
                                                            now_time,
                                                        );
                                                    }
                                                    if sleep_active {
                                                        ui.separator();
                                                        if ui
                                                            .button(
                                                                egui::RichText::new(tr(
                                                                    self.language,
                                                                    "✕  Matikan Timer",
                                                                    "✕  Turn Off Timer",
                                                                ))
                                                                .color(pal.danger_red),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.sleep_until = None;
                                                            self.sleep_end_of_track = false;
                                                            self.apply_effective_volume();
                                                            self.show_notice(
                                                                tr(
                                                                    self.language,
                                                                    "Sleep Timer dimatikan",
                                                                    "Sleep Timer turned off",
                                                                )
                                                                .to_string(),
                                                                now_time,
                                                            );
                                                        }
                                                    }
                                                },
                                            );
                                            ui.add_space(6.0);

                                            if ramp_eq_button(
                                                ui,
                                                self.show_eq_window,
                                                self.dsp_config.enabled,
                                                self.accent,
                                                &pal,
                                                self.language,
                                            )
                                            .clicked()
                                            {
                                                self.show_eq_window = !self.show_eq_window;
                                            }
                                            ui.add_space(6.0);

                                            if ramp_mini_player_button(
                                                ui,
                                                self.mini_player_mode,
                                                self.accent,
                                                &pal,
                                                self.language,
                                            )
                                            .clicked()
                                            {
                                                self.set_mini_player_mode(ctx, true);
                                            }
                                            ui.add_space(6.0);

                                            if ramp_fullscreen_button(
                                                ui,
                                                self.is_fullscreen,
                                                self.accent,
                                                &pal,
                                                self.language,
                                            )
                                            .clicked()
                                            {
                                                self.set_fullscreen(
                                                    ctx,
                                                    !self.is_fullscreen,
                                                    now_time,
                                                );
                                            }
                                            ui.add_space(6.0);

                                            if ramp_queue_button(
                                                ui,
                                                self.show_queue_drawer,
                                                self.accent,
                                                &pal,
                                                self.language,
                                            )
                                            .clicked()
                                            {
                                                self.show_queue_drawer = !self.show_queue_drawer;
                                            }
                                            ui.add_space(8.0);

                                            let vol_ev = ramp_volume_control(
                                                ui,
                                                &mut self.volume,
                                                self.muted,
                                                self.accent,
                                                &pal,
                                                self.language,
                                            );
                                            if vol_ev.toggled_mute {
                                                self.muted = !self.muted;
                                                self.apply_effective_volume();
                                            }
                                            if vol_ev.changed {
                                                self.muted = false;
                                                self.apply_effective_volume();
                                            }
                                            if vol_ev.finished {
                                                self.simpan_config();
                                            }
                            }
                        });
                paint_glass_specular_top(ui.painter(), dock_resp.response.rect, PANEL_RADIUS, &pal);
            });

        self.render_queue_drawer(ctx, &pal);

        let spotify_fs = self.is_fullscreen && self.index_aktif.is_some();

        // === FLOATING GLASS SIDEBAR KIRI (ANTI-OVERLAP 3 ZONA PRESISI) ===
        if !spotify_fs {
            egui::SidePanel::left("ramp_sidebar")
            .resizable(false)
            .exact_width(248.0)
            .frame(
                egui::Frame::none()
                    .fill(egui::Color32::TRANSPARENT)
                    .inner_margin(egui::Margin {
                        left: SPACE_MD,
                        right: 0.0,
                        top: SPACE_MD,
                        bottom: SPACE_MD,
                    }),
            )
            .show(ctx, |ui| {
                let side_resp =
                    glass_panel_frame(pal.glass_panel, egui::Margin::same(14.0), &pal).show(
                        ui,
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let inner_w = ui.available_width();
                            let total_h = ui.available_height();
                            let header_h = 46.0;
                            let footer_h = 98.0;
                            let middle_h = (total_h - header_h - footer_h - 16.0).max(80.0);

                            // ZONA 1: Brand Header RAMP
                            ui.allocate_ui(egui::vec2(inner_w, header_h), |ui| {
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        let (badge, _) = ui.allocate_exact_size(
                                            egui::vec2(32.0, 32.0),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().rect(
                                            badge,
                                            egui::Rounding::same(9.0),
                                            self.accent.soft_bg(pal.mode),
                                            egui::Stroke::new(1.2_f32, acc_fill),
                                        );
                                        paint_glass_specular_top(ui.painter(), badge, 9.0, &pal);
                                        ui.painter().text(
                                            badge.center(),
                                            egui::Align2::CENTER_CENTER,
                                            "R",
                                            egui::FontId::proportional(17.0),
                                            acc_txt,
                                        );
                                        ui.add_space(SPACE_SM);
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 1.0;
                                            ui.label(
                                                egui::RichText::new("RAMP")
                                                    .strong()
                                                    .size(15.5)
                                                    .color(pal.text_primary),
                                            );
                                            ui.label(
                                                egui::RichText::new("HI-RES AUDIO PLAYER")
                                                    .strong()
                                                    .size(8.5)
                                                    .color(pal.hires_gold),
                                            );
                                        });
                                    });
                                    ui.add_space(SPACE_SM);
                                    ui.separator();
                                });
                            });

                            ui.add_space(SPACE_SM);

                            // ZONA 2: Navigasi + Pustaka
                            ui.allocate_ui(egui::vec2(inner_w, middle_h), |ui| {
                                egui::ScrollArea::vertical()
                                    .id_salt("ramp_sidebar_nav_scroll")
                                    .max_height(middle_h)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;

                                        let lang = self.language;
                                        let nav_items: [(NavTab, SidebarIcon, &str, Option<usize>);
                                            11] = [
                                            (
                                                NavTab::NowPlaying,
                                                SidebarIcon::NowPlaying,
                                                "Now Playing",
                                                None,
                                            ),
                                            (
                                                NavTab::SemuaLagu,
                                                SidebarIcon::AllSongs,
                                                tr(lang, "Semua Lagu", "All Songs"),
                                                Some(self.playlist.len()),
                                            ),
                                            (
                                                NavTab::Playlist,
                                                SidebarIcon::Playlist,
                                                tr(lang, "Playlist", "Playlists"),
                                                Some(self.user_playlists.len()),
                                            ),
                                            (
                                                NavTab::Favorit,
                                                SidebarIcon::Favorite,
                                                tr(lang, "Favorit", "Favorites"),
                                                Some(self.favorites.len()),
                                            ),
                                            (
                                                NavTab::Riwayat,
                                                SidebarIcon::Recent,
                                                tr(lang, "Terakhir Diputar", "Recently Played"),
                                                Some(self.recently_played.len()),
                                            ),
                                            (
                                                NavTab::Folder,
                                                SidebarIcon::Folder,
                                                tr(lang, "Folder", "Folders"),
                                                None,
                                            ),
                                            (
                                                NavTab::Artis,
                                                SidebarIcon::Artist,
                                                tr(lang, "Artis", "Artists"),
                                                None,
                                            ),
                                            (
                                                NavTab::Album,
                                                SidebarIcon::Album,
                                                tr(lang, "Album", "Albums"),
                                                None,
                                            ),
                                            (
                                                NavTab::Genre,
                                                SidebarIcon::Genre,
                                                tr(lang, "Genre", "Genres"),
                                                None,
                                            ),
                                            (
                                                NavTab::Statistik,
                                                SidebarIcon::Stats,
                                                tr(lang, "Statistik", "Statistics"),
                                                None,
                                            ),
                                            (
                                                NavTab::Pengaturan,
                                                SidebarIcon::Settings,
                                                tr(lang, "Pengaturan", "Settings"),
                                                None,
                                            ),
                                        ];

                                        for (tab, icon, label, count) in nav_items {
                                            if ramp_sidebar_item(
                                                ui,
                                                icon,
                                                label,
                                                count,
                                                self.tab_aktif == tab,
                                                self.accent,
                                                &pal,
                                            )
                                            .clicked()
                                            {
                                                if tab == NavTab::NowPlaying {
                                                    self.enter_now_playing();
                                                } else if self.tab_aktif != tab
                                                    || self.grup_dipilih.is_some()
                                                    || self.selected_playlist.is_some()
                                                {
                                                    self.tab_aktif = tab;
                                                    self.grup_dipilih = None;
                                                    self.selected_playlist = None;
                                                    self.pl_drag_src = None;
                                                    self.renaming_playlist = false;
                                                    self.view_transition = 0.0;
                                                    self.cache_dirty = true;
                                                }
                                            }
                                        }

                                        if self.scan_rx.is_some() {
                                            ui.add_space(SPACE_SM);
                                            egui::Frame::none()
                                                .fill(self.accent.soft_bg(pal.mode))
                                                .stroke(egui::Stroke::new(
                                                    1.0_f32,
                                                    self.accent.border_tint(pal.mode),
                                                ))
                                                .rounding(egui::Rounding::same(8.0))
                                                .inner_margin(egui::Margin::same(SPACE_SM))
                                                .show(ui, |ui| {
                                                    ui.horizontal(|ui| {
                                                        ui.spinner();
                                                        ui.label(
                                                            egui::RichText::new(format!(
                                                                "{} ({})",
                                                                tr(
                                                                    self.language,
                                                                    "Memindai...",
                                                                    "Scanning...",
                                                                ),
                                                                self.scan_progress
                                                            ))
                                                            .size(11.0)
                                                            .color(pal.text_primary),
                                                        );
                                                    });
                                                });
                                        }
                                    });
                            });

                            ui.add_space(SPACE_SM);

                            // ZONA 3: Footer Tetap (Aksen + Toggle Mode Gelap/Terang + Kartu Statistik)
                            ui.allocate_ui(egui::vec2(inner_w, footer_h), |ui| {
                                ui.vertical(|ui| {
                                    ui.separator();
                                    ui.add_space(SPACE_SM);

                                    // Baris Tema Aksen (kiri) + Toggle Gelap/Terang (kanan)
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(inner_w, 24.0),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            ui.label(
                                                egui::RichText::new(tr(
                                                    self.language,
                                                    "Tema",
                                                    "Theme",
                                                ))
                                                .size(11.0)
                                                .color(pal.text_muted),
                                            );
                                            for acc in AccentTheme::ALL {
                                                let selected = self.accent == acc;
                                                let (r, resp) = ui.allocate_exact_size(
                                                    egui::vec2(17.0, 17.0),
                                                    egui::Sense::click(),
                                                );
                                                ui.painter().circle_filled(
                                                    r.center(),
                                                    5.8,
                                                    acc.fill_accent(pal.mode),
                                                );
                                                if selected {
                                                    ui.painter().circle_stroke(
                                                        r.center(),
                                                        8.0,
                                                        egui::Stroke::new(
                                                            1.5_f32,
                                                            pal.text_primary,
                                                        ),
                                                    );
                                                }
                                                if resp.on_hover_text(acc.label()).clicked()
                                                    && !selected
                                                {
                                                    self.accent = acc;
                                                    apply_ramp_theme(
                                                        ctx,
                                                        self.theme_mode,
                                                        self.accent,
                                                    );
                                                    self.simpan_config();
                                                }
                                            }

                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if let Some(new_mode) = ramp_theme_mode_toggle(
                                                        ui,
                                                        self.theme_mode,
                                                        self.accent,
                                                        &pal,
                                                    ) {
                                                        self.set_theme_mode(ctx, new_mode);
                                                    }
                                                },
                                            );
                                        },
                                    );

                                    ui.add_space(SPACE_SM);

                                    // Kartu Statistik Kaca
                                    let stats_resp = egui::Frame::none()
                                        .fill(pal.glass_card)
                                        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                        .rounding(egui::Rounding::same(CARD_RADIUS))
                                        .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.vertical(|ui| {
                                                ui.spacing_mut().item_spacing.y = 3.0;
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(format!(
                                                            "{} {}",
                                                            self.playlist.len(),
                                                            tr(self.language, "Lagu", "Tracks")
                                                        ))
                                                        .strong()
                                                        .size(12.5)
                                                        .color(pal.text_primary),
                                                    );
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            if self.hires_total > 0 {
                                                                ui.label(
                                                                    egui::RichText::new(format!(
                                                                        "{} HI-RES",
                                                                        self.hires_total
                                                                    ))
                                                                    .strong()
                                                                    .size(10.0)
                                                                    .color(pal.hires_gold),
                                                                );
                                                            }
                                                        },
                                                    );
                                                });
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "{} Lossless SQ • {} Folder",
                                                        self.sq_total,
                                                        self.daftar_folder.len()
                                                    ))
                                                    .size(10.5)
                                                    .color(pal.text_secondary),
                                                );
                                            });
                                        });
                                    paint_glass_specular_top(
                                        ui.painter(),
                                        stats_resp.response.rect,
                                        CARD_RADIUS,
                                        &pal,
                                    );
                                });
                            });
                        },
                    );
                paint_glass_specular_top(ui.painter(), side_resp.response.rect, PANEL_RADIUS, &pal);
            });
        }

        // === FLOATING GLASS PANEL UTAMA TENGAH ===
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(egui::Color32::TRANSPARENT)
                    .inner_margin(if spotify_fs {
                        egui::Margin::same(0.0)
                    } else {
                        egui::Margin::same(SPACE_MD)
                    }),
            )
            .show(ctx, |ui| {
                if spotify_fs {
                    self.render_fullscreen_spotify_stage(ui, ctx, is_playing, &pal);
                    return;
                }
                let panel_fill = if self.tab_aktif == NavTab::NowPlaying {
                    pal.glass_panel_stage
                } else {
                    pal.glass_panel_main
                };
                let main_resp = glass_panel_frame(
                    panel_fill,
                    egui::Margin::same(SPACE_LG),
                    &pal,
                )
                .show(ui, |ui| {
                    ui.set_min_size(ui.available_size());

                    if self.tab_aktif == NavTab::NowPlaying {
                        let trans = ease_out_cubic(self.view_transition);
                        if trans < 0.999 {
                            ui.multiply_opacity(0.25 + 0.75 * trans);
                            ui.add_space((1.0 - trans) * 8.0);
                        }
                        self.render_now_playing(ui, ctx, is_playing, &pal);
                        return;
                    }

                    if self.tab_aktif == NavTab::Playlist {
                        let trans = ease_out_cubic(self.view_transition);
                        if trans < 0.999 {
                            ui.multiply_opacity(0.25 + 0.75 * trans);
                            ui.add_space((1.0 - trans) * 7.0);
                        }
                        self.render_playlist_tab(ui, ctx, is_playing, &pal, now_time);
                        return;
                    }

                    if self.tab_aktif == NavTab::Statistik {
                        let trans = ease_out_cubic(self.view_transition);
                        if trans < 0.999 {
                            ui.multiply_opacity(0.25 + 0.75 * trans);
                            ui.add_space((1.0 - trans) * 7.0);
                        }
                        self.render_statistics_tab(ui, ctx, &pal);
                        return;
                    }

                    if self.tab_aktif == NavTab::Pengaturan {
                        let trans = ease_out_cubic(self.view_transition);
                        if trans < 0.999 {
                            ui.multiply_opacity(0.25 + 0.75 * trans);
                            ui.add_space((1.0 - trans) * 7.0);
                        }
                        self.render_settings_tab(ui, ctx, &pal, now_time);
                        return;
                    }

                    // --- BARIS HEADER 1: SEARCH GLASS PILL + ZOOM VIEW + SORT + ARAH ---
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 34.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = SPACE_SM;
                            let dir_btn_w = if self.sort_by == SortBy::BaruDitambahkan {
                                68.0
                            } else {
                                46.0
                            };
                            let controls_right_w = 136.0 + 8.0 + 168.0 + 8.0 + dir_btn_w + 8.0;
                            let search_box_w =
                                (ui.available_width() - controls_right_w).max(130.0);

                            egui::Frame::none()
                                .fill(pal.glass_pill)
                                .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                .rounding(egui::Rounding::same(17.0))
                                .inner_margin(egui::Margin::symmetric(14.0, 6.0))
                                .show(ui, |ui| {
                                    ui.allocate_ui(
                                        egui::vec2(search_box_w - 28.0, 20.0),
                                        |ui| {
                                            ui.horizontal_centered(|ui| {
                                                let clear_w = if self.cari.is_empty() {
                                                    0.0
                                                } else {
                                                    20.0
                                                };
                                                let te = ui.add(
                                                    egui::TextEdit::singleline(&mut self.cari)
                                                        .frame(false)
                                                        .hint_text(
                                                            tr(
                                                                self.language,
                                                                "Cari judul, artis, album, format... (Ctrl+F)",
                                                                "Search title, artist, album, format... (Ctrl+F)",
                                                            ),
                                                        )
                                                        .desired_width(
                                                            (ui.available_width() - clear_w)
                                                                .max(90.0),
                                                        ),
                                                );
                                                if self.focus_search_next {
                                                    te.request_focus();
                                                    self.focus_search_next = false;
                                                }
                                                if te.changed() {
                                                    self.cache_dirty = true;
                                                }
                                                if !self.cari.is_empty()
                                                    && ui
                                                        .add(
                                                            egui::Button::new(
                                                                egui::RichText::new("x")
                                                                    .color(pal.text_secondary),
                                                            )
                                                            .frame(false),
                                                        )
                                                        .clicked()
                                                {
                                                    self.cari.clear();
                                                    self.cache_dirty = true;
                                                }
                                            });
                                        },
                                    );
                                });

                            // Kontrol Zoom 6-Tingkat
                            if let Some(new_view) = ramp_view_mode_control(
                                ui,
                                self.list_view_mode,
                                self.accent,
                                &pal,
                                self.language,
                            ) {
                                self.set_list_view_mode(new_view, now_time);
                            }

                            let mut sort_changed = false;
                            egui::ComboBox::from_id_salt("ramp_sort_combo")
                                .selected_text(format!(
                                    "{}: {}",
                                    tr(self.language, "Urut", "Sort"),
                                    self.sort_by.label_lang(self.language)
                                ))
                                .width(164.0)
                                .show_ui(ui, |ui| {
                                    for opsi in SortBy::ALL {
                                        if ui
                                            .selectable_value(
                                                &mut self.sort_by,
                                                opsi,
                                                opsi.label_lang(self.language),
                                            )
                                            .changed()
                                        {
                                            sort_changed = true;
                                        }
                                    }
                                });

                            let dir_lbl = match (self.sort_by, self.sort_asc) {
                                (SortBy::BaruDitambahkan, true) => {
                                    tr(self.language, "Terbaru", "Newest")
                                }
                                (SortBy::BaruDitambahkan, false) => {
                                    tr(self.language, "Terlama", "Oldest")
                                }
                                (_, true) => "A-Z",
                                (_, false) => "Z-A",
                            };
                            if ui
                                .add_sized(
                                    egui::vec2(dir_btn_w - 2.0, 28.0),
                                    egui::Button::new(
                                        egui::RichText::new(dir_lbl)
                                            .size(11.5)
                                            .color(pal.text_primary),
                                    )
                                    .fill(pal.glass_elevated)
                                    .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                    .rounding(egui::Rounding::same(14.0)),
                                )
                                .clicked()
                            {
                                self.sort_asc = !self.sort_asc;
                                sort_changed = true;
                            }

                            if sort_changed {
                                self.terapkan_sortir();
                                self.simpan_config();
                            }
                        },
                    );

                    ui.add_space(SPACE_MD);

                    if self.playlist.is_empty() {
                        ui.centered_and_justified(|ui| {
                            ui.vertical_centered(|ui| {
                                if self.scan_rx.is_some() {
                                    ui.spinner();
                                    ui.add_space(SPACE_SM);
                                    ui.label(
                                        egui::RichText::new(&self.status)
                                            .size(14.0)
                                            .color(pal.text_primary),
                                    );
                                } else {
                                    ui.label(
                                        egui::RichText::new(tr(
                                            self.language,
                                            "Pustaka Musik Masih Kosong",
                                            "Your Music Library is Empty",
                                        ))
                                        .strong()
                                        .size(18.0)
                                        .color(pal.text_primary),
                                    );
                                    ui.add_space(SPACE_XS);
                                    ui.label(
                                        egui::RichText::new(tr(
                                            self.language,
                                            "Buka Pengaturan → Pustaka & Scan untuk menambah folder, atau Drag & Drop folder/file audio ke sini.",
                                            "Open Settings → Library & Scan to add folders, or Drag & Drop audio files/folders here.",
                                        ))
                                        .size(13.0)
                                        .color(pal.text_secondary),
                                    );
                                    ui.add_space(SPACE_MD);
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(tr(
                                                    self.language,
                                                    "Buka Pengaturan Pustaka",
                                                    "Open Library Settings",
                                                ))
                                                .strong()
                                                .size(12.5)
                                                .color(pal.text_on_accent),
                                            )
                                            .fill(acc_fill)
                                            .rounding(egui::Rounding::same(14.0)),
                                        )
                                        .clicked()
                                    {
                                        self.tab_aktif = NavTab::Pengaturan;
                                        self.settings_cat = 2;
                                        self.view_transition = 0.0;
                                    }
                                }
                            });
                        });
                        return;
                    }

                    // --- BARIS HEADER 2: JUDUL SECTION + PUTAR/ACAK SEMUA ---
                    let is_group_grid = matches!(
                        self.tab_aktif,
                        NavTab::Folder | NavTab::Artis | NavTab::Album | NavTab::Genre
                    ) && self.grup_dipilih.is_none();

                    let heading = if let Some(g) = &self.grup_dipilih {
                        g.clone()
                    } else {
                        match self.tab_aktif {
                            NavTab::SemuaLagu => tr(self.language, "Semua Lagu", "All Songs").to_string(),
                            NavTab::Playlist => tr(self.language, "Playlist Saya", "My Playlists").to_string(),
                            NavTab::Favorit => tr(self.language, "Lagu Favorit", "Favorite Tracks").to_string(),
                            NavTab::Riwayat => tr(self.language, "Terakhir Diputar", "Recently Played").to_string(),
                            NavTab::Folder => tr(self.language, "Folder Musik", "Music Folders").to_string(),
                            NavTab::Artis => tr(self.language, "Daftar Artis", "Artists").to_string(),
                            NavTab::Album => tr(self.language, "Daftar Album", "Albums").to_string(),
                            NavTab::Genre => tr(self.language, "Genre Musik", "Genres").to_string(),
                            NavTab::Statistik => tr(self.language, "Statistik & Wawasan", "Statistics & Insights").to_string(),
                            NavTab::Pengaturan => tr(self.language, "Pengaturan", "Settings").to_string(),
                            NavTab::NowPlaying => String::new(),
                        }
                    };

                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 30.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = SPACE_SM;
                            if self.grup_dipilih.is_some() {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new(tr(self.language, "< Kembali", "< Back"))
                                                .size(12.0)
                                                .color(pal.text_primary),
                                        )
                                        .fill(pal.glass_elevated)
                                        .stroke(egui::Stroke::new(1.0_f32, pal.glass_border))
                                        .rounding(egui::Rounding::same(14.0)),
                                    )
                                    .clicked()
                                {
                                    self.grup_dipilih = None;
                                    self.view_transition = 0.0;
                                    self.cache_dirty = true;
                                }
                            }

                            ui.label(
                                egui::RichText::new(heading)
                                    .strong()
                                    .size(18.0)
                                    .color(pal.text_primary),
                            );

                            if self.tab_aktif == NavTab::Folder && self.grup_dipilih.is_none() {
                                ui.add_space(SPACE_SM);
                                for (tree_val, lbl) in [
                                    (false, "Grid"),
                                    (true, tr(self.language, "Pohon Folder", "Folder Tree")),
                                ] {
                                    let active = self.folder_tree_mode == tree_val;
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(lbl)
                                                    .strong()
                                                    .size(11.5)
                                                    .color(if active {
                                                        pal.text_on_accent
                                                    } else {
                                                        pal.text_secondary
                                                    }),
                                            )
                                            .fill(if active { acc_fill } else { pal.glass_pill })
                                            .rounding(egui::Rounding::same(12.0)),
                                        )
                                        .clicked()
                                    {
                                        self.folder_tree_mode = tree_val;
                                    }
                                }
                            }

                            if !is_group_grid && !self.cached_visible_tracks.is_empty() {
                                let hrs = self.cached_visible_total_secs / 3600;
                                let mins = (self.cached_visible_total_secs % 3600) / 60;
                                let dur_str = if hrs > 0 {
                                    format!(
                                        "{}{} {}m",
                                        hrs,
                                        tr(self.language, "j", "h"),
                                        mins
                                    )
                                } else {
                                    format!("{}m", mins)
                                };
                                ui.label(
                                    egui::RichText::new(format!(
                                        "({} {} • {})",
                                        self.cached_visible_tracks.len(),
                                        tr(self.language, "lagu", "tracks"),
                                        dur_str
                                    ))
                                    .size(12.0)
                                    .color(pal.text_muted),
                                );

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = SPACE_SM;
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new(tr(
                                                        self.language,
                                                        "Acak Semua",
                                                        "Shuffle All",
                                                    ))
                                                    .strong()
                                                    .size(12.0)
                                                    .color(pal.text_on_accent),
                                                )
                                                .fill(acc_fill)
                                                .rounding(egui::Rounding::same(15.0)),
                                            )
                                            .clicked()
                                        {
                                            let vis = self.cached_visible_tracks.clone();
                                            if !vis.is_empty() {
                                                self.shuffle = true;
                                                let pick = vis[fastrand::usize(0..vis.len())];
                                                self.putar_dengan_konteks(ctx, pick, vis);
                                                self.simpan_config();
                                            }
                                        }

                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new(tr(
                                                        self.language,
                                                        "Putar Semua",
                                                        "Play All",
                                                    ))
                                                    .size(12.0)
                                                    .color(pal.text_primary),
                                                )
                                                .fill(pal.glass_elevated)
                                                .stroke(egui::Stroke::new(
                                                    1.0_f32,
                                                    pal.glass_border,
                                                ))
                                                .rounding(egui::Rounding::same(15.0)),
                                            )
                                            .clicked()
                                        {
                                            let vis = self.cached_visible_tracks.clone();
                                            if let Some(&first) = vis.first() {
                                                self.shuffle = false;
                                                self.putar_dengan_konteks(ctx, first, vis);
                                                self.simpan_config();
                                            }
                                        }

                                        if self.list_view_mode == ListViewMode::DetailList {
                                            if let Some(ai) = self.index_aktif {
                                                if let Some(pos) =
                                                    self.cached_rows.iter().position(|r| {
                                                        matches!(r, DisplayRow::TrackRow { track_idx, .. } if *track_idx == ai)
                                                    })
                                                {
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                egui::RichText::new("◎")
                                                                    .strong()
                                                                    .size(13.0)
                                                                    .color(acc_txt),
                                                            )
                                                            .fill(self.accent.soft_bg(pal.mode))
                                                            .stroke(egui::Stroke::new(
                                                                1.0_f32,
                                                                self.accent.border_tint(pal.mode),
                                                            ))
                                                            .rounding(egui::Rounding::same(15.0)),
                                                        )
                                                        .on_hover_text(tr(
                                                            self.language,
                                                            "Lompat ke lagu yang sedang diputar",
                                                            "Scroll to playing track",
                                                        ))
                                                        .clicked()
                                                    {
                                                        self.scroll_to_row = Some(pos);
                                                    }
                                                }
                                            }
                                        }
                                    },
                                );
                            }
                        },
                    );

                    ui.add_space(SPACE_MD);

                    // Transisi fade + slide-up lembut saat pindah tab, buka grup, atau ganti struktur tampilan
                    let trans_eased = ease_out_cubic(self.view_transition);
                    if trans_eased < 0.999 {
                        ui.multiply_opacity(0.25 + 0.75 * trans_eased);
                        ui.add_space((1.0 - trans_eased) * 7.0);
                    }

                    // === MODE 1: KATEGORI ZOOMABLE (FOLDER / ARTIS / ALBUM / GENRE) ===
                    if is_group_grid {
                        if self.tab_aktif == NavTab::Folder && self.folder_tree_mode {
                            self.render_folder_tree_view(ui, ctx, &pal);
                            return;
                        }
                        let groups = self.cached_groups.clone();
                        let show_cover_cards =
                            matches!(self.tab_aktif, NavTab::Album | NavTab::Artis);
                        let is_artist_tab = self.tab_aktif == NavTab::Artis;

                        if let Some(chosen) = render_library_categories(
                            ui,
                            self.list_view_mode,
                            self.view_zoom_visual,
                            &groups,
                            show_cover_cards,
                            is_artist_tab,
                            &mut self.thumb_cache,
                            self.accent,
                            &pal,
                            self.language,
                        ) {
                            self.grup_dipilih = Some(chosen);
                            self.view_transition = 0.0;
                            self.cache_dirty = true;
                        }
                        return;
                    }

                    // === MODE 2: DAFTAR LAGU (6 TINGKAT TAMPILAN ZOOMABLE) ===
                    if self.cached_visible_tracks.is_empty() {
                        ui.centered_and_justified(|ui| {
                            ui.label(
                                egui::RichText::new(if !self.cari.is_empty() {
                                    format!(
                                        "{} \"{}\".",
                                        tr(
                                            self.language,
                                            "Tidak ada lagu yang cocok dengan",
                                            "No tracks matching",
                                        ),
                                        self.cari
                                    )
                                } else if self.tab_aktif == NavTab::Favorit {
                                    tr(
                                        self.language,
                                        "Belum ada lagu favorit. Klik ikon hati pada lagu untuk menambahkannya.",
                                        "No favorite tracks yet. Click the heart icon on any track to add it.",
                                    )
                                    .to_string()
                                } else if self.tab_aktif == NavTab::Riwayat {
                                    tr(
                                        self.language,
                                        "Belum ada riwayat pemutaran.",
                                        "No playback history yet.",
                                    )
                                    .to_string()
                                } else {
                                    tr(
                                        self.language,
                                        "Tidak ada lagu di kategori ini.",
                                        "No tracks in this category.",
                                    )
                                    .to_string()
                                })
                                .color(pal.text_secondary),
                            );
                        });
                        return;
                    }

                    if self.list_view_mode != ListViewMode::DetailList {
                        let visible = self.cached_visible_tracks.clone();
                        let act = render_library_tracks(
                            ui,
                            self.list_view_mode,
                            self.view_zoom_visual,
                            &visible,
                            &self.playlist,
                            self.index_aktif,
                            is_playing,
                            &self.favorites,
                            &mut self.thumb_cache,
                            self.accent,
                            &pal,
                            now_time,
                            self.language,
                        );
                        if let Some(path) = act.toggle_fav {
                            self.toggle_favorite_path(path);
                        }
                        if let Some(ti) = act.add_to_playlist {
                            self.add_to_playlist_track = Some(ti);
                        }
                        if let Some(ti) = act.play_next {
                            self.queue_play_next(ti, now_time);
                        }
                        if let Some(ti) = act.add_to_queue {
                            self.queue_append_track(ti, now_time);
                        }
                        if let Some(p) = act.open_in_explorer {
                            self.open_track_in_explorer(&p, now_time);
                        }
                        if let Some(ti) = act.edit_tags {
                            self.open_tag_editor(ti);
                        }
                        if let Some(idx) = act.play_track {
                            self.putar_dengan_konteks(ctx, idx, visible);
                        }
                        return;
                    }

                    // Mode DetailList (dengan header grup Artis/Album + rel A-Z)
                    let total_rows = self.cached_rows.len();

                    let mut click_play_track: Option<usize> = None;
                    let mut toggle_fav_path: Option<PathBuf> = None;
                    let mut add_pl_track: Option<usize> = None;
                    let mut play_next_track: Option<usize> = None;
                    let mut add_queue_track: Option<usize> = None;
                    let mut explorer_path: Option<PathBuf> = None;
                    let mut edit_tag_track: Option<usize> = None;
                    let mut toggle_group_key: Option<String> = None;
                    let time_now = ctx.input(|i| i.time);
                    let show_az = self.tab_aktif == NavTab::SemuaLagu
                        && matches!(
                            self.sort_by,
                            SortBy::Judul | SortBy::Artis | SortBy::ArtisAlbum | SortBy::Album
                        )
                        && self.sort_asc;

                    let avail_size = ui.available_size();
                    let az_w = if show_az { 26.0 } else { 0.0 };
                    let list_w = (avail_size.x - az_w).max(200.0);
                    let list_h = avail_size.y.max(120.0);

                    ui.allocate_ui_with_layout(
                        egui::vec2(avail_size.x, list_h),
                        egui::Layout::left_to_right(egui::Align::TOP),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;

                            ui.allocate_ui_with_layout(
                                egui::vec2(list_w, list_h),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    let mut scroll = egui::ScrollArea::vertical()
                                        .id_salt("ramp_virtual_track_scroll")
                                        .max_height(list_h)
                                        .auto_shrink([false, false]);

                                    if let Some(target_row) = self.scroll_to_row.take() {
                                        scroll = scroll
                                            .vertical_scroll_offset(target_row as f32 * ROW_HEIGHT);
                                    }

                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    scroll.show_rows(
                                        ui,
                                        ROW_HEIGHT - 2.0,
                                        total_rows,
                                        |ui, row_range| {
                                            ui.spacing_mut().item_spacing.y = 3.0;
                                            let full_row_w =
                                                (ui.available_width() - 8.0).max(220.0);

                                            for r_idx in row_range {
                                                match &self.cached_rows[r_idx] {
                                                    DisplayRow::ArtistHeader {
                                                        key,
                                                        label,
                                                        count,
                                                        collapsed,
                                                    } => {
                                                        let (rect, resp) = ui.allocate_exact_size(
                                                            egui::vec2(
                                                                full_row_w,
                                                                ROW_HEIGHT - 2.0,
                                                            ),
                                                            egui::Sense::click(),
                                                        );
                                                        ui.painter().rect(
                                                            rect,
                                                            egui::Rounding::same(9.0),
                                                            if resp.hovered() {
                                                                pal.glass_card_hover
                                                            } else {
                                                                pal.glass_card
                                                            },
                                                            egui::Stroke::new(
                                                                1.0_f32,
                                                                pal.glass_border,
                                                            ),
                                                        );
                                                        paint_glass_specular_top(
                                                            ui.painter(),
                                                            rect,
                                                            9.0,
                                                            &pal,
                                                        );
                                                        let inner =
                                                            rect.shrink2(egui::vec2(12.0, 4.0));
                                                        let mut child = ui.new_child(
                                                            egui::UiBuilder::new()
                                                                .max_rect(inner)
                                                                .layout(
                                                                    egui::Layout::left_to_right(
                                                                        egui::Align::Center,
                                                                    ),
                                                                ),
                                                        );
                                                        child.set_clip_rect(
                                                            inner.intersect(ui.clip_rect()),
                                                        );
                                                        ramp_toggle_chevron(
                                                            &mut child,
                                                            *collapsed,
                                                            acc_txt,
                                                        );
                                                        child.add_space(SPACE_SM);
                                                        child.add(
                                                            egui::Label::new(
                                                                egui::RichText::new(label)
                                                                    .strong()
                                                                    .size(13.5)
                                                                    .color(pal.text_primary),
                                                            )
                                                            .truncate(),
                                                        );
                                                        child.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                ui.label(
                                                                    egui::RichText::new(format!(
                                                                        "{} {}",
                                                                        count,
                                                                        tr(
                                                                            self.language,
                                                                            "lagu",
                                                                            "tracks",
                                                                        )
                                                                    ))
                                                                    .size(11.0)
                                                                    .color(pal.text_muted),
                                                                );
                                                            },
                                                        );
                                                        if resp.clicked() {
                                                            toggle_group_key = Some(key.clone());
                                                        }
                                                    }

                                                    DisplayRow::AlbumHeader {
                                                        key,
                                                        label,
                                                        count,
                                                        indent,
                                                        collapsed,
                                                    } => {
                                                        let (outer, resp) = ui.allocate_exact_size(
                                                            egui::vec2(
                                                                full_row_w,
                                                                ROW_HEIGHT - 2.0,
                                                            ),
                                                            egui::Sense::click(),
                                                        );
                                                        let rect = egui::Rect::from_min_max(
                                                            egui::pos2(
                                                                outer.left() + *indent,
                                                                outer.top() + 2.0,
                                                            ),
                                                            egui::pos2(
                                                                outer.right(),
                                                                outer.bottom() - 2.0,
                                                            ),
                                                        );
                                                        ui.painter().rect(
                                                            rect,
                                                            egui::Rounding::same(8.0),
                                                            if resp.hovered() {
                                                                pal.glass_card_hover
                                                            } else {
                                                                pal.glass_elevated
                                                            },
                                                            egui::Stroke::new(
                                                                1.0_f32,
                                                                pal.glass_divider,
                                                            ),
                                                        );
                                                        let inner =
                                                            rect.shrink2(egui::vec2(12.0, 2.0));
                                                        let mut child = ui.new_child(
                                                            egui::UiBuilder::new()
                                                                .max_rect(inner)
                                                                .layout(
                                                                    egui::Layout::left_to_right(
                                                                        egui::Align::Center,
                                                                    ),
                                                                ),
                                                        );
                                                        child.set_clip_rect(
                                                            inner.intersect(ui.clip_rect()),
                                                        );
                                                        ramp_toggle_chevron(
                                                            &mut child,
                                                            *collapsed,
                                                            pal.text_secondary,
                                                        );
                                                        child.add_space(SPACE_SM);
                                                        child.add(
                                                            egui::Label::new(
                                                                egui::RichText::new(label)
                                                                    .strong()
                                                                    .size(12.5)
                                                                    .color(pal.text_secondary),
                                                            )
                                                            .truncate(),
                                                        );
                                                        child.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                ui.label(
                                                                    egui::RichText::new(format!(
                                                                        "{} {}",
                                                                        count,
                                                                        tr(
                                                                            self.language,
                                                                            "lagu",
                                                                            "tracks",
                                                                        )
                                                                    ))
                                                                    .size(10.5)
                                                                    .color(pal.text_muted),
                                                                );
                                                            },
                                                        );
                                                        if resp.clicked() {
                                                            toggle_group_key = Some(key.clone());
                                                        }
                                                    }

                                                    DisplayRow::TrackRow {
                                                        track_idx,
                                                        number_str,
                                                        show_artist,
                                                        indent,
                                                    } => {
                                                        let Some(track) =
                                                            self.playlist.get(*track_idx)
                                                        else {
                                                            continue;
                                                        };
                                                        let active =
                                                            self.index_aktif == Some(*track_idx);
                                                        let is_fav =
                                                            self.favorites.contains(&track.path);

                                                        let (outer, resp) = ui.allocate_exact_size(
                                                            egui::vec2(
                                                                full_row_w,
                                                                ROW_HEIGHT - 2.0,
                                                            ),
                                                            egui::Sense::click(),
                                                        );
                                                        let rect = egui::Rect::from_min_max(
                                                            egui::pos2(
                                                                outer.left() + *indent,
                                                                outer.top(),
                                                            ),
                                                            outer.max,
                                                        );

                                                        if active {
                                                            ui.painter().rect(
                                                                rect,
                                                                egui::Rounding::same(9.0),
                                                                self.accent.soft_bg(pal.mode),
                                                                egui::Stroke::new(
                                                                    1.0_f32,
                                                                    self.accent
                                                                        .border_tint(pal.mode),
                                                                ),
                                                            );
                                                            let bar = egui::Rect::from_center_size(
                                                                egui::pos2(
                                                                    rect.left() + 3.0,
                                                                    rect.center().y,
                                                                ),
                                                                egui::vec2(3.0, 20.0),
                                                            );
                                                            ui.painter().rect_filled(
                                                                bar,
                                                                egui::Rounding::same(2.0),
                                                                acc_fill,
                                                            );
                                                        } else if resp.hovered() {
                                                            ui.painter().rect(
                                                                rect,
                                                                egui::Rounding::same(9.0),
                                                                pal.glass_card_hover,
                                                                egui::Stroke::new(
                                                                    1.0_f32,
                                                                    pal.glass_border,
                                                                ),
                                                            );
                                                        } else {
                                                            ui.painter().line_segment(
                                                                [
                                                                    egui::pos2(
                                                                        rect.left() + 12.0,
                                                                        rect.bottom(),
                                                                    ),
                                                                    egui::pos2(
                                                                        rect.right() - 12.0,
                                                                        rect.bottom(),
                                                                    ),
                                                                ],
                                                                egui::Stroke::new(
                                                                    1.0_f32,
                                                                    pal.glass_divider,
                                                                ),
                                                            );
                                                        }

                                                        let mut heart_clicked = false;
                                                        let mut add_pl_clicked = false;
                                                        let inner =
                                                            rect.shrink2(egui::vec2(12.0, 3.0));
                                                        let mut child = ui.new_child(
                                                            egui::UiBuilder::new()
                                                                .max_rect(inner)
                                                                .layout(
                                                                    egui::Layout::left_to_right(
                                                                        egui::Align::Center,
                                                                    ),
                                                                ),
                                                        );
                                                        child.set_clip_rect(
                                                            inner.intersect(ui.clip_rect()),
                                                        );
                                                        child.spacing_mut().item_spacing.x =
                                                            SPACE_SM;

                                                        // Kolom 1 (28px)
                                                        child.allocate_ui(
                                                            egui::vec2(28.0, 24.0),
                                                            |ui| {
                                                                ui.centered_and_justified(|ui| {
                                                                    if active {
                                                                        ramp_animated_eq(
                                                                            ui,
                                                                            is_playing,
                                                                            time_now,
                                                                            self.accent,
                                                                            &pal,
                                                                        );
                                                                    } else {
                                                                        ui.label(
                                                                            egui::RichText::new(
                                                                                number_str,
                                                                            )
                                                                            .monospace()
                                                                            .size(11.0)
                                                                            .color(pal.text_muted),
                                                                        );
                                                                    }
                                                                });
                                                            },
                                                        );

                                                        let col_spec_w = 112.0;
                                                        let col_badge_w = 48.0;
                                                        let col_add_w = 22.0;
                                                        let col_heart_w = 22.0;
                                                        let col_dur_w = 42.0;
                                                        let right_block_w = col_spec_w
                                                            + col_badge_w
                                                            + col_add_w
                                                            + col_heart_w
                                                            + col_dur_w
                                                            + SPACE_SM * 5.0;
                                                        let title_w = (child.available_width()
                                                            - right_block_w)
                                                            .max(80.0);

                                                        // Kolom 2 (Flex): Judul + Artis/Album
                                                        child.allocate_ui_with_layout(
                                                            egui::vec2(title_w, 34.0),
                                                            egui::Layout::top_down(
                                                                egui::Align::LEFT,
                                                            ),
                                                            |ui| {
                                                                ui.set_min_width(title_w);
                                                                ui.spacing_mut().item_spacing.y =
                                                                    1.0;
                                                                if !*show_artist {
                                                                    ui.add_space(7.0);
                                                                }
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        egui::RichText::new(
                                                                            &track.judul,
                                                                        )
                                                                        .size(13.0)
                                                                        .color(if active {
                                                                            acc_txt
                                                                        } else {
                                                                            pal.text_primary
                                                                        }),
                                                                    )
                                                                    .truncate(),
                                                                );
                                                                if *show_artist {
                                                                    ui.add(
                                                                        egui::Label::new(
                                                                            egui::RichText::new(
                                                                                format!(
                                                                                    "{} • {}",
                                                                                    track.artis,
                                                                                    track.album
                                                                                ),
                                                                            )
                                                                            .size(10.5)
                                                                            .color(
                                                                                pal.text_secondary,
                                                                            ),
                                                                        )
                                                                        .truncate(),
                                                                    );
                                                                }
                                                            },
                                                        );

                                                        // Kolom 3 (116px): Tech Spec
                                                        child.allocate_ui(
                                                            egui::vec2(col_spec_w, 20.0),
                                                            |ui| {
                                                                ui.with_layout(
                                                                    egui::Layout::right_to_left(
                                                                        egui::Align::Center,
                                                                    ),
                                                                    |ui| {
                                                                        ui.add(
                                                                            egui::Label::new(
                                                                                egui::RichText::new(
                                                                                    &track.tech_spec_short,
                                                                                )
                                                                                .monospace()
                                                                                .size(9.5)
                                                                                .color(pal.text_muted),
                                                                            )
                                                                            .truncate(),
                                                                        );
                                                                    },
                                                                );
                                                            },
                                                        );

                                                        // Kolom 4 (50px): Quality Badge
                                                        child.allocate_ui(
                                                            egui::vec2(col_badge_w, 20.0),
                                                            |ui| {
                                                                ui.centered_and_justified(|ui| {
                                                                    ramp_quality_badge(
                                                                        ui,
                                                                        track.quality,
                                                                        &pal,
                                                                        true,
                                                                    );
                                                                });
                                                            },
                                                        );

                                                        // Kolom 4b (22px): Tambah ke Playlist (+)
                                                        child.allocate_ui(
                                                            egui::vec2(col_add_w, 24.0),
                                                            |ui| {
                                                                ui.centered_and_justified(|ui| {
                                                                    if ramp_add_playlist_button(
                                                                        ui,
                                                                        20.0,
                                                                        self.accent,
                                                                        &pal,
                                                                        self.language,
                                                                    )
                                                                    .clicked()
                                                                    {
                                                                        add_pl_clicked = true;
                                                                    }
                                                                });
                                                            },
                                                        );

                                                        // Kolom 5 (22px): Favorit Heart
                                                        child.allocate_ui(
                                                            egui::vec2(col_heart_w, 24.0),
                                                            |ui| {
                                                                ui.centered_and_justified(|ui| {
                                                                    if ramp_heart_button(
                                                                        ui,
                                                                        is_fav,
                                                                        20.0,
                                                                        &pal,
                                                                        self.language,
                                                                    )
                                                                    .clicked()
                                                                    {
                                                                        heart_clicked = true;
                                                                    }
                                                                });
                                                            },
                                                        );

                                                        // Kolom 6 (42px): Durasi
                                                        child.allocate_ui(
                                                            egui::vec2(col_dur_w, 20.0),
                                                            |ui| {
                                                                ui.with_layout(
                                                                    egui::Layout::right_to_left(
                                                                        egui::Align::Center,
                                                                    ),
                                                                    |ui| {
                                                                        ui.label(
                                                                            egui::RichText::new(
                                                                                &track.durasi_str,
                                                                            )
                                                                            .monospace()
                                                                            .size(11.0)
                                                                            .color(
                                                                                pal.text_secondary,
                                                                            ),
                                                                        );
                                                                    },
                                                                );
                                                            },
                                                        );

                                                        let mut ctx_act = TrackViewAction {
                                                            play_track: None,
                                                            play_next: None,
                                                            add_to_queue: None,
                                                            toggle_fav: None,
                                                            add_to_playlist: None,
                                                            open_in_explorer: None,
                                                            edit_tags: None,
                                                        };
                                                        attach_track_context_menu(
                                                            &resp,
                                                            *track_idx,
                                                            &track.path,
                                                            is_fav,
                                                            self.language,
                                                            &mut ctx_act,
                                                        );
                                                        if let Some(ti) = ctx_act.play_track {
                                                            click_play_track = Some(ti);
                                                        }
                                                        if let Some(ti) = ctx_act.play_next {
                                                            play_next_track = Some(ti);
                                                        }
                                                        if let Some(ti) = ctx_act.add_to_queue {
                                                            add_queue_track = Some(ti);
                                                        }
                                                        if let Some(ti) = ctx_act.add_to_playlist {
                                                            add_pl_track = Some(ti);
                                                        }
                                                        if let Some(p) = ctx_act.toggle_fav {
                                                            toggle_fav_path = Some(p);
                                                        }
                                                        if let Some(p) = ctx_act.open_in_explorer {
                                                            explorer_path = Some(p);
                                                        }
                                                        if let Some(ti) = ctx_act.edit_tags {
                                                            edit_tag_track = Some(ti);
                                                        }

                                                        if heart_clicked {
                                                            toggle_fav_path =
                                                                Some(track.path.clone());
                                                        } else if add_pl_clicked {
                                                            add_pl_track = Some(*track_idx);
                                                        } else if resp.clicked() {
                                                            click_play_track = Some(*track_idx);
                                                        }
                                                    }
                                                }
                                            }
                                        },
                                    );
                                },
                            );

                            // Kanan: Rel Kaca Indeks A-Z
                            if show_az {
                                let (rail_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(20.0, list_h),
                                    egui::Sense::hover(),
                                );
                                ui.painter().rect(
                                    rail_rect,
                                    egui::Rounding::same(10.0),
                                    pal.glass_card,
                                    egui::Stroke::new(1.0_f32, pal.glass_divider),
                                );

                                let inner_rail = rail_rect.shrink2(egui::vec2(1.0, 6.0));
                                let letter_h =
                                    (inner_rail.height() / 27.0).floor().clamp(10.0, 18.0);
                                let mut az_ui = ui.new_child(
                                    egui::UiBuilder::new()
                                        .max_rect(inner_rail)
                                        .layout(egui::Layout::top_down(egui::Align::Center)),
                                );
                                az_ui.set_clip_rect(inner_rail.intersect(ui.clip_rect()));
                                az_ui.spacing_mut().item_spacing.y = 0.0;

                                let letters = "#ABCDEFGHIJKLMNOPQRSTUVWXYZ";
                                for ch in letters.chars() {
                                    let (r, resp) = az_ui.allocate_exact_size(
                                        egui::vec2(18.0, letter_h),
                                        egui::Sense::click(),
                                    );
                                    az_ui.painter().text(
                                        r.center(),
                                        egui::Align2::CENTER_CENTER,
                                        ch.to_string(),
                                        egui::FontId::monospace(9.5),
                                        if resp.hovered() {
                                            acc_txt
                                        } else {
                                            pal.text_muted
                                        },
                                    );
                                    if resp.clicked() {
                                        let target_ch = ch.to_ascii_lowercase();
                                        let found = self.cached_rows.iter().position(|row| {
                                            let first_c = match row {
                                                DisplayRow::ArtistHeader { label, .. } => label
                                                    .split_once(". ")
                                                    .map(|(_, s)| s)
                                                    .unwrap_or(label)
                                                    .chars()
                                                    .next(),
                                                DisplayRow::AlbumHeader { label, .. } => label
                                                    .split_once(". ")
                                                    .map(|(_, s)| s)
                                                    .unwrap_or(label)
                                                    .chars()
                                                    .next(),
                                                DisplayRow::TrackRow { track_idx, .. } => self
                                                    .playlist
                                                    .get(*track_idx)
                                                    .and_then(|t| t.judul_low.chars().next()),
                                            };
                                            match first_c {
                                                Some(c) if target_ch == '#' => {
                                                    !c.is_ascii_alphabetic()
                                                }
                                                Some(c) => c.to_ascii_lowercase() >= target_ch,
                                                None => false,
                                            }
                                        });
                                        if let Some(pos) = found {
                                            self.scroll_to_row = Some(pos);
                                        }
                                    }
                                }
                            }
                        },
                    );

                    if let Some(key) = toggle_group_key {
                        if !self.grup_tersembunyi.remove(&key) {
                            self.grup_tersembunyi.insert(key);
                        }
                        self.cache_dirty = true;
                    }
                    if let Some(path) = toggle_fav_path {
                        self.toggle_favorite_path(path);
                    }
                    if let Some(ti) = add_pl_track {
                        self.add_to_playlist_track = Some(ti);
                    }
                    if let Some(ti) = play_next_track {
                        self.queue_play_next(ti, now_time);
                    }
                    if let Some(ti) = add_queue_track {
                        self.queue_append_track(ti, now_time);
                    }
                    if let Some(p) = explorer_path {
                        self.open_track_in_explorer(&p, now_time);
                    }
                    if let Some(ti) = edit_tag_track {
                        self.open_tag_editor(ti);
                    }
                    if let Some(idx) = click_play_track {
                        let ctx_queue = self.cached_visible_tracks.clone();
                        self.putar_dengan_konteks(ctx, idx, ctx_queue);
                    }
                });
                paint_glass_specular_top(ui.painter(), main_resp.response.rect, PANEL_RADIUS, &pal);
                if self.tab_aktif != NavTab::NowPlaying
                    && (self.tab_aktif != NavTab::Playlist || self.selected_playlist.is_some())
                    && self.zoom_toast_alpha > 0.01
                {
                    paint_zoom_toast(
                        ctx,
                        main_resp.response.rect,
                        self.list_view_mode,
                        self.view_zoom_visual,
                        self.zoom_toast_alpha,
                        self.accent,
                        &pal,
                        self.language,
                    );
                }

                // Glass Notice Toast untuk notifikasi impor/ekspor/tambah playlist
                if let Some((msg, until)) = &self.notice_toast {
                    if now_time < *until {
                        let rem = (*until - now_time) as f32;
                        let alpha = (rem / 0.45).clamp(0.0, 1.0);
                        paint_notice_toast(
                            ctx,
                            main_resp.response.rect,
                            msg,
                            alpha,
                            self.accent,
                            &pal,
                        );
                        ctx.request_repaint_after(Duration::from_millis(33));
                    } else {
                        self.notice_toast = None;
                    }
                }
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let cfg = self.build_config();
        let path = config_file_path();
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&cfg) {
            let _ = fs::write(&path, json);
        }
    }
}

fn format_total_duration_short(total_secs: u64, lang: AppLanguage) -> String {
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    if hours > 0 {
        format!("{}{} {}m", hours, tr(lang, "j", "h"), mins)
    } else if mins > 0 {
        format!("{}m", mins)
    } else {
        format!("{}{}", total_secs, tr(lang, "d", "s"))
    }
}

fn sanitize_filename(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        "playlist".to_string()
    } else {
        trimmed.to_string()
    }
}

fn paint_notice_toast(
    ctx: &egui::Context,
    panel_rect: egui::Rect,
    msg: &str,
    alpha: f32,
    accent: AccentTheme,
    pal: &ThemePalette,
) {
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("ramp_notice_toast"),
    ));
    let galley = painter.layout_no_wrap(
        msg.to_string(),
        egui::FontId::proportional(12.0),
        pal.text_primary.linear_multiply(alpha),
    );
    let w = (galley.size().x + 32.0).clamp(180.0, (panel_rect.width() - 40.0).max(200.0));
    let h = 34.0;
    let rect = egui::Rect::from_center_size(
        egui::pos2(panel_rect.center().x, panel_rect.bottom() - 28.0),
        egui::vec2(w, h),
    );
    painter.rect(
        rect,
        egui::Rounding::same(17.0),
        pal.glass_modal.linear_multiply(alpha),
        egui::Stroke::new(1.2_f32, accent.border_tint(pal.mode).linear_multiply(alpha)),
    );
    painter.galley(
        egui::pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        pal.text_primary.linear_multiply(alpha),
    );
}
