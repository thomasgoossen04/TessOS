# g1-uic Example

`g1-uic` is the themeable component layer for `g1-ui`, providing 50+ pure-Rust components, charts, 18 peer
house styles, 25 color schemes, 16 OKLCH seed colors, and the Lucide 1.89.0 icon set. This example is an interactive
desktop documentation and showcase app with live `Preview | Code` tabs, API tables, and a `Ctrl+K`
command palette.

## What it demonstrates

- Switching all 18 peer themes, Light/Dark mode, 16 OKLCH seed colors (+ Original), corner radius,
  and density live from the Theming page or the top bar.
- Dressing any theme in one of 25 hand-picked color schemes (Mono, Catppuccin, Gruvbox, Nord, ...) and
  choosing the accent from the scheme's own colors.
- Searching and previewing Lucide icons with custom colors and stroke widths.
- Interactive demos with Rust snippets for buttons, badges, cards, alerts, inputs, `TextArea`,
  tabs, segmented controls, accordions, overlays, tables, trees, timelines, code blocks, Markdown,
  diffs, logs, sparklines, and layout shells.
- A **Charts** page with line, area, bar, mixed, pie, donut, scatter, bubble, histogram, radar,
  heatmap and candlestick charts, tooltips, legends that toggle series, a 20,000-value line, and live
  charts that scroll, some of them 60 by 36 pixels.
- A **Shaders** page showcasing an animated custom GPU shader (`g1::ui::shader` + `g1::gpu::shader!`).
- A **Translation** page switching the language of its text, plurals and component labels between
  English, German and French.
- A **Storage** page demonstrating persistent (`store::local`) and session (`store::session`) key-value storage, plus saved theme preferences.
- A `data_table` of 100,000 rows that sort, resize and select, and a source file in a `code_view`, on
  the Table and Code Block pages.
- Split panes the mouse resizes (`resizable_split`), on the Layouts page.
- A combined in-memory **Mail** showcase preserving selection and reply drafts across theme switches.

The **Flair** showcase puts plain and ornate components side by side and switches backdrops on
for one panel or the whole window.

## Run

```bash
cargo run -p example-uic
```

To run it in a browser, as [docs/ui/web.md](../../docs/ui/web.md) explains:

```bash
rustup target add wasm32-unknown-unknown
cargo xtask web uic
```

To refresh the standalone browser visual reference (`examples/uic/gallery.html`) after editing
`crates/uic/themes.json`:

```bash
cargo run -p example-uic -- --sync-gallery
```

To print a theme's colors as `name=#rrggbb` lines, as a program that themes a desktop would read
them:

```bash
cargo run -p example-uic -- --colors Office dark Teal
cargo run -p example-uic -- --colors Office dark Nord Orange
```

## Documentation

See [docs/uic/index.md](../../docs/uic/index.md).
