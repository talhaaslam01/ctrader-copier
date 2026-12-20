// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// Under WSL the web view renders on the GPU (WSLg's d3d12 driver), which keeps
// scrolling smooth. If the window stays blank on some machine, start the app
// with WEBKIT_DISABLE_DMABUF_RENDERER=1 to fall back to CPU rendering.
fn main() {
    copier_desktop_lib::run()
}
