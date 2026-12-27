use lofty::prelude::{ItemKey, TaggedFileExt};
use lofty::probe::Probe;
use std::fs;
use std::path::Path;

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

/// Memuat lirik dari file `.lrc` di sebelah file lagu, atau dari tag Lyrics yang tertanam di audio
pub fn load_lyrics_for_track(audio_path: &Path) -> LyricsData {
    // 1. Cek file sidecar `.lrc` di sebelah file lagu
    let lrc_path = audio_path.with_extension("lrc");
    if lrc_path.is_file() {
        if let Ok(raw) = fs::read_to_string(&lrc_path) {
            let parsed = parse_lyrics_text(&raw, "File .LRC");
            if !parsed.is_empty() {
                return parsed;
            }
        }
    }

    // 2. Cek embedded tag Lyrics dalam FLAC/MP3/OGG (termasuk tag custom SYNCEDLYRICS)
    if let Ok(probe) = Probe::open(audio_path) {
        if let Ok(tagged) = probe.read() {
            let mut best_plain: Option<LyricsData> = None;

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

            if let Some(plain) = best_plain {
                return plain;
            }
        }
    }

    LyricsData::default()
}

fn parse_lyrics_text(raw: &str, source: &str) -> LyricsData {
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
