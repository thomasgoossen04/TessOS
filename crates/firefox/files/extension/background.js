// Applies the theme that `tess-firefox` sends at the start and whenever the desktop's changes. A
// theme the owner chose in Firefox wins.

const DEFAULT_THEME = "default-theme@mozilla.org";
let theme = null;
let failures = 0;

async function apply() {
  const addons = await browser.management.getAll();
  const own = addons.some(a => a.type === "theme" && a.enabled && a.id !== DEFAULT_THEME);
  if (theme && !own) {
    await browser.theme.update(theme);
  } else {
    await browser.theme.reset();
  }
}

function connect() {
  const port = browser.runtime.connectNative("tessos_theme");
  port.onMessage.addListener(message => {
    failures = 0;
    theme = message.theme;
    apply();
  });
  port.onDisconnect.addListener(() => {
    failures += 1;
    if (failures < 5) {
      setTimeout(connect, 2000 * failures);
    }
  });
}

for (const event of ["onEnabled", "onDisabled", "onInstalled", "onUninstalled"]) {
  browser.management[event].addListener(addon => {
    if (addon.type === "theme") {
      apply();
    }
  });
}
connect();
