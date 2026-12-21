//! cTrader Copier desktop app (Tauri 2).

mod commands;
pub mod monitor;
pub mod service;
mod tray_host;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use copier_core::engine::EngineSnapshot;
use service::{ActivityEntry, CopierService, CopierStatus, Sink};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};

/// Whether closing the window hides it to the tray (copier keeps running)
/// instead of quitting. Set from the UI preference.
pub struct CloseToTray(pub AtomicBool);

/// Whether the tray icon was created.
struct TrayBuilt(AtomicBool);

/// True when a tray icon is actually visible, so a hidden window can be
/// brought back from it. Checked each time (a panel may start later).
pub fn tray_usable(app: &AppHandle) -> bool {
    app.try_state::<TrayBuilt>().is_some_and(|t| t.0.load(Ordering::Relaxed)) && tray_host::present()
}

fn show_main_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Show cTrader Copier", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("cTrader Copier")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
            "quit" => {
                if let Some(svc) = app.try_state::<CopierService>() {
                    svc.stop();
                }
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

/// Event names the frontend listens to.
pub mod events {
    pub const ACTIVITY: &str = "copier:activity";
    pub const SNAPSHOT: &str = "copier:snapshot";
    pub const STATUS: &str = "copier:status";
    pub const ACCOUNTS: &str = "copier:accounts";
}

struct TauriSink(AppHandle);

impl Sink for TauriSink {
    fn activity(&self, entry: &ActivityEntry) {
        let _ = self.0.emit(events::ACTIVITY, entry);
    }
    fn snapshot(&self, snapshot: &EngineSnapshot) {
        let _ = self.0.emit(events::SNAPSHOT, snapshot);
    }
    fn status(&self, status: &CopierStatus) {
        let _ = self.0.emit(events::STATUS, status);
    }
    fn accounts(&self, live: &[monitor::AccountLive]) {
        let _ = self.0.emit(events::ACCOUNTS, live);
    }
}

pub fn run() {
    copier_core::init_crypto();
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None))
        .manage(CloseToTray(AtomicBool::new(true)))
        .manage(TrayBuilt(AtomicBool::new(false)))
        .setup(|app| {
            let data_dir = copier_core::config::data_dir()?;
            app.manage(CopierService::new(data_dir, Arc::new(TauriSink(app.handle().clone()))));
            // No tray (missing appindicator library): run without it.
            match build_tray(app) {
                Ok(()) => app.state::<TrayBuilt>().0.store(true, Ordering::Relaxed),
                Err(e) => eprintln!("tray icon unavailable: {e}"),
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Without a visible tray (e.g. WSLg), closing the window quits.
            if let WindowEvent::CloseRequested { api, .. } = event
                && window.state::<CloseToTray>().0.load(Ordering::Relaxed)
                && tray_usable(window.app_handle())
            {
                // Keep the copier running in the tray; quit from the tray menu.
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::overview,
            commands::credentials,
            commands::save_credentials,
            commands::sign_in,
            commands::submit_sign_in_url,
            commands::cancel_sign_in,
            commands::sign_out,
            commands::accounts,
            commands::settings,
            commands::save_settings,
            commands::start_copier,
            commands::stop_copier,
            commands::panic_copier,
            commands::set_close_to_tray,
            commands::tray_available,
            commands::history,
            commands::app_version,
            commands::check_for_update,
            commands::status,
            commands::snapshot,
            commands::activity,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the cTrader Copier app");
}
