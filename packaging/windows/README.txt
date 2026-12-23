cTrader Copier (portable)
=========================

Run "cTrader Copier.exe". Nothing is installed.

First start
- If Windows shows "Windows protected your PC", click "More info" -> "Run anyway".
  To avoid it, right-click the downloaded zip -> Properties -> tick "Unblock" ->
  OK before extracting. The app is not code-signed.
- If Windows says "Smart App Control blocked an app that may be unsafe", there
  is no "Run anyway": Smart App Control (Windows 11) blocks all unsigned apps.
  Either turn it off (Windows Security -> App & browser control -> Smart App
  Control settings -> Off; on Windows 11 with the 2026 updates you can turn it
  back on later there), or run the Linux build under WSL instead.
- Requires Microsoft Edge WebView2 (built into Windows 11; Windows 10 normally
  has it). If the app doesn't open, install the WebView2 Runtime from Microsoft.

Where your settings are stored
- By default in %APPDATA%\ctrader-copier\data, so they stay when you replace
  this folder with a newer version.
- The sign-in and client secret are in the Windows Credential Manager.
- Portable mode: create a folder named "data" next to "cTrader Copier.exe" and
  everything (sign-in, settings, activity log) is stored there instead.

Safety
- The copier always starts in dry run (nothing is sent to follower accounts).
  Live copying needs "Go live" and a confirmation, per copy set.

Updates
- New versions are installed in the background once a day and used from the next
  start. Turn this off under Settings -> About & updates. The app needs write
  access to its own folder for this.
