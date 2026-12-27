# Firefox theme

`tess-firefox` is a [plugin](../plugins/index.md) that gives Firefox the colors and shapes of the
desktop theme. Firefox stays Arch's own package, so its updates, sync, extensions and protected video
are those of any Firefox.

[Desktop setup](../setup/index.md) chooses it together with Firefox. Later it is on the Plugins page of
[Settings](../settings/index.md) and the [App Store](../store/index.md), or
`tess-plugins install firefox`.

## What follows the theme

| Part | What it gets | When the theme changes |
|------|--------------|------------------------|
| Tabs, toolbars, address bar, menus, sidebar, new tab page | The theme's colors, light or dark | At once |
| The same parts | Corners, borders, shadows and the kind of font | At once |
| Firefox's own pages, such as its settings and add-ons | Colors, corners and font | When Firefox is started again |
| Websites | Light or dark, for those that offer both | At once |

After the plugin is turned on, or in a new profile, shapes need one restart of Firefox. With see-through windows, as
in Glass, the window lets the desktop through behind the tabs and toolbars, by the opacity chosen in Settings, where
Firefox draws its own title bar; pages and menus are opaque.

The owner's choice wins: with any theme other than "System theme" chosen in Firefox, that theme shows
and TessOS stays out of it. Private windows have the desktop's theme too.

## How it works

Three parts work together, all of them things that Firefox offers:

- **An extension**, `theme@tessos.org`, sets the colors through Firefox's theme API. The package
  installs it for the whole system. Arch's Firefox takes such extensions without Mozilla's signature.
- **`tess-firefox`**, which the extension starts through native messaging. It watches
  `~/.config/tessos` and sends the theme when it or the plugin's switch changes. It ends with Firefox.
- **Stylesheets** in each profile's `chrome` folder, for what the theme API has no say in:
  `tessos-chrome.css` and `tessos-content.css`. The owner's `userChrome.css` and `userContent.css`
  import them and keep everything else in them. Turning the plugin off takes them out again.

Firefox reads stylesheets only when it starts. So the one for its windows holds the shapes of every
theme, and the extension names the theme in use in a value that Firefox passes on to its windows, on
which the stylesheet selects. It also has the colors of the current theme, for the moment before the
extension runs.

`/etc/firefox/defaults/pref/tessos-firefox.js` has Firefox read the stylesheets and turn on extensions
that packages installed. These are defaults, which `about:config` can override.

## Limits

The stylesheets use the names that Firefox gives its parts, which Mozilla changes now and then. A
name that is gone leaves that part in Firefox's own shape, and the colors don't depend on them.
Firefox can't use the fonts built into TessOS's apps, so a theme with a monospaced or serif font gets
one that is installed. Only Arch's package is supported, not Flatpaks or browsers made from Firefox.
