// Runs before the app loads: paints the page color of the last-used theme, so
// nothing flashes while the app starts. Same colors as src/colors.ts.
(function () {
  var pages = { dark: '#1f2125', light: '#f9f9fb' };
  var scheme = 'dark';
  try {
    var saved = JSON.parse(window.localStorage.getItem('copier.boot') || 'null');
    if (saved && pages[saved.scheme]) scheme = saved.scheme;
  } catch (e) {
    // first start or storage unavailable: dark default
  }
  var root = document.documentElement;
  root.style.background = pages[scheme];
  root.style.colorScheme = scheme;
  root.setAttribute('data-mantine-color-scheme', scheme);
})();
