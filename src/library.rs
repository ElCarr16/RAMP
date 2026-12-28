use crate::lyrics::{load_lyrics_for_track, LyricsData};
use crate::models::{format_durasi, QualityTier, Track};
use eframe::egui;
use lofty::prelude::{Accessor, AudioFile, TaggedFileExt};
use lofty::probe::Probe;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, UNIX_EPOCH};
use walkdir::WalkDir;

pub const SUPPORTED_EXTENSIONS: [&str; 7] = ["mp3", "flac", "wav", "ogg", "m4a", "aac", "aiff"];

pub fn is_supported_audio_file(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| SUPPORTED_EXTENSIONS.contains(&e.to_lowercase().as_str()))
            .unwrap_or(false)
}

fn classify_quality(
    format_audio: &str,
    sample_rate: Option<u32>,
    bit_depth: Option<u8>,
    bitrate: Option<u32>,
) -> QualityTier {
    let is_lossless = matches!(format_audio, "FLAC" | "WAV" | "AIFF" | "ALAC" | "DSF" | "DFF")
        || (format_audio == "M4A"
            && bit_depth.unwrap_or(0) >= 16
            && bitrate.unwrap_or(0) >= 450);
    if is_lossless {
        if sample_rate.unwrap_or(0) > 44_100 || bit_depth.unwrap_or(0) >= 24 {
            QualityTier::HiRes
        } else {
            QualityTier::Lossless
        }
    } else if bitrate.unwrap_or(0) >= 256 || sample_rate.unwrap_or(0) >= 48_000 {
        QualityTier::HighQuality
    } else {
        QualityTier::Standard
    }
}

fn parse_rg_db(raw: &str) -> Option<f32> {
    let cleaned = raw
        .trim()
        .trim_end_matches("dB")
        .trim_end_matches("DB")
        .trim();
    cleaned.parse::<f32>().ok().filter(|v| v.is_finite())
}

pub fn baca_metadata(path: &Path) -> Track {
    let nama_file = path
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or("Unknown")
        .to_string();

    let format_audio = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("AUDIO")
        .to_uppercase();

    let folder_induk = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("Lainnya")
        .to_string();

    let (file_size, date_added) = match fs::metadata(path) {
        Ok(m) => {
            let created = m
                .created()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let modified = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            (m.len(), created.max(modified))
        }
        Err(_) => (0, 0),
    };

    let mut judul = nama_file.clone();
    let mut artis = "Unknown Artist".to_string();
    let mut album = "Unknown Album".to_string();
    let mut genre = "Unknown Genre".to_string();
    let mut tahun = None;
    let mut track_number = None;
    let mut durasi = Duration::ZERO;
    let mut sample_rate = None;
    let mut bit_depth = None;
    let mut bitrate = None;
    let mut channels = None;
    let mut rg_track_gain = None;
    let mut rg_album_gain = None;
    let mut rg_track_peak = None;

    if let Ok(probe) = Probe::open(path) {
        if let Ok(tagged_file) = probe.read() {
            let props = tagged_file.properties();
            durasi = props.duration();
            sample_rate = props.sample_rate();
            bit_depth = props.bit_depth();
            bitrate = props.audio_bitrate().or_else(|| props.overall_bitrate());
            channels = props.channels();

            if let Some(tag) = tagged_file.primary_tag().or_else(|| tagged_file.first_tag()) {
                if let Some(t) = tag.title() {
                    if !t.trim().is_empty() {
                        judul = t.into_owned();
                    }
                }
                if let Some(a) = tag.artist() {
                    if !a.trim().is_empty() {
                        artis = a.into_owned();
                    }
                }
                if let Some(alb) = tag.album() {
                    if !alb.trim().is_empty() {
                        album = alb.into_owned();
                    }
                }
                if let Some(g) = tag.genre() {
                    if !g.trim().is_empty() {
                        genre = g.into_owned();
                    }
                }
                tahun = tag.year();
                track_number = tag.track();
                rg_track_gain = tag
                    .get_string(&lofty::prelude::ItemKey::ReplayGainTrackGain)
                    .and_then(parse_rg_db);
                rg_album_gain = tag
                    .get_string(&lofty::prelude::ItemKey::ReplayGainAlbumGain)
                    .and_then(parse_rg_db);
                rg_track_peak = tag
                    .get_string(&lofty::prelude::ItemKey::ReplayGainTrackPeak)
                    .and_then(|s| s.trim().parse::<f32>().ok().filter(|v| v.is_finite()));
            }
        }
    }

    let quality = classify_quality(&format_audio, sample_rate, bit_depth, bitrate);

    let judul_low = judul.to_lowercase();
    let artis_low = artis.to_lowercase();
    let album_low = album.to_lowercase();
    let genre_low = genre.to_lowercase();
    let nama_file_low = nama_file.to_lowercase();
    let search_key = format!(
        "{} {} {} {} {} {}",
        judul_low,
        artis_low,
        album_low,
        genre_low,
        folder_induk.to_lowercase(),
        format_audio.to_lowercase()
    );
    let durasi_str = format_durasi(durasi);

    let tech_spec_short = match (bit_depth, sample_rate, bitrate) {
        (Some(bd), Some(sr), _) => format!("{} {}/{:.1}k", format_audio, bd, sr as f32 / 1000.0),
        (None, Some(sr), Some(br)) if br > 0 => {
            format!("{} {}k / {:.1}kHz", format_audio, br, sr as f32 / 1000.0)
        }
        (None, Some(sr), _) => format!("{} {:.1}kHz", format_audio, sr as f32 / 1000.0),
        (_, _, Some(br)) if br > 0 => format!("{} {}kbps", format_audio, br),
        _ => format_audio.clone(),
    };

    Track {
        path: path.to_path_buf(),
        nama_file,
        format_audio,
        folder_induk,
        judul,
        artis,
        album,
        genre,
        tahun,
        track_number,
        durasi,
        sample_rate,
        bit_depth,
        bitrate,
        channels,
        file_size,
        date_added,
        quality,
        rg_track_gain,
        rg_album_gain,
        rg_track_peak,
        search_key,
        judul_low,
        artis_low,
        album_low,
        nama_file_low,
        durasi_str,
        tech_spec_short,
    }
}

const LIBRARY_CACHE_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct LibraryCacheData {
    version: u32,
    folders: Vec<PathBuf>,
    tracks: Vec<Track>,
}

/// Memuat cache metadata pustaka secara instan saat aplikasi dibuka (tanpa scan ulang disk)
pub fn load_library_cache(cache_path: &Path, expected_folders: &[PathBuf]) -> Option<Vec<Track>> {
    let raw = fs::read_to_string(cache_path).ok()?;
    let parsed: LibraryCacheData = serde_json::from_str(&raw).ok()?;
    if parsed.version != LIBRARY_CACHE_VERSION || parsed.tracks.is_empty() {
        return None;
    }
    let expected: HashSet<&PathBuf> = expected_folders.iter().collect();
    let cached: HashSet<&PathBuf> = parsed.folders.iter().collect();
    if expected != cached {
        return None;
    }
    Some(parsed.tracks)
}

/// Menyimpan cache metadata pustaka di background thread agar UI tetap mulus
pub fn save_library_cache_async(cache_path: PathBuf, folders: Vec<PathBuf>, tracks: Vec<Track>) {
    thread::spawn(move || {
        let data = LibraryCacheData {
            version: LIBRARY_CACHE_VERSION,
            folders,
            tracks,
        };
        if let Ok(json) = serde_json::to_string(&data) {
            if let Some(parent) = cache_path.parent() {
                if !parent.as_os_str().is_empty() {
                    let _ = fs::create_dir_all(parent);
                }
            }
            let _ = fs::write(cache_path, json);
        }
    });
}

fn file_fingerprint(path: &Path) -> Option<(u64, u64)> {
    let m = fs::metadata(path).ok()?;
    let created = m
        .created()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let modified = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Some((m.len(), created.max(modified)))
}

pub enum ScanEvent {
    Progress(usize),
    Finished(Vec<Track>),
}

/// Memindai semua folder secara asynchronous & inkremental di background thread:
/// file yang ukuran & timestamp-nya tidak berubah akan langsung memakai metadata cache!
pub fn spawn_library_scan(
    folders: Vec<PathBuf>,
    extra_files: Vec<PathBuf>,
    existing_tracks: Vec<Track>,
    ctx: egui::Context,
) -> Receiver<ScanEvent> {
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        let mut cached_map: HashMap<PathBuf, Track> = existing_tracks
            .into_iter()
            .map(|t| (t.path.clone(), t))
            .collect();
        let mut sudah_ada = HashSet::new();
        let mut daftar_lagu = Vec::new();

        let mut resolve_track = |path_buf: &PathBuf| -> Track {
            if let Some((size, stamp)) = file_fingerprint(path_buf) {
                if let Some(existing) = cached_map.get(path_buf) {
                    if existing.file_size == size && existing.date_added == stamp {
                        return cached_map.remove(path_buf).unwrap();
                    }
                }
            }
            baca_metadata(path_buf)
        };

        for file in extra_files {
            if is_supported_audio_file(&file) && sudah_ada.insert(file.clone()) {
                daftar_lagu.push(resolve_track(&file));
            }
        }

        for folder in &folders {
            if !folder.is_dir() {
                continue;
            }
            for entry in WalkDir::new(folder).into_iter().filter_map(|e| e.ok()) {
                let path = entry.path();
                if is_supported_audio_file(path) {
                    let path_buf = path.to_path_buf();
                    if sudah_ada.insert(path_buf.clone()) {
                        daftar_lagu.push(resolve_track(&path_buf));
                        if daftar_lagu.len() % 40 == 0 {
                            let _ = tx.send(ScanEvent::Progress(daftar_lagu.len()));
                            ctx.request_repaint();
                        }
                    }
                }
            }
        }

        let _ = tx.send(ScanEvent::Finished(daftar_lagu));
        ctx.request_repaint();
    });

    rx
}

/// Hasil decode artwork & lirik di background thread (0-stall di UI thread saat ganti lagu)
pub struct DecodedArt {
    pub path: PathBuf,
    pub cover: Option<egui::ColorImage>,
    pub bg_blur: Option<egui::ColorImage>,
    pub dominant_color: Option<egui::Color32>,
    pub smtc_cover_url: Option<String>,
    pub lyrics: LyricsData,
}

/// Memuat cover resolusi tinggi, ambient blur, warna dominan, & lirik secara non-blocking
pub fn spawn_now_playing_art(path: PathBuf, ctx: egui::Context) -> Receiver<DecodedArt> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let lyrics = load_lyrics_for_track(&path);
        let (cover, bg_blur, dominant_color, smtc_cover_url) = decode_cover_and_blur(&path);
        let _ = tx.send(DecodedArt {
            path,
            cover,
            bg_blur,
            dominant_color,
            smtc_cover_url,
            lyrics,
        });
        ctx.request_repaint();
    });
    rx
}

fn extract_dominant_color(rgba: &image::RgbaImage) -> Option<egui::Color32> {
    let mut sum_r = 0.0_f64;
    let mut sum_g = 0.0_f64;
    let mut sum_b = 0.0_f64;
    let mut weight_sum = 0.0_f64;

    let mut fallback_r = 0.0_f64;
    let mut fallback_g = 0.0_f64;
    let mut fallback_b = 0.0_f64;
    let mut fallback_n = 0.0_f64;

    for (idx, px) in rgba.pixels().enumerate() {
        if idx % 3 != 0 || px[3] < 160 {
            continue;
        }
        let r = px[0] as f64 / 255.0;
        let g = px[1] as f64 / 255.0;
        let b = px[2] as f64 / 255.0;

        fallback_r += r;
        fallback_g += g;
        fallback_b += b;
        fallback_n += 1.0;

        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let sat = if max_c > 0.001 {
            (max_c - min_c) / max_c
        } else {
            0.0
        };
        let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;

        if lum > 0.10 && lum < 0.90 && sat > 0.14 {
            let w = (sat * sat + 0.15) * (1.0 - (lum - 0.52).abs() * 1.15).max(0.2);
            sum_r += r * w;
            sum_g += g * w;
            sum_b += b * w;
            weight_sum += w;
        }
    }

    let (mut r, mut g, mut b) = if weight_sum > 0.01 {
        (sum_r / weight_sum, sum_g / weight_sum, sum_b / weight_sum)
    } else if fallback_n > 0.0 {
        (
            fallback_r / fallback_n,
            fallback_g / fallback_n,
            fallback_b / fallback_n,
        )
    } else {
        return None;
    };

    // Sedikit tingkatkan saturasi & jaga kecerahan agar glow kaca tampak hidup & elegan
    let avg = (r + g + b) / 3.0;
    let boost = 1.28;
    r = (avg + (r - avg) * boost).clamp(0.0, 1.0);
    g = (avg + (g - avg) * boost).clamp(0.0, 1.0);
    b = (avg + (b - avg) * boost).clamp(0.0, 1.0);

    let max_c = r.max(g).max(b);
    if max_c < 0.42 && max_c > 0.01 {
        let scale = 0.48 / max_c;
        r = (r * scale).min(1.0);
        g = (g * scale).min(1.0);
        b = (b * scale).min(1.0);
    }

    Some(egui::Color32::from_rgb(
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
    ))
}

fn decode_cover_and_blur(
    path: &Path,
) -> (
    Option<egui::ColorImage>,
    Option<egui::ColorImage>,
    Option<egui::Color32>,
    Option<String>,
) {
    let Ok(probe) = Probe::open(path) else {
        return (None, None, None, None);
    };
    let Ok(tagged_file) = probe.read() else {
        return (None, None, None, None);
    };
    let Some(tag) = tagged_file.primary_tag().or_else(|| tagged_file.first_tag()) else {
        return (None, None, None, None);
    };
    let Some(picture) = tag.pictures().first() else {
        return (None, None, None, None);
    };
    let Ok(img) = image::load_from_memory(picture.data()) else {
        return (None, None, None, None);
    };

    let sharp = img.thumbnail(512, 512).to_rgba8();
    let sharp_img = egui::ColorImage::from_rgba_unmultiplied(
        [sharp.width() as usize, sharp.height() as usize],
        sharp.as_raw(),
    );

    // Simpan thumbnail ringan untuk Windows SMTC flyout & Lock Screen
    let smtc_path = std::env::temp_dir().join("ramp_smtc_cover.png");
    let smtc_cover_url = if img.thumbnail(256, 256).save(&smtc_path).is_ok() {
        let p_str = smtc_path.to_string_lossy().replace('\\', "/");
        Some(format!("file:///{}", p_str.trim_start_matches('/')))
    } else {
        None
    };

    let small = img.resize_exact(96, 96, image::imageops::FilterType::Triangle);
    let dominant = extract_dominant_color(&small.to_rgba8());
    let blurred = small.blur(10.0).to_rgba8();
    let bg_img = egui::ColorImage::from_rgba_unmultiplied([96, 96], blurred.as_raw());

    (Some(sharp_img), Some(bg_img), dominant, smtc_cover_url)
}

fn decode_thumbnail(path: &Path) -> Option<egui::ColorImage> {
    let probe = Probe::open(path).ok()?;
    let tagged_file = probe.read().ok()?;
    let tag = tagged_file.primary_tag().or_else(|| tagged_file.first_tag())?;
    let picture = tag.pictures().first()?;
    let img = image::load_from_memory(picture.data()).ok()?;
    let thumb = img
        .resize_to_fill(160, 160, image::imageops::FilterType::Triangle)
        .to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [thumb.width() as usize, thumb.height() as usize],
        thumb.as_raw(),
    ))
}

/// Cache thumbnail album asynchronous dengan kapasitas terbatas agar hemat RAM & 0-stutter
pub struct ThumbCache {
    req_tx: Sender<PathBuf>,
    res_rx: Receiver<(PathBuf, Option<egui::ColorImage>)>,
    pending: HashSet<PathBuf>,
    loaded: HashMap<PathBuf, Option<egui::TextureHandle>>,
    order: Vec<PathBuf>,
    max_entries: usize,
}

impl ThumbCache {
    pub fn new(ctx: egui::Context, max_entries: usize) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<PathBuf>();
        let (res_tx, res_rx) = mpsc::channel::<(PathBuf, Option<egui::ColorImage>)>();

        thread::spawn(move || {
            while let Ok(path) = req_rx.recv() {
                let img = decode_thumbnail(&path);
                if res_tx.send((path, img)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });

        Self {
            req_tx,
            res_rx,
            pending: HashSet::new(),
            loaded: HashMap::new(),
            order: Vec::new(),
            max_entries,
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        // Batasi unggah tekstur ke GPU maks 2 per frame agar scroll grid tetap 60 FPS tanpa frame-drop
        let mut count = 0;
        while count < 2 {
            let Ok((path, maybe_img)) = self.res_rx.try_recv() else {
                break;
            };
            self.pending.remove(&path);
            let tex = maybe_img.map(|img| {
                ctx.load_texture(
                    format!("thumb_{}", path.display()),
                    img,
                    egui::TextureOptions::LINEAR,
                )
            });

            if !self.loaded.contains_key(&path) {
                if self.order.len() >= self.max_entries {
                    if let Some(oldest) = self.order.first().cloned() {
                        self.order.remove(0);
                        self.loaded.remove(&oldest);
                    }
                }
                self.order.push(path.clone());
            }
            self.loaded.insert(path, tex);
            count += 1;
        }
        if !self.pending.is_empty() && count > 0 {
            ctx.request_repaint();
        }
    }

    pub fn get_or_request(&mut self, path: &Path) -> Option<&egui::TextureHandle> {
        if let Some(entry) = self.loaded.get(path) {
            return entry.as_ref();
        }
        if !self.pending.contains(path) && self.pending.len() < 36 {
            let pb = path.to_path_buf();
            self.pending.insert(pb.clone());
            let _ = self.req_tx.send(pb);
        }
        None
    }

    pub fn invalidate(&mut self, path: &Path) {
        self.loaded.remove(path);
        self.pending.remove(path);
        self.order.retain(|p| p != path);
    }

    pub fn clear(&mut self) {
        self.loaded.clear();
        self.pending.clear();
        self.order.clear();
    }
}

/// Menyimpan perubahan tag metadata & gambar Cover Art langsung ke file audio via `lofty`
#[allow(clippy::too_many_arguments)]
pub fn save_track_tags(
    path: &Path,
    title: &str,
    artist: &str,
    album: &str,
    genre: &str,
    year: Option<u32>,
    track_number: Option<u32>,
    new_cover_path: Option<&Path>,
    new_cover_bytes: Option<&[u8]>,
) -> Result<Track, String> {
    use lofty::config::WriteOptions;
    use lofty::picture::{MimeType, Picture, PictureType};
    use lofty::tag::Tag;

    let mut tagged_file = Probe::open(path)
        .map_err(|e| format!("Gagal membuka file: {e}"))?
        .read()
        .map_err(|e| format!("Gagal membaca tag: {e}"))?;

    let tag_type = tagged_file.primary_tag_type();
    if tagged_file.primary_tag().is_none() {
        tagged_file.insert_tag(Tag::new(tag_type));
    }

    if let Some(tag) = tagged_file.primary_tag_mut() {
        tag.set_title(title.trim().to_string());
        tag.set_artist(artist.trim().to_string());
        tag.set_album(album.trim().to_string());
        if genre.trim().is_empty() {
            tag.remove_key(&lofty::prelude::ItemKey::Genre);
        } else {
            tag.set_genre(genre.trim().to_string());
        }
        if let Some(y) = year {
            tag.set_year(y);
        } else {
            tag.remove_key(&lofty::prelude::ItemKey::Year);
        }
        if let Some(tn) = track_number {
            tag.set_track(tn);
        } else {
            tag.remove_key(&lofty::prelude::ItemKey::TrackNumber);
        }
        if let Some(raw_bytes) = new_cover_bytes {
            let pic = Picture::new_unchecked(
                PictureType::CoverFront,
                Some(MimeType::Jpeg),
                None,
                raw_bytes.to_vec(),
            );
            tag.remove_picture_type(PictureType::CoverFront);
            tag.push_picture(pic);
        } else if let Some(cover_p) = new_cover_path {
            let bytes =
                fs::read(cover_p).map_err(|e| format!("Gagal membaca gambar cover: {e}"))?;
            let ext = cover_p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase();
            let mime = match ext.as_str() {
                "png" => MimeType::Png,
                "webp" => MimeType::Unknown("image/webp".to_string()),
                "bmp" => MimeType::Bmp,
                _ => MimeType::Jpeg,
            };
            let pic = Picture::new_unchecked(PictureType::CoverFront, Some(mime), None, bytes);
            tag.remove_picture_type(PictureType::CoverFront);
            tag.push_picture(pic);
        }
    }

    tagged_file
        .save_to_path(path, WriteOptions::default())
        .map_err(|e| format!("Gagal menyimpan tag ke file: {e}"))?;

    Ok(baca_metadata(path))
}
