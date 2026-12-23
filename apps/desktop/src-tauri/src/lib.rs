//! cTrader Copier desktop app (Tauri 2).

mod commands;
pub mod monitor;
pub mod service;
mod tray;
mod tray_host;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use service::{ActivityEntry, CopierService, CopierStatus, Sink};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};

/// Whether closing the window hides it to the tray (copier keeps running)
/// instead of quitting. Set from the UI preference.
pub struct CloseToTray(pub AtomicBool);

/// Whether the tray icon was created.
pub struct TrayBuilt(AtomicBool);

/// True when a tray icon is actually visible, so a hidden window can be
/// brought back from it. Checked each time (a panel may start later).
pub fn tray_usable(app: &AppHandle) -> bool {
    app.try_state::<TrayBuilt>().is_some_and(|t| t.0.load(Ordering::Relaxed)) && tray_host::present()
}

/// Shows the main window (from the tray, a second launch, or once the UI is
/// ready). The UI plays its opening animation when the window was hidden.
pub fn show_main_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        if !w.is_visible().unwrap_or(true) {
            let _ = app.emit(events::WINDOW_SHOWN, ());
        }
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Whether the main window was shown for the first time.
pub struct Revealed(AtomicBool);

/// Shows the window once at start-up. It starts hidden, because an empty web
/// view is a dark rectangle until the UI has loaded.
pub fn reveal(app: &AppHandle) {
    if !app.state::<Revealed>().0.swap(true, Ordering::Relaxed) {
        show_main_window(app);
    }
}

/// If the UI never reports that it is ready, show the window anyway.
const REVEAL_TIMEOUT: Duration = Duration::from_secs(8);

/// Event names the frontend listens to.
pub mod events {
    pub const ACTIVITY: &str = "copier:activity";
    pub const SNAPSHOT: &str = "copier:snapshot";
    pub const STATUS: &str = "copier:status";
    pub const ACCOUNTS: &str = "copier:accounts";
    /// "Go live…" in the tray menu, with the set's master login.
    pub const GO_LIVE: &str = "copier:go-live";
    /// The window is about to be shown after being hidden.
    pub const WINDOW_SHOWN: &str = "app:window-shown";
}

struct TauriSink(AppHandle);

impl Sink for TauriSink {
    fn activity(&self, entry: &ActivityEntry) {
        let _ = self.0.emit(events::ACTIVITY, entry);
    }
    fn snapshot(&self, snapshot: &service::SetSnapshot) {
        let _ = self.0.emit(events::SNAPSHOT, snapshot);
    }
    fn status(&self, status: &CopierStatus) {
        let _ = self.0.emit(events::STATUS, status);
        tray::refresh(&self.0);
    }
    fn accounts(&self, live: &[monitor::AccountLive]) {
        let _ = self.0.emit(events::ACCOUNTS, live);
    }
}

pub fn run() {
    copier_core::init_crypto();
    tauri::Builder::default()
        // First, so a second launch does nothing but show the running app.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main_window(app)))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None))
        .manage(CloseToTray(AtomicBool::new(true)))
        .manage(TrayBuilt(AtomicBool::new(false)))
        .manage(Revealed(AtomicBool::new(false)))
        .setup(|app| {
            service::clean_up_after_update();
            let data_dir = copier_core::config::data_dir()?;
            app.manage(CopierService::new(data_dir, Arc::new(TauriSink(app.handle().clone()))));
            // No tray (missing appindicator library): run without it.
            match tray::build(app.handle()) {
                Ok(()) => app.state::<TrayBuilt>().0.store(true, Ordering::Relaxed),
                Err(e) => eprintln!("tray icon unavailable: {e}"),
            }
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(REVEAL_TIMEOUT);
                reveal(&handle);
            });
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
            commands::install_update,
            commands::restart_app,
            commands::ui_ready,
            commands::status,
            commands::snapshot,
            commands::activity,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the cTrader Copier app");
}
