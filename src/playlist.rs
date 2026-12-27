use crate::models::Track;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Entri lagu portabel di dalam playlist: menyimpan path asli SEKALIGUS metadata identitas
/// agar tetap cocok saat dipindah antar folder, drive, atau perangkat (Windows/Android/Poweramp).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaylistEntry {
    pub path: PathBuf,
    pub file_name: String,
    pub file_stem: String,
    pub parent_folder: String,
    pub judul: String,
    pub artis: String,
    pub album: String,
    pub durasi_secs: u64,
}

impl Default for PlaylistEntry {
    fn default() -> Self {
        Self {
            path: PathBuf::new(),
            file_name: String::new(),
            file_stem: String::new(),
            parent_folder: String::new(),
            judul: String::new(),
            artis: String::new(),
            album: String::new(),
            durasi_secs: 0,
        }
    }
}

impl PlaylistEntry {
    pub fn from_track(track: &Track) -> Self {
        let file_name = track
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&track.nama_file)
            .to_string();

        Self {
            path: track.path.clone(),
            file_name,
            file_stem: track.nama_file.clone(),
            parent_folder: track.folder_induk.clone(),
            judul: track.judul.clone(),
            artis: track.artis.clone(),
            album: track.album.clone(),
            durasi_secs: track.durasi.as_secs(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct UserPlaylist {
    pub name: String,
    pub entries: Vec<PlaylistEntry>,
    pub created_at: u64,
    pub pinned: bool,
}

impl Default for UserPlaylist {
    fn default() -> Self {
        Self {
            name: "Playlist Baru".to_string(),
            entries: Vec::new(),
            created_at: 0,
            pinned: false,
        }
    }
}

impl UserPlaylist {
    pub fn new(name: String) -> Self {
        Self {
            name,
            entries: Vec::new(),
            created_at: unix_now_secs(),
            pinned: false,
        }
    }
}

/// Format file ekspor portabel JSON khusus RAMP
#[derive(Serialize, Deserialize)]
struct PortableJsonPlaylist {
    format: String,
    version: u32,
    name: String,
    entries: Vec<PlaylistEntry>,
}

/// Indeks pencarian cepat untuk mencocokkan entri playlist lintas-path dalam O(1)
pub struct LibraryMatcher {
    by_exact_path: HashMap<String, usize>,
    by_folder_and_file: HashMap<String, usize>,
    by_file_name: HashMap<String, Vec<usize>>,
    by_file_stem: HashMap<String, Vec<usize>>,
    by_artist_title: HashMap<String, usize>,
    by_title: HashMap<String, Vec<usize>>,
}

impl LibraryMatcher {
    pub fn build(library: &[Track]) -> Self {
        let mut by_exact_path = HashMap::with_capacity(library.len());
        let mut by_folder_and_file = HashMap::with_capacity(library.len());
        let mut by_file_name: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_file_stem: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_artist_title = HashMap::with_capacity(library.len());
        let mut by_title: HashMap<String, Vec<usize>> = HashMap::new();

        for (i, t) in library.iter().enumerate() {
            let norm_path = normalize_path_str(&t.path.to_string_lossy());
            by_exact_path.insert(norm_path, i);

            let fname = t
                .path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&t.nama_file)
                .trim()
                .to_lowercase();
            let folder = t.folder_induk.trim().to_lowercase();
            if !fname.is_empty() {
                if !folder.is_empty() {
                    by_folder_and_file
                        .entry(format!("{}/{}", folder, fname))
                        .or_insert(i);
                }
                by_file_name.entry(fname).or_default().push(i);
            }

            let stem = normalize_text(&t.nama_file);
            if !stem.is_empty() {
                by_file_stem.entry(stem).or_default().push(i);
            }

            let title_norm = normalize_text(&t.judul);
            let artist_norm = normalize_text(&t.artis);
            if !title_norm.is_empty() {
                if !artist_norm.is_empty() && artist_norm != "unknown artist" {
                    by_artist_title
                        .entry(format!("{}::{}", artist_norm, title_norm))
                        .or_insert(i);
                }
                by_title.entry(title_norm).or_default().push(i);
            }
        }

        Self {
            by_exact_path,
            by_folder_and_file,
            by_file_name,
            by_file_stem,
            by_artist_title,
            by_title,
        }
    }

    /// Resolver 6-tingkat lintas-path (Windows/Linux/Android/beda drive/beda folder/beda format)
    pub fn resolve(
        &self,
        entry: &PlaylistEntry,
        library: &[Track],
        playlist_dir: Option<&Path>,
    ) -> Option<usize> {
        let raw_path_str = entry.path.to_string_lossy();

        // Tier 1: Exact path match
        if !raw_path_str.is_empty() {
            let norm = normalize_path_str(&raw_path_str);
            if let Some(&idx) = self.by_exact_path.get(&norm) {
                return Some(idx);
            }
        }

        // Tier 2: Relative path terhadap lokasi file playlist yang diimpor
        if let Some(base_dir) = playlist_dir {
            if !raw_path_str.is_empty() {
                let candidate = base_dir.join(raw_path_str.replace('\\', "/"));
                let norm = normalize_path_str(&candidate.to_string_lossy());
                if let Some(&idx) = self.by_exact_path.get(&norm) {
                    return Some(idx);
                }
            }
        }

        // Ekstrak nama file & folder induk secara lintas-OS (handle '/' maupun '\')
        let (parsed_folder, parsed_fname, parsed_stem) = extract_cross_os_components(&raw_path_str);
        let fname = if !entry.file_name.trim().is_empty() {
            entry.file_name.trim().to_lowercase()
        } else {
            parsed_fname
        };
        let folder = if !entry.parent_folder.trim().is_empty() {
            entry.parent_folder.trim().to_lowercase()
        } else {
            parsed_folder
        };
        let stem = if !entry.file_stem.trim().is_empty() {
            normalize_text(&entry.file_stem)
        } else {
            normalize_text(&parsed_stem)
        };

        // Tier 3: Parent folder + exact filename (sangat akurat saat pindah drive / HP -> PC)
        if !folder.is_empty() && !fname.is_empty() {
            if let Some(&idx) = self.by_folder_and_file.get(&format!("{}/{}", folder, fname)) {
                return Some(idx);
            }
        }

        // Tier 4: Exact filename di folder mana pun (pilih yang durasinya paling dekat bila ada duplikat)
        if !fname.is_empty() {
            if let Some(cands) = self.by_file_name.get(&fname) {
                return pick_best_candidate(cands, library, entry);
            }
        }

        // Tier 5: Cocokkan metadata Artist + Title (tetap cocok walau file diganti nama / beda ekstensi MP3<->FLAC)
        let title_norm = normalize_text(&entry.judul);
        let artist_norm = normalize_text(&entry.artis);
        if !title_norm.is_empty() && !artist_norm.is_empty() && artist_norm != "unknown artist" {
            if let Some(&idx) = self
                .by_artist_title
                .get(&format!("{}::{}", artist_norm, title_norm))
            {
                return Some(idx);
            }
        }

        // Tier 6a: Cocokkan stem nama file tanpa ekstensi (mis. pindah dari .mp3 ke .flac)
        if !stem.is_empty() {
            if let Some(cands) = self.by_file_stem.get(&stem) {
                return pick_best_candidate(cands, library, entry);
            }
        }

        // Tier 6b: Cocokkan judul saja jika unik atau durasinya cocok dalam ±3 detik
        if !title_norm.is_empty() {
            if let Some(cands) = self.by_title.get(&title_norm) {
                if cands.len() == 1 {
                    return Some(cands[0]);
                }
                if entry.durasi_secs > 0 {
                    if let Some(&best) = cands.iter().find(|&&i| {
                        let d = library[i].durasi.as_secs();
                        d.abs_diff(entry.durasi_secs) <= 3
                    }) {
                        return Some(best);
                    }
                }
                return pick_best_candidate(cands, library, entry);
            }
        }

        None
    }
}

fn pick_best_candidate(
    cands: &[usize],
    library: &[Track],
    entry: &PlaylistEntry,
) -> Option<usize> {
    if cands.is_empty() {
        return None;
    }
    if cands.len() == 1 {
        return Some(cands[0]);
    }
    let target_artist = normalize_text(&entry.artis);
    let target_album = normalize_text(&entry.album);

    let mut best_idx = cands[0];
    let mut best_score: i32 = -1;

    for &idx in cands {
        let t = &library[idx];
        let mut score = 0;
        if !target_artist.is_empty() && normalize_text(&t.artis) == target_artist {
            score += 4;
        }
        if !target_album.is_empty() && normalize_text(&t.album) == target_album {
            score += 3;
        }
        if entry.durasi_secs > 0 && t.durasi.as_secs().abs_diff(entry.durasi_secs) <= 2 {
            score += 2;
        }
        if score > best_score {
            best_score = score;
            best_idx = idx;
        }
    }

    Some(best_idx)
}

fn normalize_path_str(raw: &str) -> String {
    let trimmed = raw
        .trim()
        .trim_start_matches('\u{feff}')
        .trim_matches('"')
        .strip_prefix("file:///")
        .or_else(|| raw.trim().strip_prefix("file://"))
        .unwrap_or(raw.trim());
    percent_decode_simple(trimmed)
        .replace('\\', "/")
        .to_lowercase()
}

fn extract_cross_os_components(raw: &str) -> (String, String, String) {
    let cleaned = normalize_path_str(raw);
    let parts: Vec<&str> = cleaned.split('/').filter(|s| !s.is_empty()).collect();
    let fname = parts.last().copied().unwrap_or("").to_string();
    let folder = if parts.len() >= 2 {
        parts[parts.len() - 2].to_string()
    } else {
        String::new()
    };
    let stem = match fname.rsplit_once('.') {
        Some((s, _)) if !s.is_empty() => s.to_string(),
        _ => fname.clone(),
    };
    (folder, fname, stem)
}

fn normalize_text(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c.is_whitespace() {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn percent_decode_simple(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// Hasil impor playlist
pub struct ImportResult {
    pub playlist: UserPlaylist,
    pub total_in_file: usize,
    pub matched_count: usize,
}

/// Mengimpor file playlist `.m3u8`, `.m3u`, atau `.json` (RAMP Portable) dan langsung
/// mencocokkan lagu dengan pustaka lokal meskipun path penyimpanannya berbeda!
pub fn import_playlist_file(file_path: &Path, library: &[Track]) -> Result<ImportResult, String> {
    let raw = fs::read_to_string(file_path)
        .map_err(|e| format!("Gagal membaca file playlist: {}", e))?;
    let cleaned = raw.strip_prefix('\u{feff}').unwrap_or(&raw);

    let default_name = file_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Playlist Impor")
        .trim_end_matches(".ramp")
        .to_string();

    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    let (parsed_name, raw_entries) = if ext == "json" || cleaned.trim_start().starts_with('{') {
        parse_json_playlist(cleaned, &default_name)?
    } else {
        parse_m3u_playlist(cleaned, &default_name)
    };

    let matcher = LibraryMatcher::build(library);
    let base_dir = file_path.parent();
    let total_in_file = raw_entries.len();
    let mut matched_count = 0usize;
    let mut resolved_entries = Vec::with_capacity(raw_entries.len());

    for entry in raw_entries {
        if let Some(track_idx) = matcher.resolve(&entry, library, base_dir) {
            // Perbarui path & metadata ke track lokal yang cocok agar langsung siap diputar
            resolved_entries.push(PlaylistEntry::from_track(&library[track_idx]));
            matched_count += 1;
        } else {
            // Simpan tetap sebagai entri portabel agar tidak hilang jika folder musiknya ditambahkan nanti
            resolved_entries.push(entry);
        }
    }

    Ok(ImportResult {
        playlist: UserPlaylist {
            name: parsed_name,
            entries: resolved_entries,
            created_at: unix_now_secs(),
            pinned: false,
        },
        total_in_file,
        matched_count,
    })
}

fn parse_json_playlist(raw: &str, default_name: &str) -> Result<(String, Vec<PlaylistEntry>), String> {
    if let Ok(portable) = serde_json::from_str::<PortableJsonPlaylist>(raw) {
        let name = if portable.name.trim().is_empty() {
            default_name.to_string()
        } else {
            portable.name
        };
        return Ok((name, portable.entries));
    }
    if let Ok(user_pl) = serde_json::from_str::<UserPlaylist>(raw) {
        let name = if user_pl.name.trim().is_empty() {
            default_name.to_string()
        } else {
            user_pl.name
        };
        return Ok((name, user_pl.entries));
    }
    Err("Format JSON playlist tidak dikenali.".to_string())
}

fn parse_m3u_playlist(raw: &str, default_name: &str) -> (String, Vec<PlaylistEntry>) {
    let mut name = default_name.to_string();
    let mut entries = Vec::new();

    let mut pending_dur: u64 = 0;
    let mut pending_artist = String::new();
    let mut pending_title = String::new();
    let mut pending_album = String::new();

    for line in raw.lines() {
        let trimmed = line.trim().trim_start_matches('\u{feff}');
        if trimmed.is_empty() {
            continue;
        }

        if let Some(pl_name) = trimmed.strip_prefix("#PLAYLIST:") {
            let n = pl_name.trim();
            if !n.is_empty() {
                name = n.to_string();
            }
            continue;
        }

        if let Some(alb) = trimmed.strip_prefix("#EXTALB:") {
            pending_album = alb.trim().to_string();
            continue;
        }

        if let Some(extinf) = trimmed.strip_prefix("#EXTINF:") {
            // Format: #EXTINF:245,Artist - Title
            if let Some((dur_part, info_part)) = extinf.split_once(',') {
                if let Ok(d) = dur_part.trim().parse::<i64>() {
                    pending_dur = d.max(0) as u64;
                }
                let info = info_part.trim();
                if let Some((art, tit)) = info.split_once(" - ") {
                    pending_artist = art.trim().to_string();
                    pending_title = tit.trim().to_string();
                } else {
                    pending_title = info.to_string();
                }
            }
            continue;
        }

        if trimmed.starts_with('#') {
            continue;
        }

        let (folder, fname, stem) = extract_cross_os_components(trimmed);
        let judul = if !pending_title.is_empty() {
            pending_title.clone()
        } else {
            stem.clone()
        };

        entries.push(PlaylistEntry {
            path: PathBuf::from(trimmed),
            file_name: fname,
            file_stem: stem,
            parent_folder: folder,
            judul,
            artis: pending_artist.clone(),
            album: pending_album.clone(),
            durasi_secs: pending_dur,
        });

        pending_dur = 0;
        pending_artist.clear();
        pending_title.clear();
        pending_album.clear();
    }

    (name, entries)
}

/// Ekspor playlist ke format universal `.m3u8` (kompatibel Poweramp, VLC, Foobar2000, Android, PC)
/// dengan metadata `#EXTINF` & `#EXTALB` agar bisa dicocokkan lintas-path saat diimpor ulang.
pub fn export_playlist_m3u8(
    playlist: &UserPlaylist,
    dest_path: &Path,
    library: &[Track],
) -> Result<usize, String> {
    let matcher = LibraryMatcher::build(library);
    let dest_dir = dest_path.parent();
    let mut out = String::new();
    out.push_str("#EXTM3U\n");
    out.push_str(&format!("#PLAYLIST:{}\n", playlist.name));

    let mut count = 0usize;
    for entry in &playlist.entries {
        let resolved = matcher
            .resolve(entry, library, None)
            .and_then(|i| library.get(i));

        let (dur, artist, title, album, path_buf) = if let Some(t) = resolved {
            (
                t.durasi.as_secs(),
                t.artis.as_str(),
                t.judul.as_str(),
                t.album.as_str(),
                t.path.as_path(),
            )
        } else {
            (
                entry.durasi_secs,
                entry.artis.as_str(),
                entry.judul.as_str(),
                entry.album.as_str(),
                entry.path.as_path(),
            )
        };

        if !album.is_empty() {
            out.push_str(&format!("#EXTALB:{}\n", album));
        }
        if !artist.is_empty() && artist != "Unknown Artist" {
            out.push_str(&format!("#EXTINF:{},{} - {}\n", dur, artist, title));
        } else {
            out.push_str(&format!("#EXTINF:{},{}\n", dur, title));
        }

        // Gunakan path relatif jika berada di bawah folder tujuan ekspor agar lebih portabel
        let written_path = dest_dir
            .and_then(|d| path_buf.strip_prefix(d).ok())
            .unwrap_or(path_buf);
        out.push_str(&written_path.to_string_lossy().replace('\\', "/"));
        out.push('\n');
        count += 1;
    }

    fs::write(dest_path, out).map_err(|e| format!("Gagal menyimpan file M3U8: {}", e))?;
    Ok(count)
}

/// Ekspor playlist ke format JSON portabel RAMP (menyimpan seluruh metadata untuk pencocokan 100% lintas perangkat/path)
pub fn export_playlist_json(
    playlist: &UserPlaylist,
    dest_path: &Path,
    library: &[Track],
) -> Result<usize, String> {
    let matcher = LibraryMatcher::build(library);
    let refreshed_entries: Vec<PlaylistEntry> = playlist
        .entries
        .iter()
        .map(|entry| {
            if let Some(t) = matcher
                .resolve(entry, library, None)
                .and_then(|i| library.get(i))
            {
                PlaylistEntry::from_track(t)
            } else {
                entry.clone()
            }
        })
        .collect();

    let count = refreshed_entries.len();
    let payload = PortableJsonPlaylist {
        format: "RAMP-PORTABLE-PLAYLIST".to_string(),
        version: 1,
        name: playlist.name.clone(),
        entries: refreshed_entries,
    };

    let json = serde_json::to_string_pretty(&payload)
        .map_err(|e| format!("Gagal serialisasi JSON playlist: {}", e))?;
    fs::write(dest_path, json).map_err(|e| format!("Gagal menyimpan file JSON: {}", e))?;
    Ok(count)
}
