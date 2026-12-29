use eframe::egui;
use lofty::file::AudioFile;
use lofty::prelude::{ItemKey, TaggedFileExt};
use lofty::probe::Probe;
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct LyricLine {
    pub time_sec: Option<f32>,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct LyricsData {
    pub lines: Vec<LyricLine>,
    pub is_synced: bool,
    pub source_label: String,
}

impl LyricsData {
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Cari indeks baris lirik aktif berdasarkan posisi waktu pemutaran saat ini
    pub fn active_line_index(&self, pos_sec: f32) -> Option<usize> {
        if !self.is_synced || self.lines.is_empty() {
            return None;
        }
        let mut active = None;
        for (i, line) in self.lines.iter().enumerate() {
            if let Some(t) = line.time_sec {
                if pos_sec + 0.12 >= t {
                    active = Some(i);
                } else {
                    break;
                }
            }
        }
        active
    }

    /// Waktu mulai baris pertama (untuk indikator intro Spotify sebelum lirik masuk)
    pub fn first_timestamp(&self) -> Option<f32> {
        self.lines.iter().find_map(|l| l.time_sec)
    }

    /// Waktu mulai baris berikutnya setelah `idx` (untuk progres baris aktif)
    pub fn next_timestamp_after(&self, idx: usize) -> Option<f32> {
        self.lines.get(idx + 1).and_then(|l| l.time_sec)
    }
}

/// Memuat lirik dari tag Lyrics yang tertanam di audio (prioritas jika tersinkron) atau file `.lrc` di sebelah file lagu
pub fn load_lyrics_for_track(audio_path: &Path) -> LyricsData {
    let mut best_plain: Option<LyricsData> = None;

    // 1. Cek embedded tag Lyrics dalam FLAC/MP3/OGG/M4A (prioritaskan jika synced)
    if let Ok(probe) = Probe::open(audio_path) {
        if let Ok(tagged) = probe.read() {
            for tag in tagged.tags() {
                if let Some(text) = tag.get_string(&ItemKey::Lyrics) {
                    let parsed = parse_lyrics_text(text, "Tag Embedded");
                    if parsed.is_synced {
                        return parsed;
                    }
                    if !parsed.is_empty() && best_plain.is_none() {
                        best_plain = Some(parsed);
                    }
                }

                for item in tag.items() {
                    let is_lyric_key = match item.key() {
                        ItemKey::Lyrics => true,
                        ItemKey::Unknown(k) => {
                            let up = k.to_ascii_uppercase();
                            up.contains("LYRIC") || up == "LRC"
                        }
                        _ => false,
                    };
                    if is_lyric_key {
                        if let Some(text) = item.value().text() {
                            let parsed = parse_lyrics_text(text, "Tag Embedded");
                            if parsed.is_synced {
                                return parsed;
                            }
                            if !parsed.is_empty() && best_plain.is_none() {
                                best_plain = Some(parsed);
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Cek file sidecar `.lrc` di sebelah file lagu
    let lrc_path = audio_path.with_extension("lrc");
    if lrc_path.is_file() {
        if let Ok(raw) = fs::read_to_string(&lrc_path) {
            let parsed = parse_lyrics_text(&raw, "File .LRC");
            if parsed.is_synced {
                return parsed;
            }
            if !parsed.is_empty() && best_plain.is_none() {
                best_plain = Some(parsed);
            }
        }
    }

    best_plain.unwrap_or_default()
}

pub fn parse_lyrics_text(raw: &str, source: &str) -> LyricsData {
    let mut synced_lines: Vec<LyricLine> = Vec::new();
    let mut plain_lines: Vec<LyricLine> = Vec::new();
    let mut offset_sec: f32 = 0.0;

    // Bersihkan UTF-8 BOM jika ada
    let cleaned_raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);

    for raw_line in cleaned_raw.lines() {
        let trimmed = raw_line.trim().trim_start_matches('\u{feff}');
        if trimmed.is_empty() {
            continue;
        }

        // Parse satu atau beberapa timestamp `[mm:ss.xx]`, `[mm:ss:xx]`, atau `[mm:ss]`
        let mut rest = trimmed;
        let mut timestamps = Vec::new();
        while rest.starts_with('[') {
            if let Some(close_idx) = rest.find(']') {
                let tag_body = rest[1..close_idx].trim();
                if let Some(sec) = parse_lrc_timestamp(tag_body) {
                    timestamps.push(sec);
                    rest = rest[close_idx + 1..].trim_start();
                    continue;
                } else {
                    // Tangani tag [offset:ms] standar LRC
                    if let Some(off_val) = tag_body
                        .strip_prefix("offset:")
                        .or_else(|| tag_body.strip_prefix("OFFSET:"))
                    {
                        if let Ok(ms) = off_val.trim().parse::<f32>() {
                            offset_sec = ms / 1000.0;
                        }
                    }
                    rest = rest[close_idx + 1..].trim_start();
                    if rest.is_empty() {
                        timestamps.clear();
                        break;
                    }
                    continue;
                }
            } else {
                break;
            }
        }

        // Bersihkan tag inline enhanced-LRC `<mm:ss.xx>` jika ada
        let clean_text = strip_inline_timestamps(rest.trim());
        if !timestamps.is_empty() {
            for t in timestamps {
                let adjusted = (t - offset_sec).max(0.0);
                synced_lines.push(LyricLine {
                    time_sec: Some(adjusted),
                    text: if clean_text.is_empty() {
                        "• • •".to_string()
                    } else {
                        clean_text.clone()
                    },
                });
            }
        } else if !clean_text.is_empty() {
            plain_lines.push(LyricLine {
                time_sec: None,
                text: clean_text,
            });
        }
    }

    if !synced_lines.is_empty() {
        synced_lines.sort_by(|a, b| {
            a.time_sec
                .unwrap_or(0.0)
                .partial_cmp(&b.time_sec.unwrap_or(0.0))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        LyricsData {
            lines: synced_lines,
            is_synced: true,
            source_label: format!("{} (Synced)", source),
        }
    } else {
        LyricsData {
            lines: plain_lines,
            is_synced: false,
            source_label: format!("{} (Teks)", source),
        }
    }
}

fn strip_inline_timestamps(s: &str) -> String {
    if !s.contains('<') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<' {
            let mut buf = String::new();
            let mut closed = false;
            for inner in chars.by_ref() {
                if inner == '>' {
                    closed = true;
                    break;
                }
                buf.push(inner);
            }
            if !closed || parse_lrc_timestamp(&buf).is_none() {
                out.push('<');
                out.push_str(&buf);
                if closed {
                    out.push('>');
                }
            }
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

fn parse_lrc_timestamp(tag: &str) -> Option<f32> {
    let parts: Vec<&str> = tag.split(':').collect();
    match parts.len() {
        // [mm:ss] atau [mm:ss.xx] atau [mm:ss.xxx]
        2 => {
            let mins: f32 = parts[0].trim().parse().ok()?;
            let secs: f32 = parts[1].trim().replace(',', ".").parse().ok()?;
            if mins >= 0.0 && secs >= 0.0 {
                Some(mins * 60.0 + secs)
            } else {
                None
            }
        }
        // [mm:ss:xx] (format centisecond pakai titik dua)
        3 => {
            let mins: f32 = parts[0].trim().parse().ok()?;
            let secs: f32 = parts[1].trim().parse().ok()?;
            let frac_str = parts[2].trim();
            let frac_val: f32 = frac_str.parse().ok()?;
            let divisor = if frac_str.len() >= 3 { 1000.0 } else { 100.0 };
            if mins >= 0.0 && secs >= 0.0 {
                Some(mins * 60.0 + secs + frac_val / divisor)
            } else {
                None
            }
        }
        _ => None,
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LrcCandidate {
    #[serde(default)]
    pub track_name: String,
    #[serde(default)]
    pub artist_name: String,
    #[serde(default)]
    pub album_name: String,
    #[serde(default)]
    pub duration: f64,
    pub synced_lyrics: Option<String>,
    pub plain_lyrics: Option<String>,
}

impl LrcCandidate {
    pub fn is_synced(&self) -> bool {
        self.synced_lyrics
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
    }

    pub fn raw_best_text(&self) -> Option<&str> {
        self.synced_lyrics
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.plain_lyrics
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
            })
    }

    pub fn preview_lines(&self) -> String {
        let Some(raw) = self.raw_best_text() else {
            return String::new();
        };
        let parsed = parse_lyrics_text(raw, "Preview");
        parsed
            .lines
            .iter()
            .take(3)
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join(" / ")
    }
}

pub struct LrcSearchResult {
    pub path: PathBuf,
    pub result: Result<Vec<LrcCandidate>, String>,
}

/// Mencari kandidat lirik di `lrclib.net` agar pengguna dapat memilih manual sebelum ditanamkan ke lagu
pub fn spawn_lrclib_search(
    audio_path: PathBuf,
    query: String,
    ctx: egui::Context,
) -> Receiver<LrcSearchResult> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let res = search_lrclib_blocking(&query);
        let _ = tx.send(LrcSearchResult {
            path: audio_path,
            result: res,
        });
        ctx.request_repaint();
    });
    rx
}

fn search_lrclib_blocking(query: &str) -> Result<Vec<LrcCandidate>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Err("Kata kunci pencarian lirik kosong.".to_string());
    }
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(6))
        .timeout(Duration::from_secs(12))
        .user_agent("RAMP/0.1.3 (https://github.com/ElCarr16/RAMP)")
        .build();

    let resp = agent
        .get("https://lrclib.net/api/search")
        .query("q", q)
        .call()
        .map_err(|e| format!("Gagal menghubungi LRCLIB: {e}"))?;

    let body = resp
        .into_string()
        .map_err(|e| format!("Gagal membaca respons LRCLIB: {e}"))?;
    let mut list: Vec<LrcCandidate> =
        serde_json::from_str(&body).map_err(|e| format!("Format respons LRCLIB tidak valid: {e}"))?;

    list.retain(|c| c.raw_best_text().is_some());
    // Prioritaskan lirik tersinkron [LRC] lebih dulu
    list.sort_by(|a, b| b.is_synced().cmp(&a.is_synced()));

    if list.is_empty() {
        return Err("Tidak ada lirik yang ditemukan di LRCLIB.".to_string());
    }
    Ok(list)
}

/// Menanamkan (embed) lirik `.lrc` atau teks langsung ke dalam tag metadata file audio
pub fn embed_lyrics_to_track(audio_path: &Path, raw_lyrics: &str) -> Result<(), String> {
    use lofty::config::WriteOptions;
    use lofty::tag::Tag;

    let mut tagged_file = Probe::open(audio_path)
        .map_err(|e| format!("Gagal membuka file audio: {e}"))?
        .read()
        .map_err(|e| format!("Gagal membaca tag file audio: {e}"))?;

    let tag_type = tagged_file.primary_tag_type();
    if tagged_file.primary_tag().is_none() {
        tagged_file.insert_tag(Tag::new(tag_type));
    }

    if let Some(tag) = tagged_file.primary_tag_mut() {
        tag.remove_key(&ItemKey::Lyrics);
        tag.insert_text(ItemKey::Lyrics, raw_lyrics.to_string());
    }

    tagged_file
        .save_to_path(audio_path, WriteOptions::default())
        .map_err(|e| format!("Gagal menanamkan lirik ke file audio: {e}"))?;

    Ok(())
}

/// Deteksi apakah teks mengandung karakter Jepang (Hiragana, Katakana, atau Kanji CJK)
pub fn contains_japanese(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            c as u32,
            0x3040..=0x309F // Hiragana
                | 0x30A0..=0x30FF // Katakana
                | 0x4E00..=0x9FFF // CJK Unified Ideographs
                | 0x3400..=0x4DBF // CJK Extension A
        )
    })
}

fn jp_segmenter() -> Option<&'static lindera::segmenter::Segmenter> {
    use lindera::dictionary::load_dictionary;
    use lindera::mode::Mode;
    use lindera::segmenter::Segmenter;
    use std::sync::OnceLock;

    static SEG: OnceLock<Option<Segmenter>> = OnceLock::new();
    SEG.get_or_init(|| {
        let dict = load_dictionary("embedded://ipadic").ok()?;
        Some(Segmenter::new(Mode::Normal, dict, None))
    })
    .as_ref()
}

fn katakana_to_natural_romaji(katakana: &str) -> String {
    use wana_kana::ConvertJapanese;
    // Ubah Katakana -> Hiragana dulu agar wana_kana menghasilkan huruf kecil & aturan hiragana konsisten
    let hira = katakana.to_hiragana();
    let raw = hira.to_romaji();
    // Ganti tanda vokal panjang 'ー' (atau '-') dengan pengulangan huruf vokal sebelumnya
    let mut out = String::with_capacity(raw.len());
    let mut prev_vowel: Option<char> = None;
    for ch in raw.chars() {
        if ch == 'ー' || ch == '-' {
            if let Some(v) = prev_vowel {
                out.push(v);
                continue;
            }
        }
        let lc = ch.to_ascii_lowercase();
        if matches!(lc, 'a' | 'i' | 'u' | 'e' | 'o') {
            prev_vowel = Some(lc);
        } else if !lc.is_ascii_alphabetic() {
            prev_vowel = None;
        }
        out.push(lc);
    }
    out
}

/// Konversi kalimat Jepang (Kanji + Hiragana + Katakana) menjadi Romaji 100% offline via IPADIC + wana_kana
pub fn to_romaji_japanese(text: &str) -> String {
    use std::borrow::Cow;
    use wana_kana::ConvertJapanese;

    let trimmed = text.trim();
    if trimmed.is_empty() || !contains_japanese(trimmed) {
        return text.to_string();
    }

    let Some(seg) = jp_segmenter() else {
        return trimmed.to_romaji().to_lowercase();
    };

    let Ok(mut tokens) = seg.segment(Cow::Borrowed(trimmed)) else {
        return trimmed.to_romaji().to_lowercase();
    };

    let mut out = String::new();
    let mut prev_is_punct_or_open = true;

    for token in tokens.iter_mut() {
        let surface = token.surface.to_string();
        if surface.trim().is_empty() {
            continue;
        }
        let details = token.details();
        let pos = details.first().copied().unwrap_or("");
        let sub_pos = details.get(1).copied().unwrap_or("");

        // Di IPADIC, index 7 adalah bacaan Katakana, kecuali partikel は ("wa") dan へ ("e")
        let piece = if pos == "助詞" && surface == "は" {
            "wa".to_string()
        } else if pos == "助詞" && surface == "へ" {
            "e".to_string()
        } else if let Some(katakana) = details
            .get(7)
            .copied()
            .filter(|r| !r.is_empty() && *r != "*")
        {
            katakana_to_natural_romaji(katakana)
        } else if contains_japanese(&surface) {
            katakana_to_natural_romaji(&surface)
        } else {
            surface.clone()
        };

        let is_close_punct = matches!(
            piece.as_str(),
            "," | "." | "!" | "?" | "。" | "、" | ")" | "]" | "」" | "』" | ":" | ";" | "~" | "…"
        );
        let is_open_punct = matches!(piece.as_str(), "(" | "[" | "「" | "『");
        // Gabungkan akhiran konjugasi verba/adjektiva agar alami (mis. mawaridashita, aishiteru)
        let attach_to_prev = pos == "助動詞"
            || sub_pos == "接尾"
            || (pos == "助詞" && sub_pos == "接続助詞" && matches!(surface.as_str(), "て" | "で"));

        if !out.is_empty() && !prev_is_punct_or_open && !is_close_punct && !attach_to_prev {
            out.push(' ');
        }
        out.push_str(&piece);
        prev_is_punct_or_open = is_open_punct;
    }

    if out.is_empty() {
        trimmed.to_romaji().to_lowercase()
    } else {
        out
    }
}

/// Konversi seluruh baris lirik ke Romaji (mengembalikan Vec dengan panjang sama persis)
pub fn convert_lyrics_to_romaji(lines: &[LyricLine]) -> Vec<String> {
    lines.iter().map(|l| to_romaji_japanese(&l.text)).collect()
}

pub fn lyrics_cache_key(lines: &[LyricLine]) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut h = DefaultHasher::new();
    lines.len().hash(&mut h);
    for l in lines {
        l.text.hash(&mut h);
    }
    format!("v3_{:016x}", h.finish())
}

/// Deteksi heuristik apakah lirik beraksara Latin sebenarnya adalah Romaji bahasa Jepang
pub fn looks_like_japanese_romaji(lines: &[String]) -> bool {
    use wana_kana::ConvertJapanese;

    if lines.iter().any(|l| contains_japanese(l)) {
        return false;
    }

    let joined = lines.join(" ");
    let lower = joined.to_lowercase();
    let alpha_count = lower.chars().filter(|c| c.is_ascii_alphabetic()).count();
    if alpha_count < 20 {
        return false;
    }

    // Konversi lowercase ke Hiragana: kata Romaji Jepang akan banyak berubah menjadi Hiragana
    let hira = lower.to_hiragana();
    let hira_count = hira
        .chars()
        .filter(|&c| matches!(c as u32, 0x3040..=0x309F))
        .count();
    let leftover_ascii = hira.chars().filter(|c| c.is_ascii_alphabetic()).count();

    let jp_markers = [
        "wa", "ga", "no", "ni", "wo", "mo", "de", "to", "ka", "ne", "yo", "na", "kara", "made",
        "kimi", "boku", "ore", "watashi", "anata", "ano", "kono", "sono", "mata", "dokka",
        "kokoro", "yume", "koi", "uta", "suki", "daisuki", "dakara", "zutto", "motto", "kitto",
        "sekai", "hikari", "sora", "kaze", "ame", "hana", "namida", "arigatou", "sayonara",
        "ima", "ashita", "kyou", "mirai", "koto",
    ];
    let mut marker_hits = 0usize;
    for w in lower.split(|c: char| !c.is_ascii_alphabetic()) {
        if jp_markers.contains(&w) {
            marker_hits += 1;
        }
    }

    if hira_count == 0 {
        return false;
    }

    // Lolos jika hampir seluruh teks jadi Hiragana, ATAU mayoritas jadi Hiragana + banyak partikel Jepang
    // (mengakomodasi lagu seperti "odoriko" yang punya "Tu-ru-ru-ru" atau sisipan kata Inggris)
    (leftover_ascii * 100 <= alpha_count * 18 && marker_hits >= 2)
        || (leftover_ascii * 100 <= alpha_count * 6)
        || (leftover_ascii * 100 <= alpha_count * 40 && marker_hits >= 4)
}

fn translate_chunk_google(
    chunk: &str,
    source_lang: &str,
    target_lang: &str,
) -> Result<String, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_read(Duration::from_secs(12))
        .timeout_connect(Duration::from_secs(8))
        .build();

    let resp = agent
        .get("https://translate.googleapis.com/translate_a/single")
        .query("client", "gtx")
        .query("sl", source_lang)
        .query("tl", target_lang)
        .query("dt", "t")
        .query("q", chunk)
        .call()
        .map_err(|e| format!("Gagal menghubungi layanan terjemahan: {e}"))?;

    let body = resp
        .into_string()
        .map_err(|e| format!("Gagal membaca respons terjemahan: {e}"))?;
    let val: serde_json::Value =
        serde_json::from_str(&body).map_err(|e| format!("Format respons terjemahan tidak valid: {e}"))?;

    let mut out = String::new();
    if let Some(arr) = val.get(0).and_then(|v| v.as_array()) {
        for seg in arr {
            if let Some(s) = seg.get(0).and_then(|v| v.as_str()) {
                out.push_str(s);
            }
        }
    }
    if out.is_empty() {
        Err("Hasil terjemahan kosong.".to_string())
    } else {
        Ok(out)
    }
}

/// Terjemahkan baris lirik di background (cek cache disk dulu, baru fetch online)
pub fn spawn_translate_lyrics(
    lines: Vec<String>,
    target_lang: String,
    cache_key: String,
    ctx: egui::Context,
) -> Receiver<Result<Vec<String>, String>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let cache_dir = crate::models::lyrics_cache_dir();
        let cache_file = cache_dir.join(format!("{}_{}.json", cache_key, target_lang));
        if let Ok(raw) = fs::read_to_string(&cache_file) {
            if let Ok(cached) = serde_json::from_str::<Vec<String>>(&raw) {
                if cached.len() == lines.len() {
                    let _ = tx.send(Ok(cached));
                    ctx.request_repaint();
                    return;
                }
            }
        }

        let is_romaji = looks_like_japanese_romaji(&lines);
        let source_lang = if is_romaji { "ja" } else { "auto" };

        // Kelompokkan ke chunk <= 1400 karakter agar aman dari batas panjang URL
        let mut translated_all = vec![String::new(); lines.len()];
        let mut i = 0;
        while i < lines.len() {
            use wana_kana::ConvertJapanese;
            let mut batch_indices = Vec::new();
            let mut batch_text = String::new();
            while i < lines.len() {
                let raw_line = lines[i].trim();
                let prepared = if is_romaji && !raw_line.is_empty() {
                    raw_line.to_lowercase().to_hiragana()
                } else {
                    raw_line.to_string()
                };
                let add_len = prepared.len() + 1;
                if !batch_indices.is_empty() && batch_text.len() + add_len > 1400 {
                    break;
                }
                if !batch_indices.is_empty() {
                    batch_text.push('\n');
                }
                // Gunakan placeholder agar baris kosong tetap terjaga indeksnya
                batch_text.push_str(if prepared.is_empty() { "♪" } else { &prepared });
                batch_indices.push(i);
                i += 1;
            }

            match translate_chunk_google(&batch_text, source_lang, &target_lang) {
                Ok(joined) => {
                    let parts: Vec<&str> = joined.split('\n').collect();
                    for (k, &orig_idx) in batch_indices.iter().enumerate() {
                        if lines[orig_idx].trim().is_empty() {
                            translated_all[orig_idx] = String::new();
                        } else if let Some(p) = parts.get(k) {
                            translated_all[orig_idx] = p.trim().to_string();
                        } else {
                            translated_all[orig_idx] = lines[orig_idx].clone();
                        }
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(e));
                    ctx.request_repaint();
                    return;
                }
            }
        }

        let _ = fs::create_dir_all(&cache_dir);
        if let Ok(json) = serde_json::to_string(&translated_all) {
            let _ = fs::write(&cache_file, json);
        }

        let _ = tx.send(Ok(translated_all));
        ctx.request_repaint();
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn japanese_detection_and_offline_romaji_works() {
        assert!(contains_japanese("今日はいい天気"));
        assert!(contains_japanese("カタカナ"));
        assert!(!contains_japanese("Hello World 123"));

        let romaji = to_romaji_japanese("今日はいい天気");
        let lower = romaji.to_lowercase();
        assert!(
            lower.contains("kyou") || lower.contains("tenki"),
            "Unexpected romaji output: {romaji}"
        );

        let particle_romaji = to_romaji_japanese("私は明日へ行く");
        assert!(
            particle_romaji.contains(" wa ") && particle_romaji.contains(" e "),
            "Particle wa/e failed: {particle_romaji}"
        );
        assert_eq!(particle_romaji, particle_romaji.to_lowercase());

        let coffee = to_romaji_japanese("コーヒー");
        assert!(!coffee.contains('-'), "Chouonpu '-' remained: {coffee}");

        let lines = vec![
            LyricLine {
                time_sec: Some(1.0),
                text: "愛してる".to_string(),
            },
            LyricLine {
                time_sec: Some(3.0),
                text: "Just a test".to_string(),
            },
        ];
        let conv = convert_lyrics_to_romaji(&lines);
        assert_eq!(conv.len(), 2);
        assert_eq!(conv[1], "Just a test");
    }

    #[test]
    fn romaji_detection_distinguishes_romaji_from_english_and_indonesian() {
        let romaji_lines = vec![
            "Kimi no koto ga suki dakara".to_string(),
            "Chiisana koi no uta wo utau yo".to_string(),
        ];
        assert!(looks_like_japanese_romaji(&romaji_lines));

        let odoriko_lines = vec![
            "Mawaridashita ano ko to boku no mirai ga".to_string(),
            "Tomari dokka de mata yarinaosetara".to_string(),
            "Tu-ru-ru-ru, tu-ru-ru-ru, tu-ru-ru".to_string(),
            "Tu-ru-ru-ru, tu-ru-ru-ru, tu-ru-ru".to_string(),
        ];
        assert!(looks_like_japanese_romaji(&odoriko_lines));

        let english_lines = vec![
            "I'm only one call away".to_string(),
            "I'll be there to save the day".to_string(),
        ];
        assert!(!looks_like_japanese_romaji(&english_lines));

        let indo_lines = vec![
            "Membangun dan menghancurkan".to_string(),
            "Semua yang telah kita lewati bersama".to_string(),
        ];
        assert!(!looks_like_japanese_romaji(&indo_lines));
    }
}
