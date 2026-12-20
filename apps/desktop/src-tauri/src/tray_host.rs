//! Whether a tray icon is actually shown somewhere.
//!
//! On Linux the tray library loads even when nothing displays tray icons
//! (WSLg, GNOME without the AppIndicator extension). Hiding the window there
//! would leave the app running with no way to bring it back, so the app only
//! hides to the tray when a StatusNotifier host (a panel) is present.

#[cfg(target_os = "linux")]
pub fn present() -> bool {
    use gio::glib::{self, prelude::*};

    const WATCHER: &str = "org.kde.StatusNotifierWatcher";
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>) else {
        return false;
    };
    let call = |dest: &str, path: &str, iface: &str, method: &str, args: glib::Variant| {
        bus.call_sync(Some(dest), path, iface, method, Some(&args), None, gio::DBusCallFlags::NONE, 1000, None::<&gio::Cancellable>)
    };

    let has_watcher = call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "NameHasOwner", (WATCHER,).to_variant())
        .ok()
        .and_then(|v| v.get::<(bool,)>())
        .is_some_and(|(owned,)| owned);
    if !has_watcher {
        return false;
    }
    // A watcher with no registered host shows nothing either; if the property
    // can't be read, trust the watcher.
    call(WATCHER, "/StatusNotifierWatcher", "org.freedesktop.DBus.Properties", "Get", (WATCHER, "IsStatusNotifierHostRegistered").to_variant())
        .ok()
        .and_then(|v| v.get::<(glib::Variant,)>())
        .and_then(|(inner,)| inner.get::<bool>())
        .unwrap_or(true)
}

/// Windows and macOS always show tray icons.
#[cfg(not(target_os = "linux"))]
pub fn present() -> bool {
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn check_returns_without_hanging() {
        // The answer depends on the desktop (false in CI and under WSLg); it
        // must just come back promptly, even without a session bus.
        let started = std::time::Instant::now();
        println!("tray host present: {}", super::present());
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "needs a session bus; briefly owns the StatusNotifierWatcher name like a panel would"]
    fn detects_a_status_notifier_watcher() {
        use gio::glib::prelude::*;
        let none = None::<&gio::Cancellable>;
        let addr = gio::dbus_address_get_for_bus_sync(gio::BusType::Session, none).unwrap();
        let flags = gio::DBusConnectionFlags::AUTHENTICATION_CLIENT | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION;
        let panel = gio::DBusConnection::for_address_sync(&addr, flags, None, none).unwrap();
        println!("before: tray host present = {}", super::present());
        panel
            .call_sync(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "RequestName",
                Some(&("org.kde.StatusNotifierWatcher", 4u32).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                1000,
                none,
            )
            .unwrap();
        assert!(super::present(), "a watcher on the bus counts as a tray host");
        panel.close_sync(none).unwrap();
    }
}
