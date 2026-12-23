// Runs before the app loads: paints the last-used theme background at once,
// so the window never flashes white while the app starts.
(function () {
  var bg = '#0b0b0a';
  var scheme = 'dark';
  try {
    var saved = JSON.parse(window.localStorage.getItem('copier.boot') || 'null');
    if (saved && saved.bg) bg = saved.bg;
    if (saved && saved.scheme) scheme = saved.scheme;
  } catch (e) {
    // first start or storage unavailable: dark default
  }
  var root = document.documentElement;
  root.style.background = bg;
  root.style.colorScheme = scheme;
  root.setAttribute('data-mantine-color-scheme', scheme);
})();
