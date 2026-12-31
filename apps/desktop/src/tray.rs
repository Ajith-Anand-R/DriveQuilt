//! Optional native system tray helper powered by `tray-icon` (`MIT OR Apache-2.0`).
//!
//! Zero `unsafe` Rust inside `DriveQuilt` (`unsafe_code = "forbid"`).
//! Because `tray_icon::TrayIcon` and `MenuItem` are main-thread UI objects
//! (`!Send`), state lives inside a `thread_local!` accessed exclusively from the
//! UI thread (`main` + `WatcherTick`).

/// Semantic action emitted when the user clicks a tray menu item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrayAction {
    OpenExplorer,
    OpenProtection,
    TogglePause,
    Exit,
}

#[cfg(windows)]
mod platform {
    use std::cell::RefCell;

    use super::TrayAction;
    use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

    struct TrayState {
        _icon: TrayIcon,
        status_item: MenuItem,
        pause_item: MenuItem,
        open_id: MenuId,
        protect_id: MenuId,
        pause_id: MenuId,
        exit_id: MenuId,
    }

    thread_local! {
        static TRAY: RefCell<Option<TrayState>> = const { RefCell::new(None) };
    }

    fn build_tray_icon() -> Option<Icon> {
        const BYTES: &[u8] = include_bytes!("../assets/drivequilt-icon-32.rgba");
        Icon::from_rgba(BYTES.to_vec(), 32, 32).ok()
    }

    /// Initializes the optional Windows notification-area tray icon on the UI thread.
    pub(crate) fn ensure_created() {
        TRAY.with(|cell| {
            let mut slot = cell.borrow_mut();
            if slot.is_some() {
                return;
            }
            let Some(icon) = build_tray_icon() else {
                return;
            };
            let menu = Menu::new();
            let status_item = MenuItem::new("Status: Active", false, None);
            let open_item = MenuItem::new("Open DriveQuilt", true, None);
            let protect_item = MenuItem::new("Open Protection Mode", true, None);
            let pause_item = MenuItem::new("Pause Protection", true, None);
            let exit_item = MenuItem::new("Exit DriveQuilt", true, None);

            let open_id = open_item.id().clone();
            let protect_id = protect_item.id().clone();
            let pause_id = pause_item.id().clone();
            let exit_id = exit_item.id().clone();

            let _ = menu.append(&status_item);
            let _ = menu.append(&PredefinedMenuItem::separator());
            let _ = menu.append(&open_item);
            let _ = menu.append(&protect_item);
            let _ = menu.append(&pause_item);
            let _ = menu.append(&PredefinedMenuItem::separator());
            let _ = menu.append(&exit_item);

            if let Ok(tray) = TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip("DriveQuilt — Storage Protection")
                .with_icon(icon)
                .build()
            {
                *slot = Some(TrayState {
                    _icon: tray,
                    status_item,
                    pause_item,
                    open_id,
                    protect_id,
                    pause_id,
                    exit_id,
                });
            }
        });
    }

    /// Updates the tray menu's live status label and Pause/Resume wording.
    pub(crate) fn update_status(label: &str, paused: bool) {
        TRAY.with(|cell| {
            if let Some(ref st) = *cell.borrow() {
                st.status_item.set_text(label);
                st.pause_item.set_text(if paused {
                    "Resume Protection"
                } else {
                    "Pause Protection"
                });
            }
        });
    }

    /// Non-blocking drain of pending tray menu events.
    pub(crate) fn poll_actions() -> Vec<TrayAction> {
        TRAY.with(|cell| {
            let guard = cell.borrow();
            let Some(ref st) = *guard else {
                return Vec::new();
            };
            let rx = MenuEvent::receiver();
            let mut out = Vec::new();
            while let Ok(ev) = rx.try_recv() {
                if ev.id == st.open_id {
                    out.push(TrayAction::OpenExplorer);
                } else if ev.id == st.protect_id {
                    out.push(TrayAction::OpenProtection);
                } else if ev.id == st.pause_id {
                    out.push(TrayAction::TogglePause);
                } else if ev.id == st.exit_id {
                    out.push(TrayAction::Exit);
                }
            }
            out
        })
    }

    /// Removes the tray icon cleanly on application exit.
    pub(crate) fn destroy() {
        TRAY.with(|cell| {
            *cell.borrow_mut() = None;
        });
    }
}

#[cfg(not(windows))]
mod platform {
    use super::TrayAction;
    pub(crate) fn ensure_created() {}
    pub(crate) fn update_status(_label: &str, _paused: bool) {}
    pub(crate) fn poll_actions() -> Vec<TrayAction> {
        Vec::new()
    }
    pub(crate) fn destroy() {}
}

pub(crate) use platform::{destroy, ensure_created, poll_actions, update_status};
