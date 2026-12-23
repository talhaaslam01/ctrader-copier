//! The tray icon: shows whether copying is on, and starts or stops copy sets.
//!
//! [`TrayView`] is the pure part (what to show for which state); the rest
//! turns it into a Tauri tray icon and menu.

use std::sync::atomic::Ordering;

use copier_core::engine::Mode;
use copier_core::engine::settings::CopierSettings;
use tauri::image::Image;
use tauri::menu::{IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry};
use tauri_plugin_notification::NotificationExt;

use crate::service::{CopierService, CopierStatus, RunState};

const TRAY_ID: &str = "main";

/// Dot on the icon: green = live, amber = dry run (same colors as the app).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Indicator {
    Off,
    DryRun,
    Live,
}

impl Indicator {
    fn color(self) -> Option<[u8; 3]> {
        match self {
            Indicator::Off => None,
            Indicator::DryRun => Some([0xff, 0xc5, 0x3d]),
            Indicator::Live => Some([0x46, 0xc7, 0x5e]),
        }
    }
}

/// What a menu entry does. The menu item's id is its text form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Show,
    Quit,
    StartDryRun(i64),
    /// Opens the app's confirmation; the tray never starts live copying itself.
    GoLive(i64),
    Stop(i64),
    StopAll,
}

impl TrayAction {
    fn id(self) -> String {
        match self {
            TrayAction::Show => "show".into(),
            TrayAction::Quit => "quit".into(),
            TrayAction::StopAll => "stop-all".into(),
            TrayAction::StartDryRun(m) => format!("dry-run:{m}"),
            TrayAction::GoLive(m) => format!("go-live:{m}"),
            TrayAction::Stop(m) => format!("stop:{m}"),
        }
    }

    fn parse(id: &str) -> Option<Self> {
        match id {
            "show" => return Some(TrayAction::Show),
            "quit" => return Some(TrayAction::Quit),
            "stop-all" => return Some(TrayAction::StopAll),
            _ => {}
        }
        let (kind, master) = id.split_once(':')?;
        let master = master.parse().ok()?;
        match kind {
            "dry-run" => Some(TrayAction::StartDryRun(master)),
            "go-live" => Some(TrayAction::GoLive(master)),
            "stop" => Some(TrayAction::Stop(master)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    /// `None`: shown greyed out.
    pub action: Option<TrayAction>,
}

fn item(label: impl Into<String>, action: TrayAction) -> Item {
    Item { label: label.into(), action: Some(action) }
}

/// One copy set in the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetMenu {
    pub label: String,
    pub items: Vec<Item>,
}

/// Everything the tray shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayView {
    pub indicator: Indicator,
    /// "Live", "Dry run · 2 sets", "Stopped"…
    pub summary: String,
    pub sets: Vec<SetMenu>,
    pub stop_all: bool,
}

impl TrayView {
    /// `ready`: signed in with credentials, so sets can be started.
    pub fn new(statuses: &[CopierStatus], settings: Option<&CopierSettings>, ready: bool) -> Self {
        let running = |mode: Mode| statuses.iter().filter(|s| s.state == RunState::Running && s.mode == Some(mode)).count();
        let (live, dry) = (running(Mode::Live), running(Mode::DryRun));
        let indicator = if live > 0 {
            Indicator::Live
        } else if dry > 0 {
            Indicator::DryRun
        } else {
            Indicator::Off
        };
        let sets_text = |n: usize| if n > 1 { format!(" · {n} sets") } else { String::new() };
        let summary = match (live, dry) {
            (0, 0) if statuses.iter().any(|s| s.state != RunState::Stopped) => "Working…".into(),
            (0, 0) => "Stopped".into(),
            (l, 0) => format!("Live{}", sets_text(l)),
            (0, d) => format!("Dry run{}", sets_text(d)),
            (l, d) => format!("{l} live, {d} in dry run"),
        };
        let sets = statuses
            .iter()
            .map(|s| {
                let state = match (s.state, s.mode) {
                    (RunState::Stopped, _) => "stopped",
                    (RunState::Starting, _) => "starting…",
                    (RunState::Stopping, _) => "stopping…",
                    (RunState::Running, Some(Mode::Live)) => "live",
                    (RunState::Running, _) => "dry run",
                };
                let items = match s.state {
                    RunState::Stopped if ready => vec![item("Start dry run", TrayAction::StartDryRun(s.master)), item("Go live…", TrayAction::GoLive(s.master))],
                    RunState::Stopped => vec![Item { label: "Sign in to start".into(), action: None }],
                    RunState::Starting | RunState::Running => vec![item("Stop", TrayAction::Stop(s.master))],
                    RunState::Stopping => vec![Item { label: "Stopping…".into(), action: None }],
                };
                SetMenu { label: format!("{} ({state})", set_name(settings, s.master)), items }
            })
            .collect();
        let stop_all = statuses.iter().filter(|s| matches!(s.state, RunState::Starting | RunState::Running)).count() > 1;
        Self { indicator, summary, sets, stop_all }
    }

    fn tooltip(&self) -> String {
        format!("cTrader Copier: {}", self.summary)
    }
}

/// The set's name, else its master's name, else the master's login.
fn set_name(settings: Option<&CopierSettings>, master: i64) -> String {
    let named = |s: Option<&String>| s.map(|n| n.trim()).filter(|n| !n.is_empty()).map(str::to_owned);
    settings
        .and_then(|s| named(s.set(master).and_then(|set| set.name.as_ref())).or_else(|| named(s.names.get(&master.to_string()))))
        .unwrap_or_else(|| master.to_string())
}

/// Draws a dot with a transparent ring in the bottom-right corner.
fn with_dot(rgba: &[u8], width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
    let mut out = rgba.to_vec();
    let size = width.min(height) as f32;
    let radius = size * 0.24;
    let ring = radius + size * 0.07;
    let (cx, cy) = (width as f32 - radius, height as f32 - radius);
    for (i, px) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i as u32 % width) as f32 + 0.5, (i as u32 / width) as f32 + 0.5);
        let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
        // Share of the pixel covered by a circle (one-pixel soft edge).
        let cover = |r: f32| (r - d + 0.5).clamp(0.0, 1.0);
        let dot = cover(radius);
        let kept = px[3] as f32 / 255.0 * (1.0 - cover(ring));
        let alpha = dot + kept * (1.0 - dot);
        if alpha > 0.0 {
            for (c, target) in px.iter_mut().zip(color) {
                *c = ((target as f32 * dot + *c as f32 * kept * (1.0 - dot)) / alpha).round() as u8;
            }
        }
        px[3] = (alpha * 255.0).round() as u8;
    }
    out
}

fn icon(app: &AppHandle, indicator: Indicator) -> Option<Image<'static>> {
    let base = app.default_window_icon()?;
    let (w, h) = (base.width(), base.height());
    let rgba = match indicator.color() {
        Some(color) => with_dot(base.rgba(), w, h, color),
        None => base.rgba().to_vec(),
    };
    Some(Image::new_owned(rgba, w, h))
}

fn menu(app: &AppHandle, view: &TrayView) -> tauri::Result<Menu<Wry>> {
    let entry = |i: &Item| match i.action {
        Some(action) => MenuItem::with_id(app, action.id(), &i.label, true, None::<&str>),
        None => MenuItem::new(app, &i.label, false, None::<&str>),
    };
    let menu = Menu::new(app)?;
    if let [set] = view.sets.as_slice() {
        // A single set needs no submenu.
        menu.append(&MenuItem::new(app, &set.label, false, None::<&str>)?)?;
        for i in &set.items {
            menu.append(&entry(i)?)?;
        }
    } else {
        menu.append(&MenuItem::new(app, &view.summary, false, None::<&str>)?)?;
        for set in &view.sets {
            let items = set.items.iter().map(entry).collect::<tauri::Result<Vec<_>>>()?;
            let refs: Vec<&dyn IsMenuItem<Wry>> = items.iter().map(|i| i as &dyn IsMenuItem<Wry>).collect();
            menu.append(&Submenu::with_items(app, &set.label, true, &refs)?)?;
        }
    }
    if view.stop_all {
        menu.append(&entry(&item("Stop all", TrayAction::StopAll))?)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&entry(&item("Show cTrader Copier", TrayAction::Show))?)?;
    menu.append(&entry(&item("Quit", TrayAction::Quit))?)?;
    Ok(menu)
}

fn current_view(app: &AppHandle) -> Option<TrayView> {
    let svc = app.try_state::<CopierService>()?;
    let overview = svc.overview();
    let ready = overview.signed_in && overview.credentials.source != crate::service::CredentialsSource::None;
    Some(TrayView::new(&overview.statuses, overview.settings.as_ref(), ready))
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let view = current_view(app).unwrap_or_else(|| TrayView::new(&[], None, false));
    let mut tray = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip(view.tooltip())
        .menu(&menu(app, &view)?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            if let Some(action) = TrayAction::parse(event.id.as_ref()) {
                run(app, action);
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                crate::show_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = icon(app, view.indicator) {
        tray = tray.icon(icon);
    }
    tray.build(app)?;
    Ok(())
}

/// Updates the icon, tooltip and menu after a state or settings change.
/// Callable from any thread.
pub fn refresh(app: &AppHandle) {
    if !app.try_state::<crate::TrayBuilt>().is_some_and(|t| t.0.load(Ordering::Relaxed)) {
        return;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let (Some(tray), Some(view)) = (handle.tray_by_id(TRAY_ID), current_view(&handle)) else { return };
        let result = tray
            .set_icon(icon(&handle, view.indicator))
            .and_then(|()| tray.set_tooltip(Some(view.tooltip())))
            .and_then(|()| tray.set_menu(Some(menu(&handle, &view)?)));
        if let Err(e) = result {
            eprintln!("could not update the tray icon: {e}");
        }
    });
}

fn run(app: &AppHandle, action: TrayAction) {
    let Some(svc) = app.try_state::<CopierService>().map(|s| s.inner().clone()) else { return };
    match action {
        TrayAction::Show => crate::show_main_window(app),
        TrayAction::Quit => {
            svc.stop_all();
            app.exit(0);
        }
        TrayAction::Stop(master) => {
            svc.stop(master);
        }
        TrayAction::StopAll => svc.stop_all(),
        TrayAction::GoLive(master) => {
            crate::show_main_window(app);
            let _ = app.emit(crate::events::GO_LIVE, master);
        }
        TrayAction::StartDryRun(master) => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = svc.start(master, false).await {
                    // The window may be hidden, so say it on the desktop.
                    let _ = app.notification().builder().title("Could not start the copier").body(e).show();
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use copier_core::engine::settings::{CopySet, FollowerSettings};

    fn status(master: i64, state: RunState, mode: Option<Mode>) -> CopierStatus {
        CopierStatus { master, state, mode, error: None, started_at_ms: None, seq: 0 }
    }

    fn actions(view: &TrayView) -> Vec<Vec<Option<TrayAction>>> {
        view.sets.iter().map(|s| s.items.iter().map(|i| i.action).collect()).collect()
    }

    #[test]
    fn offers_start_when_stopped_and_stop_when_running() {
        const A: i64 = 5_100_001;
        const B: i64 = 6_100_001;
        let mut settings = CopierSettings::single(A, vec![FollowerSettings::new(5_100_002)]);
        settings.names.insert(A.to_string(), "Main account".into());
        settings.sets.push(CopySet { name: Some("Swing".into()), ..CopySet::new(B, vec![FollowerSettings::new(6_100_002)]) });

        let view = TrayView::new(&[status(A, RunState::Stopped, None), status(B, RunState::Stopped, None)], Some(&settings), true);
        assert_eq!((view.indicator, view.summary.as_str(), view.stop_all), (Indicator::Off, "Stopped", false));
        assert_eq!(view.sets.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["Main account (stopped)", "Swing (stopped)"]);
        assert_eq!(actions(&view)[0], [Some(TrayAction::StartDryRun(A)), Some(TrayAction::GoLive(A))]);

        let view = TrayView::new(&[status(A, RunState::Running, Some(Mode::DryRun)), status(B, RunState::Stopping, Some(Mode::Live))], Some(&settings), true);
        assert_eq!((view.indicator, view.summary.as_str(), view.stop_all), (Indicator::DryRun, "Dry run", false));
        assert_eq!(actions(&view), [vec![Some(TrayAction::Stop(A))], vec![None]]);

        // Live wins the icon.
        let view = TrayView::new(&[status(A, RunState::Running, Some(Mode::DryRun)), status(B, RunState::Running, Some(Mode::Live))], Some(&settings), true);
        assert_eq!((view.indicator, view.stop_all), (Indicator::Live, true));
        assert_eq!(view.tooltip(), "cTrader Copier: 1 live, 1 in dry run");
    }

    #[test]
    fn nothing_can_start_before_sign_in() {
        let view = TrayView::new(&[status(7, RunState::Stopped, None)], None, false);
        assert_eq!(view.sets[0].label, "7 (stopped)");
        assert_eq!(actions(&view), [[None]]);
        assert_eq!(TrayView::new(&[status(7, RunState::Starting, Some(Mode::Live))], None, true).summary, "Working…");
    }

    #[test]
    fn action_ids_roundtrip() {
        for a in [TrayAction::Show, TrayAction::Quit, TrayAction::StopAll, TrayAction::StartDryRun(1), TrayAction::GoLive(2), TrayAction::Stop(3)] {
            assert_eq!(TrayAction::parse(&a.id()), Some(a));
        }
        assert_eq!(TrayAction::parse("stop:x"), None);
        assert_eq!(TrayAction::parse("other"), None);
    }

    #[test]
    fn the_dot_sits_in_the_corner_and_leaves_the_rest() {
        let (w, h) = (32, 32);
        let base = [10u8, 20, 30, 255].repeat((w * h) as usize);
        let out = with_dot(&base, w, h, [200, 100, 50]);
        let px = |x: u32, y: u32| &out[((y * w + x) * 4) as usize..][..4];
        assert_eq!(px(0, 0), [10, 20, 30, 255]);
        assert_eq!(px(24, 24), [200, 100, 50, 255], "dot");
        assert_eq!(px(24, 15)[3], 0, "the ring separates the dot from the icon");
        assert_eq!(out.len(), base.len());
    }
}
