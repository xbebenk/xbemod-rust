//! Windows/desktop system tray integration using `tray-icon`.

use eframe::egui;
use std::sync::{Arc, Mutex};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ShowWindow,
    HideWindow,
    ExitApp,
}

#[cfg(windows)]
mod win32 {
    const SW_HIDE: i32 = 0;
    const SW_SHOW: i32 = 5;
    const SW_RESTORE: i32 = 9;
    const WM_CLOSE: u32 = 0x0010;

    #[link(name = "user32")]
    extern "system" {
        fn ShowWindow(hwnd: isize, n_cmd_show: i32) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
        fn IsIconic(hwnd: isize) -> i32;
        fn PostMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
    }

    pub fn restore_hwnd(hwnd: isize) {
        if hwnd != 0 {
            unsafe {
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                } else {
                    ShowWindow(hwnd, SW_SHOW);
                }
                SetForegroundWindow(hwnd);
            }
        }
    }

    pub fn hide_hwnd(hwnd: isize) {
        if hwnd != 0 {
            unsafe {
                ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    pub fn close_hwnd(hwnd: isize) {
        if hwnd != 0 {
            unsafe {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
        }
    }
}

#[cfg(not(windows))]
mod win32 {
    pub fn restore_hwnd(_hwnd: isize) {}
    pub fn hide_hwnd(_hwnd: isize) {}
    pub fn close_hwnd(_hwnd: isize) {}
}

pub struct TrayController {
    _tray: TrayIcon,
    hwnd: Option<isize>,
    queue: Arc<Mutex<Vec<TrayAction>>>,
}

impl TrayController {
    pub fn try_new(ctx: egui::Context, hwnd: Option<isize>) -> Option<Self> {
        let dyn_img = image::load_from_memory(crate::APP_ICON_PNG).ok()?;
        let rgba = dyn_img.into_rgba8();
        let (w, h) = rgba.dimensions();
        let icon = Icon::from_rgba(rgba.into_raw(), w, h).ok()?;

        let menu = Menu::new();
        let show_item = MenuItem::new(xbemod_common::tr("tray.show"), true, None);
        let hide_item = MenuItem::new(xbemod_common::tr("tray.hide"), true, None);
        let sep = PredefinedMenuItem::separator();
        let exit_item = MenuItem::new(xbemod_common::tr("tray.exit"), true, None);
        let _ = menu.append_items(&[&show_item, &hide_item, &sep, &exit_item]);

        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip(xbemod_common::tr("tray.tooltip"))
            .with_icon(icon)
            .build()
            .ok()?;

        let queue: Arc<Mutex<Vec<TrayAction>>> = Arc::new(Mutex::new(Vec::new()));
        let raw_hwnd = hwnd.unwrap_or(0);

        let q_tray = Arc::clone(&queue);
        let ctx_tray = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            let trigger = matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            );
            if trigger {
                win32::restore_hwnd(raw_hwnd);
                if let Ok(mut q) = q_tray.lock() {
                    q.push(TrayAction::ShowWindow);
                }
                ctx_tray.request_repaint();
            }
        }));

        let q_menu = Arc::clone(&queue);
        let ctx_menu = ctx;
        let show_id = show_item.id().clone();
        let hide_id = hide_item.id().clone();
        let exit_id = exit_item.id().clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if event.id == show_id {
                win32::restore_hwnd(raw_hwnd);
                if let Ok(mut q) = q_menu.lock() {
                    q.push(TrayAction::ShowWindow);
                }
                ctx_menu.request_repaint();
            } else if event.id == hide_id {
                win32::hide_hwnd(raw_hwnd);
                if let Ok(mut q) = q_menu.lock() {
                    q.push(TrayAction::HideWindow);
                }
                ctx_menu.request_repaint();
            } else if event.id == exit_id {
                if let Ok(mut q) = q_menu.lock() {
                    q.push(TrayAction::ExitApp);
                }
                win32::restore_hwnd(raw_hwnd);
                win32::close_hwnd(raw_hwnd);
                ctx_menu.request_repaint();
            }
        })));

        Some(Self {
            _tray: tray,
            hwnd,
            queue,
        })
    }

    pub fn hide_window(&self) {
        if let Some(h) = self.hwnd {
            win32::hide_hwnd(h);
        }
    }

    pub fn restore_window(&self) {
        if let Some(h) = self.hwnd {
            win32::restore_hwnd(h);
        }
    }

    pub fn poll(&self) -> Vec<TrayAction> {
        let Ok(mut q) = self.queue.lock() else {
            return Vec::new();
        };
        std::mem::take(&mut *q)
    }
}