// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(target_os = "linux")]
    wsl_rendering_workaround();
    copier_desktop_lib::run()
}

/// Under WSL (WSLg), WebKitGTK's DMA-BUF renderer can leave the window
/// blank; disable it unless the user chose otherwise.
#[cfg(target_os = "linux")]
fn wsl_rendering_workaround() {
    const VAR: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";
    let is_wsl = std::env::var_os("WSL_DISTRO_NAME").is_some()
        || std::fs::read_to_string("/proc/version").is_ok_and(|v| v.to_ascii_lowercase().contains("microsoft"));
    if is_wsl && std::env::var_os(VAR).is_none() {
        // SAFETY: called first thing in main, before any other threads exist.
        unsafe { std::env::set_var(VAR, "1") };
    }
}
