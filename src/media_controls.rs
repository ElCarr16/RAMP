use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

/// Pengontrol OS Native Media (Windows SMTC: tombol media keyboard, TWS tap, Windows 11 flyout & Lock Screen)
pub struct OsMediaControls {
    controls: MediaControls,
    event_rx: Receiver<MediaControlEvent>,
}

impl OsMediaControls {
    pub fn new(cc: &eframe::CreationContext<'_>, ctx: &egui::Context) -> Option<Self> {
        #[cfg(target_os = "windows")]
        let hwnd = {
            let handle = cc.window_handle().ok()?;
            match handle.as_raw() {
                RawWindowHandle::Win32(h) => Some(h.hwnd.get() as *mut std::ffi::c_void),
                _ => None,
            }
        };
        #[cfg(not(target_os = "windows"))]
        let hwnd = None;

        let config = PlatformConfig {
            dbus_name: "ramp_audio_player",
            display_name: "RAMP",
            hwnd,
        };

        let mut controls = MediaControls::new(config).ok()?;
        let (tx, rx) = mpsc::channel::<MediaControlEvent>();
        let ctx_clone = ctx.clone();

        controls
            .attach(move |ev: MediaControlEvent| {
                let _ = tx.send(ev);
                ctx_clone.request_repaint();
            })
            .ok()?;

        let _ = controls.set_playback(MediaPlayback::Stopped);
        Some(Self {
            controls,
            event_rx: rx,
        })
    }

    pub fn try_recv(&self) -> Option<MediaControlEvent> {
        self.event_rx.try_recv().ok()
    }

    pub fn update_metadata(
        &mut self,
        title: &str,
        artist: &str,
        album: &str,
        duration: Duration,
        cover_url: Option<&str>,
    ) {
        let _ = self.controls.set_metadata(MediaMetadata {
            title: Some(title),
            artist: Some(artist),
            album: Some(album),
            duration: if duration > Duration::ZERO {
                Some(duration)
            } else {
                None
            },
            cover_url,
        });
    }

    pub fn update_playback(&mut self, has_track: bool, is_playing: bool, pos: Duration) {
        let pb = if !has_track {
            MediaPlayback::Stopped
        } else if is_playing {
            MediaPlayback::Playing {
                progress: Some(MediaPosition(pos)),
            }
        } else {
            MediaPlayback::Paused {
                progress: Some(MediaPosition(pos)),
            }
        };
        let _ = self.controls.set_playback(pb);
    }
}
