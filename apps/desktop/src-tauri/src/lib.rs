//! cTrader Copier desktop app (Tauri 2).

mod commands;
pub mod service;

use std::sync::Arc;

use copier_core::engine::EngineSnapshot;
use service::{ActivityEntry, CopierService, CopierStatus, Sink};
use tauri::{AppHandle, Emitter, Manager};

/// Event names the frontend listens to.
pub mod events {
    pub const ACTIVITY: &str = "copier:activity";
    pub const SNAPSHOT: &str = "copier:snapshot";
    pub const STATUS: &str = "copier:status";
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
}

pub fn run() {
    copier_core::init_crypto();
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let data_dir = copier_core::config::data_dir()?;
            app.manage(CopierService::new(data_dir, Arc::new(TauriSink(app.handle().clone()))));
            Ok(())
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
            commands::status,
            commands::snapshot,
            commands::activity,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the cTrader Copier app");
}
