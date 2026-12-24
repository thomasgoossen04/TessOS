// Firefox reads userChrome.css and userContent.css, where tess-firefox puts the shapes of the theme.
pref("toolkit.legacyUserProfileCustomizations.stylesheets", true);
// Firefox looks for extensions that packages installed at every start, not only after its own
// updates, and turns them on. 7 leaves out the scope of the whole system, which only root writes to.
pref("extensions.startupScanScopes", 15);
pref("extensions.autoDisableScopes", 7);
