use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub enum TrayAction {
    ShowWindow,
    TogglePlay,
    Next,
    Prev,
    ToggleMini,
    Quit,
}

pub struct RampTray {
    _tray: TrayIcon,
    id_show: MenuId,
    id_play: MenuId,
    id_next: MenuId,
    id_prev: MenuId,
    id_mini: MenuId,
    id_quit: MenuId,
}

impl RampTray {
    pub fn new(icon_png_bytes: &[u8]) -> Option<Self> {
        let img = image::load_from_memory(icon_png_bytes).ok()?.to_rgba8();
        let (w, h) = img.dimensions();
        let icon = Icon::from_rgba(img.into_raw(), w, h).ok()?;

        let menu = Menu::new();
        let m_show = MenuItem::new("Buka RAMP", true, None);
        let m_play = MenuItem::new("Putar / Jeda", true, None);
        let m_next = MenuItem::new("Lagu Berikutnya", true, None);
        let m_prev = MenuItem::new("Lagu Sebelumnya", true, None);
        let m_mini = MenuItem::new("Mode Mini Player", true, None);
        let m_quit = MenuItem::new("Keluar", true, None);

        let id_show = m_show.id().clone();
        let id_play = m_play.id().clone();
        let id_next = m_next.id().clone();
        let id_prev = m_prev.id().clone();
        let id_mini = m_mini.id().clone();
        let id_quit = m_quit.id().clone();

        let _ = menu.append(&m_show);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&m_play);
        let _ = menu.append(&m_next);
        let _ = menu.append(&m_prev);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&m_mini);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&m_quit);

        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("RAMP — Rust Audiophile Music Player")
            .with_icon(icon)
            .build()
            .ok()?;

        Some(Self {
            _tray: tray,
            id_show,
            id_play,
            id_next,
            id_prev,
            id_mini,
            id_quit,
        })
    }

    pub fn poll_actions(&self) -> Vec<TrayAction> {
        let mut out = Vec::new();
        while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                ..
            } = ev
            {
                out.push(TrayAction::ShowWindow);
            }
        }
        while let Ok(ev) = MenuEvent::receiver().try_recv() {
            if ev.id == self.id_show {
                out.push(TrayAction::ShowWindow);
            } else if ev.id == self.id_play {
                out.push(TrayAction::TogglePlay);
            } else if ev.id == self.id_next {
                out.push(TrayAction::Next);
            } else if ev.id == self.id_prev {
                out.push(TrayAction::Prev);
            } else if ev.id == self.id_mini {
                out.push(TrayAction::ToggleMini);
            } else if ev.id == self.id_quit {
                out.push(TrayAction::Quit);
            }
        }
        out
    }
}
