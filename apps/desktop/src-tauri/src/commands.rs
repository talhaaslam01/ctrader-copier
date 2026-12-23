//! Tauri commands: thin wrappers around [`CopierService`].

use copier_core::engine::settings::CopierSettings;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use crate::service::{AccountSummary, ActivityEntry, CopierService, CopierStatus, CredentialsInfo, CredentialsInput, Overview, UpdateStatus};

type Res<T> = Result<T, String>;

#[tauri::command]
pub fn overview(svc: State<'_, CopierService>) -> Overview {
    svc.overview()
}

#[tauri::command]
pub fn credentials(svc: State<'_, CopierService>) -> CredentialsInfo {
    svc.credentials_info()
}

#[tauri::command]
pub fn save_credentials(app: AppHandle, svc: State<'_, CopierService>, input: CredentialsInput) -> Res<()> {
    svc.save_credentials(input)?;
    crate::tray::refresh(&app);
    Ok(())
}

#[tauri::command]
pub async fn sign_in(app: AppHandle, svc: State<'_, CopierService>) -> Res<usize> {
    let svc = svc.inner().clone();
    let accounts = svc.sign_in(|url| app.opener().open_url(url, None::<&str>).map_err(|e| format!("could not open the browser: {e}"))).await?;
    crate::tray::refresh(&app);
    Ok(accounts)
}

#[tauri::command]
pub fn submit_sign_in_url(svc: State<'_, CopierService>, url: String) -> Res<()> {
    svc.submit_sign_in_url(url)
}

#[tauri::command]
pub fn cancel_sign_in(svc: State<'_, CopierService>) {
    svc.cancel_sign_in();
}

#[tauri::command]
pub fn sign_out(app: AppHandle, svc: State<'_, CopierService>) -> Res<()> {
    svc.sign_out()?;
    crate::tray::refresh(&app);
    Ok(())
}

#[tauri::command]
pub async fn accounts(svc: State<'_, CopierService>) -> Res<Vec<AccountSummary>> {
    svc.inner().clone().accounts().await
}

#[tauri::command]
pub fn settings(svc: State<'_, CopierService>) -> Res<Option<CopierSettings>> {
    svc.settings()
}

#[tauri::command]
pub fn save_settings(app: AppHandle, svc: State<'_, CopierService>, settings: CopierSettings) -> Res<()> {
    svc.save_settings(settings)?;
    crate::tray::refresh(&app); // set names
    Ok(())
}

/// Starts one copy set (by its master's login), in dry run unless `live`.
#[tauri::command]
pub async fn start_copier(svc: State<'_, CopierService>, master: i64, live: bool) -> Res<CopierStatus> {
    svc.inner().clone().start(master, live).await
}

#[tauri::command]
pub fn app_version() -> &'static str {
    crate::service::app_version()
}

#[tauri::command]
pub async fn check_for_update(svc: State<'_, CopierService>) -> Res<UpdateStatus> {
    svc.inner().clone().check_for_update().await
}

/// Downloads, verifies and installs the release found by the last check. It
/// is used from the next start; nothing is interrupted.
#[tauri::command]
pub async fn install_update(svc: State<'_, CopierService>) -> Res<UpdateStatus> {
    svc.inner().clone().install_update().await
}

/// Restarts into an installed update. Refused while a copy set runs.
#[tauri::command]
pub fn restart_app(app: AppHandle, svc: State<'_, CopierService>) -> Res<()> {
    if svc.any_running() {
        return Err("stop the copier before restarting".into());
    }
    app.request_restart();
    Ok(())
}

/// The UI has rendered: the window can be shown.
#[tauri::command]
pub fn ui_ready(app: AppHandle) {
    crate::reveal(&app);
}

/// Whether closing the window keeps the app running in the tray.
#[tauri::command]
pub fn set_close_to_tray(state: State<'_, crate::CloseToTray>, enabled: bool) {
    state.0.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

/// Closed trades and P/L from cTrader, with copy details, for the History page.
#[tauri::command]
pub async fn history(svc: State<'_, CopierService>, query: copier_core::trades::TradeHistoryQuery) -> Res<copier_core::trades::TradeHistory> {
    svc.trade_history(query).await
}

/// Whether a tray icon is visible (false e.g. under WSLg), so closing the
/// window can keep the app running.
#[tauri::command]
pub fn tray_available(app: tauri::AppHandle) -> bool {
    crate::tray_usable(&app)
}

/// Closes all copies, cancels pending copies and pauses copying.
#[tauri::command]
pub fn panic_copier(svc: State<'_, CopierService>, master: i64) -> Res<()> {
    svc.panic(master)
}

#[tauri::command]
pub fn stop_copier(svc: State<'_, CopierService>, master: i64) -> CopierStatus {
    svc.stop(master)
}

#[tauri::command]
pub fn status(svc: State<'_, CopierService>) -> Vec<CopierStatus> {
    svc.statuses()
}

#[tauri::command]
pub fn snapshot(svc: State<'_, CopierService>) -> Vec<crate::service::SetSnapshot> {
    svc.snapshots()
}

#[tauri::command]
pub fn activity(svc: State<'_, CopierService>) -> Vec<ActivityEntry> {
    svc.activity()
}
