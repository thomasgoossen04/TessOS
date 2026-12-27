---
name: g1-uic
description: Themeable UI components on g1-ui - 18 peer themes from themes.json, 25 hand-picked color schemes, 16 OKLCH seed colors, Lucide 1.89.0 vector icons, buttons, inputs, TextArea, navigation, overlays, data displays, data tables, charts, layout shells, widgets, rich text, and the desktop docs app in examples/uic. Use when using g1::uic, changing crates/uic, or editing examples/uic.
---

# g1-uic

User-facing docs live in [docs/uic/index.md](../../../docs/uic/index.md). The
[g1-ui skill](../g1-ui/SKILL.md) covers the underlying element, layout, and input model.

## What's in it

| Area | Key items | File |
|---|---|---|
| Themes | `ThemePreset` (18), `Mode`, `Material`, `Density`, `UicTheme`, `Palette`, `ThemeStyle`, `ThemeDef`, `apply_theme`, `current_theme`, `theme_backdrop`, `ornate`, `presence`, `persistent`, `Motion` | `src/theme.rs`, `src/backdrop.rs` |
| Theme export | `UicTheme::colors`, `ThemeColors` (`named`, resolved roles) | `src/colors.rs` |
| Seed colors | `Seed` (`Original`, 16 named, `Custom`), `apply_seed` | `src/seed.rs` |
| Color schemes | `Scheme` (`from_name`, `colors`, `hues`), `SCHEMES` (25), `SchemeColors`, `Hue`, `apply_scheme`, `UicTheme::with_scheme` | `src/scheme.rs` |
| Tokens | `Variant`, `Tone`, `Size`, `tone_color`, `tone_surface`, `tone_text`, `tone_border`, `size_*` | `src/tokens.rs` |
| Icons | `LucideIcon` (2,507), `UiIcon` (432, `ALL`/`name`), `IconSet` (`Lucide`, `Thin`, `Bold`, `Filled`, `Pixel`, `Phosphor`, `Heroicons`, `Bootstrap`, `Octicons`), `icon`, `icon_muted`, `icon_styled`, `ui_icon`, `ui_icon_muted`, `ui_icon_styled`, `icon_in_set`, `prewarm_icons` | `src/icons.rs`, `src/icon_sets.rs`, `src/pixelarticons.rs`, `src/tabler_filled.rs`, `src/phosphor_fill.rs`, `src/heroicons_solid.rs`, `src/bootstrap_icons.rs`, `src/octicons.rs`, `src/svg_path.rs`, `src/lucide_data.rs`, `assets/*.bin` |
| Typography | `heading`, `lead`, `body_text`, `muted`, `overline`, `inline_code`, `blockquote`, `link_text` | `src/typography.rs` |
| Buttons | `btn`, `btn_*`, `icon_button`, `ui_icon_button`, `kbd` | `src/button.rs` |
| Badges | `badge`, `status_dot`, `avatar` | `src/badge.rs` |
| Cards | `card`, `panel_frame`, `card_header`, `callout`, `stat_card`, `separator` | `src/card.rs` |
| Inputs | `field`, `text_field`, `checkbox`, `switch_toggle`, `slider`, `progress_bar`, `select`, `select_scrolling`, `radio_group`, `number_stepper`, `search_input`, `tag_chip`, `toggle_group` | `src/inputs.rs` |
| TextArea | `TextArea`, `text_area` (multiline soft-wrap editor) | `src/text_area.rs` |
| Navigation | `tabs`, `segmented`, `sidebar_item`, `sidebar_item_icon`, `sidebar_item_ui_icon`, `accordion`, `breadcrumb` | `src/navigation.rs` |
| Overlays | `command_palette`, `menu_item`, `popover_menu`, `drawer`, `tooltip`, `pagination`, `stepper` | `src/overlays.rs` |
| Data | `table_header`, `table_row`, `table_row_height`, `empty_state`, `modal_backdrop`, `dialog_card`, `toast`, `Toasts`, `ToastPosition`, `toast_layer`, `tree_item`, `kv_row`, `kv_text`, `skeleton`, `skeleton_card`, `avatar_group`, `timeline_item`, `banner`, `topbar` | `src/data.rs` |
| Data tables | `data_table`, `DataTable` (the builder), `Column`, `TableState`, `RowSelection`, `table_cell` | `src/table.rs` |
| Charts | `chart`, `pie_chart`, `donut_chart`, `radar_chart`, `heatmap_chart`, `candlestick_chart`, `Chart` (the builder), `Candle` | `src/chart/` |
| Layouts | `app_shell`, `split_pane`, `resizable_split`, `settings_row`, `settings_section`, `status_bar`, `master_detail`, `sidebar_toggle`, `collapsible_sidebar` | `src/layout_shell.rs` |
| Widgets | `color_picker`, `alert_dialog`, `sparkline`, `filter_bar`, `notification_item` | `src/widgets.rs` |
| Rich text | `code_block`, `code_block_highlighted`, `code_view`, `markdown`, `diff_viewer`, `log_viewer` | `src/rich_text.rs` |
| Diffs | `Diff` (`parse`, `file`), `DiffLine`, `DiffKind`, `diff_view` | `src/diff.rs` |
| Translation | `Catalog`, `set_catalog`, `untranslated`, `tr!`, `trn!` (`translate`, `translate_plural`) | `src/i18n.rs` |

## How it's built

- **Single source of truth for themes.** `themes.json` is embedded with `include_str!` and parsed
  once via `nanoserde` into a `OnceLock<Vec<ThemeDef>>`. All 18 themes are peers; keep the same
  component structure across themes and modes.
- **Active theme bridge.** `apply_theme(cx, theme)` stores `UicTheme` in a thread-local and calls
  `cx.set_theme(theme.to_ui_theme())` so built-in `g1-ui` controls match automatically.
  `current_theme()` falls back to `UicTheme::from_ui_theme` when none was set.
- **Seed colors.** `apply_seed` mirrors `examples/uic/gallery.html`'s OKLCH algorithm: match source
  luminance, reduce chroma into sRGB, rotate secondary/syntax hues, keep status colors fixed
  outside `Material::Terminal`, and enforce >= 4.5:1 contrast on 6 fg/bg pairs.
- **Color schemes** (`scheme.rs`): `SCHEMES` holds published colors only; what is too faint as text is
  moved by `readable` when applied, never in the table. `apply_scheme` reads a theme's character from
  its own palette (ink borders, a loud or inverted second color, a colored canvas) and not from its
  name, so it works for custom themes. A new scheme needs both modes, a row in
  `docs/uic/schemes.md` and its source; the tests put it on every theme with every hue.
- **Export** (`colors.rs`): `ThemeColors` repeats the fallbacks components use for unset palette
  roles; a component that changes one, or a new `Palette` role, changes it too.
- **Lucide & theme-aware icons.** `assets/lucide_strokes.bin` holds 8-byte little-endian `i16` stroke
  records in 1/1024 units of the 24×24 viewBox (line segments, stroked circles, filled circles).
  `icons.rs` rasterizes Lucide strokes on the CPU with a union-SDF, `svg_path.rs` rasterizes filled
  SVG paths (`M/L/H/V/Q/C/Z`, non-zero/even-odd, including MIT packs in `assets/`: Tabler Filled
  213, Phosphor Fill 282, Heroicons Solid 180, Bootstrap 276, Octicons 155) with signed-area
  accumulation and scales 24×24 Pixelarticons (`assets/pixelarticons.bin`, MIT, 248 mapped icons) and
  12×12 pixel grids nearest-neighbor (falling back to 1-bit thresholded Lucide glyphs in
  `IconSet::Pixel`). `icon_sets.rs` maps `UiIcon` per `IconSet` with `Lucide` fallback. All resulting `g1_ui::Image`s share the bounded `Mutex<HashMap<IconKey, Image>>` cache
  (2,048 entries). Built-in components use `ui_icon_*` so they follow `ThemeStyle::icon_set`.
- **Long content.** `code_view` and `text_area` build only visible lines. `text_area` keeps its line
  breaks in `TextArea::wrapped` until the text or width changes; `lines` there may be stale within a
  frame after an edit until `update` runs. `code_view` rows are `CODE_ROW` high, the 12 px text at
  1.5 line height plus the gap `code_block` has, so both look the same.
- **Charts** (`chart/`): `mod.rs` holds the builder, legend, tooltip and input, `plot.rs` the
  `Layout` that places and draws marks, `scale.rs` ticks, number labels and colors. `build` makes a
  `Layout` from last frame's rect to find what the pointer is on; the `canvas_with` closure makes
  another at the real size and scale to draw. Both take everything from `Data` and `Ink`, so a
  `Layout` never reads the theme or `Cx`. Bars and grid lines are rects on whole target pixels
  (`snap`), curves are `g1_ui::Shape`s. A bar's one rounded end is a rect that reaches past its clip.
- **Chart windows** (`Layout::window`): `reach` is the values that can be picked, `drawn` the ones that
  take part in the picture; loops over values use one of the two. `category`, `band` and `nearest` do
  the maths, in `f64` so that dropping a value and lowering `from` gives the same pixels
  (`tests/charts.rs`). For the same reason nothing drawn may depend on a value that has left, such as
  the fade of an area on the highest one. `in_window` clips.
- **Chart costs**: every value of a line is one or two quads, so `straighten` leaves out points on a
  straight way, last in `runs`. `build` lays a chart out only when it is pointed at or focused.
- **Bare charts** have `Layout::bare_area` for the plot, exact scale ends and no canvas focus; anything
  new that isn't a mark checks `Data::bare`.
- **Data tables** (`table.rs`): `build` applies the previous frame's input to `TableState` before it
  builds a row, so nothing is drawn a frame late. The clicked row is found from the mouse position and
  confirmed by its id, not by asking every row. `sized` gives titles, cells and grips their widths
  through flex alone; once an edge was dragged all columns are shares (`widths`). `order` is only
  sorted again when stale, as sorting each frame would cost by the number of rows.
- **Grips** (`resizable_split`, `data_table`): a grip is wider than its line and must be hit before
  both neighbours, so it sits in an absolute layer after them, laid out by the same flex rules.
- **Chart colors** (`scale.rs`): the order of `LIGHT` and `DARK` keeps neighbours apart under color
  blindness. It may be turned, not shuffled; scatter plots don't turn it, as their first three hues
  are apart in any pairing.
- **Platform-free.** No `sys/` module and no C/C++ dependencies; it also runs in a web page, where
  threads can't start, so `prewarm_icons` ignores a failed spawn; everything composes `g1_ui`
  elements via `g1_ui::with_cx`.

- **Round shapes** use `rounded(999.0)`; `g1-ui` fits the radius to the box.
- **Time-driven looks** (skeleton pulse, "Copied", toasts) ask for their next frame with
  `Cx::request_redraw_after`, at the time something changes and not in steps until then; carets use
  `Cx::caret_shown`. `tests/idle.rs` counts the frames.
- **Rows in scrolling or highlighted lines** that must keep their size set `shrink(0.0)`, or flex
  squeezes them into overlap.

- **Text over fills**: `palette.secondary` carries `palette.on_secondary` only; anything that shows
  `palette.text` uses `UicTheme::control_fill`.

- **Scale**: `apply_theme` sets `Cx::zoom` to `BASE_ZOOM` (1.1) times `UicTheme::scale`; component sizes stay
  written in unzoomed pixels. Icons are laid out at their rasterized pixel size.

- **Shadows**: `panelShadow`, `buttonShadow` and `fieldShadow` keep every CSS layer, outer and
  inset. Panels, buttons and wells (inputs, tracks, bars) each apply theirs with `.shadows(..)`.

- **Accent and tone text**: text and icons use `tone_text`; `tone_color` is for fills and marks, as
  some accents (Classic dark) are far too dark to read on a panel.

- **Flair is opt-in per call**: decorations, text rewriting and `app_shell`'s backdrop check
  `is_ornate()`, set for the calls inside `ornate(..)`. A new decoration goes behind it; the
  default stays plain.

- **Material shapes** (not flair): `panel_frame` outlines panels (Pixel: stepped, double ring; Blueprint:
  offset line);
  a new panel-like component calls it.

- **Density**: row and control heights and paddings go through `UicTheme::dense`; inputs use
  `style.height`, which `with_density` adjusts.

- **Motion** (`motion.rs`): `presence` holds a closed overlay while it leaves; `phase` and `travel`
  give overlays their enter and exit, `reveal` opens by height. A new overlay uses them, and ignores
  input while `leaving`.
- **Floating controls**: `select`, `select_scrolling` and `tooltip` attach their menus/bubbles with
  `Element::overlay` so they take no layout space, flip inside the viewport, and stay above content.
  `select` checks both trigger and menu rects for outside-click closing and disables interactivity
  while closing so clicks immediately reach controls underneath. `popover_menu` is `.interactive()`
  for callers that float it with `.overlay`.

- **Ids of inputs**: never set `.id(..)` on what `text_field` or `text_area` returns: it then takes no
  typing or pasting. Focus or find it by the `id()` of its `TextField` or `TextArea`. Other stateful
  controls keep their id too; see [Ids of controls](../../../docs/ui/controls.md#ids-of-controls).

- **Dismissal**: overlays take `&mut open` and call `motion::dismiss` (Escape through
  `take_escape`, which hands one press to one overlay); `persistent` turns it off.

- **Translation** (`i18n.rs`): one process-wide `Catalog` behind a mutex, released before
  `Display` arguments run. Every string a component shows on its own goes through `tr!` and is
  listed under "Component text" in the docs. Element ids never come from translated text.

## Changing it

- A new chart kind needs a case in `Layout`'s `is_empty`, `all_targets`, `targets`, `hit`, `anchor`,
  `describe` and `draw`, and a row of odd data (none, `NAN`, tiny sizes) in `OddCharts` in
  `tests/components.rs`.

- A test that calls `set_catalog` changes every component's text in its process: it goes in
  `tests/i18n.rs`, which holds one test.
- Run `cargo test -p g1-uic` for unit tests (18 themes, OKLCH seed contrast, icon rasterization)
  and headless interaction tests (`tests/components.rs`).
- When editing `crates/uic/themes.json`, run `cargo run -p example-uic -- --sync-gallery` to keep
  `examples/uic/gallery.html` synchronized (`gallery_matches_theme_data` verifies it).
- For visual verification, ask the human to run `cargo run -p example-uic` and describe what to
  check. Follow [build-and-test](../build-and-test/SKILL.md).

## CPU form of the backdrop

`backdrop.rs` holds `THEME_BACKDROP` twice: the `shader!` and `backdrop_pixel`, its CPU form for
`g1_ui::SoftwareRenderer`. Change both together; `tests/software.rs` compares them.
