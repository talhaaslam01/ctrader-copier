cTrader Copier (portable, Linux x64)
====================================

Run ./ctrader-copier — nothing is installed.

Requirements (runtime libraries)
- Fedora:  sudo dnf install webkit2gtk4.1 libappindicator-gtk3
- Ubuntu/Debian:  sudo apt install libwebkit2gtk-4.1-0 libayatana-appindicator3-1
  (the tray icon is optional; the app runs without it)

WSL (Windows Subsystem for Linux)
- Works with WSLg (Windows 11, or Windows 10 with WSLg): the window opens on
  the Windows desktop, rendered on the GPU. If the window stays blank, start
  it with CPU rendering instead:  WEBKIT_DISABLE_DMABUF_RENDERER=1 ./ctrader-copier
- WSLg has no system tray, so closing the window quits the app (the "keep
  running in the tray" setting only applies where a tray icon is shown).

Where your settings are stored
- By default in ~/.local/share/ctrader-copier, so they stay when you replace
  this folder with a newer version.
- Portable mode: create a folder named "data" next to ctrader-copier and
  everything (sign-in, settings, activity log) is stored there instead.
- The CLI and environment variables (CTRADER_CLIENT_ID etc.) take priority
  over credentials saved in the app.

Safety
- The copier always starts in dry run (nothing is sent to follower accounts).
  Live copying needs "Go live" and a confirmation, per copy set.

Updates
- New versions are installed in the background once a day and used from the next
  start. Turn this off under Settings -> About & updates. The app needs write
  access to its own folder for this.
