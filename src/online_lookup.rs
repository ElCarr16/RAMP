use eframe::egui;
use serde::Deserialize;
use std::collections::HashSet;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

#[derive(Clone)]
pub struct OnlineCoverCandidate {
    pub album: String,
    pub artist: String,
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
    pub thumb_image: egui::ColorImage,
}

#[derive(Clone, Debug)]
pub struct OnlineMetadataCandidate {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub year: Option<u32>,
    pub track_number: Option<u32>,
    pub duration_secs: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItunesSearchResponse {
    results: Vec<ItunesTrackItem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItunesTrackItem {
    track_name: Option<String>,
    artist_name: Option<String>,
    collection_name: Option<String>,
    primary_genre_name: Option<String>,
    release_date: Option<String>,
    track_number: Option<u32>,
    track_time_millis: Option<u64>,
    artwork_url100: Option<String>,
}

fn build_http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(6))
        .timeout(Duration::from_secs(12))
        .user_agent("RAMP/0.1.3 (https://github.com/ElCarr16/RAMP)")
        .build()
}

pub fn spawn_cover_search(
    query: String,
    ctx: egui::Context,
) -> Receiver<Result<Vec<OnlineCoverCandidate>, String>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let res = fetch_covers_blocking(&query);
        let _ = tx.send(res);
        ctx.request_repaint();
    });
    rx
}

pub fn spawn_metadata_search(
    query: String,
    ctx: egui::Context,
) -> Receiver<Result<Vec<OnlineMetadataCandidate>, String>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let res = fetch_metadata_blocking(&query);
        let _ = tx.send(res);
        ctx.request_repaint();
    });
    rx
}

fn fetch_itunes_items(query: &str, limit: usize) -> Result<Vec<ItunesTrackItem>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Err("Kata kunci pencarian kosong.".to_string());
    }
    let agent = build_http_agent();
    let resp = agent
        .get("https://itunes.apple.com/search")
        .query("term", q)
        .query("media", "music")
        .query("entity", "song")
        .query("limit", &limit.to_string())
        .call()
        .map_err(|e| format!("Gagal menghubungi server pencarian: {e}"))?;

    let body = resp
        .into_string()
        .map_err(|e| format!("Gagal membaca respons server: {e}"))?;
    let parsed: ItunesSearchResponse =
        serde_json::from_str(&body).map_err(|e| format!("Format respons tidak valid: {e}"))?;
    Ok(parsed.results)
}

fn fetch_metadata_blocking(query: &str) -> Result<Vec<OnlineMetadataCandidate>, String> {
    let items = fetch_itunes_items(query, 15)?;
    let mut out = Vec::new();
    for item in items {
        let Some(title) = item.track_name.filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        let artist = item
            .artist_name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Unknown Artist".to_string());
        let album = item
            .collection_name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Unknown Album".to_string());
        let genre = item.primary_genre_name.unwrap_or_default();
        let year = item
            .release_date
            .as_deref()
            .and_then(|d| d.get(0..4))
            .and_then(|y| y.parse::<u32>().ok());
        let duration_secs = item.track_time_millis.unwrap_or(0) / 1000;

        out.push(OnlineMetadataCandidate {
            title,
            artist,
            album,
            genre,
            year,
            track_number: item.track_number,
            duration_secs,
        });
    }
    if out.is_empty() {
        return Err("Tidak ada metadata yang cocok ditemukan.".to_string());
    }
    Ok(out)
}

fn fetch_covers_blocking(query: &str) -> Result<Vec<OnlineCoverCandidate>, String> {
    let items = fetch_itunes_items(query, 16)?;
    let agent = build_http_agent();
    let mut seen_urls = HashSet::new();
    let mut out = Vec::new();

    for item in items {
        let Some(raw_url) = item.artwork_url100 else {
            continue;
        };
        let hi_url = raw_url
            .replace("100x100bb.", "1000x1000bb.")
            .replace("100x100-75.", "1000x1000-75.");
        if !seen_urls.insert(hi_url.clone()) {
            continue;
        }
        if out.len() >= 9 {
            break;
        }

        let resp = match agent.get(&hi_url).call() {
            Ok(r) => r,
            Err(_) => continue,
        };
        let mut bytes = Vec::new();
        if std::io::Read::read_to_end(&mut resp.into_reader(), &mut bytes).is_err()
            || bytes.is_empty()
        {
            continue;
        }

        let img = match image::load_from_memory(&bytes) {
            Ok(im) => im,
            Err(_) => continue,
        };
        let width = img.width();
        let height = img.height();
        let thumb = img.thumbnail(144, 144).to_rgba8();
        let thumb_image = egui::ColorImage::from_rgba_unmultiplied(
            [thumb.width() as usize, thumb.height() as usize],
            thumb.as_raw(),
        );

        out.push(OnlineCoverCandidate {
            album: item
                .collection_name
                .unwrap_or_else(|| "Album".to_string()),
            artist: item
                .artist_name
                .unwrap_or_else(|| "Artis".to_string()),
            width,
            height,
            bytes,
            thumb_image,
        });
    }

    if out.is_empty() {
        return Err("Tidak ada cover art yang ditemukan.".to_string());
    }
    Ok(out)
}

/// Kirim scrobble pemutaran ke ListenBrainz API di background thread
pub fn spawn_listenbrainz_submit(
    token: String,
    artist: String,
    title: String,
    album: String,
    duration_ms: u64,
) {
    let tok = token.trim().to_string();
    if tok.is_empty() || title.trim().is_empty() {
        return;
    }
    thread::spawn(move || {
        let now_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let payload = serde_json::json!({
            "listen_type": "single",
            "payload": [{
                "listened_at": now_unix,
                "track_metadata": {
                    "artist_name": artist,
                    "track_name": title,
                    "release_name": album,
                    "additional_info": {
                        "media_player": "RAMP",
                        "media_player_version": "0.1.4",
                        "duration_ms": duration_ms
                    }
                }
            }]
        });
        let _ = ureq::post("https://api.listenbrainz.org/1/submit-listens")
            .set("Authorization", &format!("Token {}", tok))
            .set("Content-Type", "application/json")
            .timeout(Duration::from_secs(6))
            .send_string(&payload.to_string());
    });
}
