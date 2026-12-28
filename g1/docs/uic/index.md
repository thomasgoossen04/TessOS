# g1-uic

`g1-uic` is the themeable component layer for [g1-ui](../ui/index.md). Enable the `ui` and `uic`
features on `g1` to use `g1::uic`. The standalone [gallery](../../examples/uic/gallery.html)
serves as the browser visual reference, while `example-uic` runs an interactive desktop
documentation app covering all components, themes, and seed colors.

## Quick start

Resolve one of the 18 presets with `UicTheme::preset`, apply it inside `View::render` with
`apply_theme` (which also updates the underlying `g1_ui::Theme`), and compose components using
plain functions:

```rust
use g1_ui::{Cx, Element, View, column};
use g1_uic::{Mode, Seed, ThemePreset, Tone, UicTheme, apply_theme, badge, btn_primary};

struct Demo;

impl View for Demo {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let theme = UicTheme::preset(ThemePreset::Office, Mode::Dark, Seed::Blue);
        apply_theme(cx, theme);
        column()
            .gap(8.0)
            .child(badge("Ready", Tone::Success))
            .child(btn_primary("Deploy"))
    }
}
```

## House styles

All 18 themes (`ThemePreset::ALL`) are equal peers loaded from
[themes.json](../../crates/uic/themes.json): Dusk, Office, Press, Bonbon, Folio, Signal, Classic,
Glass, Material 3, Fluent, Adwaita, Terminal, Bauhaus, Clay, Blueprint, Zen, Game, and Pixel. Each
provides `Mode::Light` and `Mode::Dark` palettes along with shared `ThemeStyle` metrics (font size,
control height, gap, radii, border width, material treatment, uppercase button flag, and field/title
hints). `UicTheme::with_radius` and `UicTheme::with_density` adjust metrics on top of any preset,
and `UicTheme::parse_json` loads custom definitions in the same schema.

## Seed colors

`Seed::Original` keeps a preset's palette as written. Choosing one of the 16 named seeds (Red,
Orange, Amber, Yellow, Lime, Green, Mint, Teal, Cyan, Blue, Indigo, Violet, Magenta, Pink, Brown,
Gray) or `Seed::Custom(Color)` re-tints the palette in OKLCH via `apply_seed`. It matches source
luminance, reduces chroma to stay within sRGB, rotates hue-offset secondary/syntax roles, leaves
status colors fixed outside `Material::Terminal`, and enforces at least 4.5:1 contrast on paired
foreground and background roles.

## Color schemes

A `Scheme` is a hand-picked palette, such as Nord or Gruvbox, that replaces a theme's colors and leaves
its shapes. `SCHEMES` holds 25, each for light and dark; [schemes.md](schemes.md) lists them.
`UicTheme::with_scheme` applies one, with any `Hue` of the scheme as the accent or `None` for its own:

```rust
use g1_uic::{Hue, Mode, Scheme, Seed, ThemePreset, UicTheme};

let nord = Scheme::from_name("Nord").expect("a built-in scheme");
let theme = UicTheme::preset(ThemePreset::Office, Mode::Dark, Seed::Original)
    .with_scheme(nord, Some(Hue::Orange));
# assert_eq!(theme.palette.accent, nord.dark.orange);
```

`Scheme::hues` lists the accents worth offering. `Seed::Original` is the seed to start from: a scheme takes
the place of a seed color.

## Theme colors as data

To theme something that isn't drawn by g1, such as a window manager, GTK, Qt or a terminal, take a
theme's colors with `UicTheme::colors`. It works for any preset or custom definition, in either mode
and with any seed, and needs no window:

```rust
use g1_uic::{Mode, Seed, ThemePreset, UicTheme};

let colors = UicTheme::preset(ThemePreset::Office, Mode::Dark, Seed::Teal).colors();

let line = format!("background {}", colors.canvas.to_hex());
let variables: String = colors
    .named()
    .iter()
    .map(|(name, color)| format!("{name}={}\n", color.to_hex()))
    .collect();
# assert!(line.starts_with("background #") && variables.contains("onAccent=#"));
```

`ThemeColors` has a field for every role, after the seed's OKLCH adjustment, and fills the roles a
theme leaves unset the way the components do. `named` lists them by their `themes.json` keys, plus
`control`. `Color::to_hex` writes `#rrggbb`, or `#rrggbbaa` for a translucent color: `selection` can
be one, and `panel_border` is fully transparent in themes without panel outlines. Fonts, radii and
spacing are in `UicTheme::style`.

## Components and icons

- **Typography**: `heading`, `lead`, `body_text`, `muted`, `overline`, `inline_code`, `blockquote`,
  `link_text`.
- **Actions & indicators**: `btn`, `btn_primary`, `btn_secondary`, `btn_outline`, `btn_ghost`,
  `btn_danger`, `icon_button`, `ui_icon_button`, `kbd`, `badge`, `status_dot`, `avatar`,
  `avatar_group`, `tag_chip`. A disabled button is grey, its icon too.
- **Surfaces & feedback**: `card`, `card_header`, `callout`, `stat_card`, `separator`, `banner`,
  `toast`, `toast_layer`, `notification_item`, `empty_state`, `skeleton`, `skeleton_card`.
- **Inputs**: `field`, `text_field`, `text_area` (`TextArea`), `search_input`, `checkbox`,
  `switch_toggle`, `slider`, `progress_bar`, `select`, `select_scrolling`, `radio_group`,
  `number_stepper`, `toggle_group`, `color_picker`.
- **Navigation & overlays**: `tabs`, `segmented`, `sidebar_item`, `sidebar_item_icon`,
  `sidebar_item_ui_icon`, `accordion`, `breadcrumb`, `stepper`, `pagination`, `tooltip`,
  `popover_menu`, `menu_item`, `command_palette`, `modal_backdrop`, `dialog_card`, `alert_dialog`,
  `drawer`.
- **Data & rich text**: `table_header`, `table_row`, `table_row_height`, `tree_item`, `kv_row`, `kv_text`,
  `timeline_item`, `sparkline`, `code_block`, `code_block_highlighted`, `code_view`,
  `markdown`, `diff_viewer`, `log_viewer`. These build all they are given. For long tables put
  `table_row`s in a `g1_ui::scroll_rows` with rows of `table_row_height()`, and show long files with
  `code_view`, which builds only the lines in view, as `text_area` does.
- **Diffs**: `Diff::parse` reads what `git diff` or `diff -u` wrote, and `diff_view` shows it inline or
  split, with line numbers and a stronger color behind the part of a line that changed. It fills the
  space its parent gives it and builds only the lines in view, so keep the `Diff` and call `diff_view`
  every frame. `Diff::file` is a whole file in the same look. `diff_viewer` shows a few lines of a
  diff in a frame.
- **Charts**: `chart`, `pie_chart`, `donut_chart`, `radar_chart`, `heatmap_chart`,
  `candlestick_chart`; see [Charts](#charts).
- **Data tables**: `data_table`, `Column`, `TableState`, `RowSelection`, `table_cell`; see
  [Data tables](#data-tables).
- **Layouts**: `app_shell`, `topbar`, `status_bar`, `split_pane`, `resizable_split`, `master_detail`,
  `settings_section`, `settings_row`, `filter_bar`, `collapsible_sidebar`, `sidebar_toggle`.
- **Icons**: `LucideIcon` (2,507 stroke icons from Lucide 1.89.0) rendered by `icon`, `icon_muted`,
  and `icon_styled` via a union-SDF rasterizer backed by `crates/uic/assets/lucide_strokes.bin` and
  cached as `g1_ui::Image`s. For theme-aware icons, `UiIcon` (`UiIcon::ALL`, 432 icons with
  `UiIcon::name`) and `ui_icon` / `ui_icon_muted` / `ui_icon_styled` (or `icon_in_set`) pick
  automatically from the active theme's `IconSet` (`Lucide` strokes, `Thin` strokes for
  `Zen`/`Blueprint`/`Glass`, `Bold` strokes for `Terminal`/`Bauhaus`/`Game`, `Filled` SVG paths
  packed from MIT-licensed Tabler Icons Filled in `crates/uic/assets/tabler_filled.bin` via a
  signed-area rasterizer for `Material3`/`Fluent`/`Clay` with built-in path and `LucideIcon`
  fallbacks, `Pixel` 24×24 bitmaps packed from MIT-licensed Pixelarticons in
  `crates/uic/assets/pixelarticons.bin` with 12×12 and 1-bit Lucide fallbacks, plus MIT-licensed
  `Phosphor` (282 fill icons), `Heroicons` (180 solid icons), `Bootstrap` (276 icons), and
  `Octicons` (155 icons) packed in `crates/uic/assets/` with `LucideIcon` fallback). Override per
  theme with `UicTheme::with_icon_set` or `"iconSet"` in `themes.json`.

`select` and `select_scrolling` float their open menu over the page using `Element::overlay` at
the trigger's width, flipping above near the bottom of the viewport and keeping the trigger and
neighbouring layout fixed. The menu has the theme's surface, frosted in Glass, like `popover_menu`.
`select_scrolling` caps the open menu to a number of visible rows inside
a `scroll_y` and scrolls the selected option into view when opened. `tooltip` floats its bubble
above its anchor (flipping below near the top edge). `popover_menu` marks itself interactive so
clicks on its padding or gaps don't fall through when floated with `.overlay(anchor, options)`.
`resizable_split(id, &mut ratio, vertical, first, second)` is a `split_pane` whose line can be
dragged, or moved with the arrow keys once it has focus. Neither pane gets smaller than 48 pixels.
`sidebar_item_icon` adds a Lucide icon before the text that follows the item's text color and
animation.

## Data tables

`table_header` and `table_row` draw text in columns. `data_table` is the table to work in: titles
that stay in view and sort, columns the mouse resizes, selectable rows, and any element in a cell. It
builds only the rows that show, so a million rows cost as much as thirty.

```rust
use std::cmp::Ordering;

use g1_uic::{Column, RowSelection, TableState, data_table, table_cell};

struct File {
    name: String,
    size: u64,
}

fn files(files: &[File], state: &mut TableState) -> g1_ui::Element {
    let columns = [Column::new("Name"), Column::new("Size").width(90.0).right()];
    let compare = |column: usize, a: usize, b: usize| -> Ordering {
        match column {
            0 => files[a].name.cmp(&files[b].name),
            _ => files[a].size.cmp(&files[b].size),
        }
    };
    let table = data_table("files", state, &columns, files.len())
        .sortable(&compare)
        .selection(RowSelection::Many)
        .build(|row, column| match column {
            0 => table_cell(files[row].name.as_str()),
            _ => table_cell(files[row].size.to_string()),
        });
    table.height(320.0)
}
```

- **Rows are indices into your data**, in `build`, in `sortable` and in `TableState`, whatever order
  they are shown in. The data itself is never moved. After removing or moving entries, call
  `clear_selection`, as the indices then mean others.
- **Sorting** goes up, down and back to the order of the data with each click on a title; equal rows
  keep their order. The result is kept until the sort or the number of rows changes; call `resort`
  when values did. `Column::unsortable` leaves one out.
- **Widths**: a column shares what is left unless `width` gives it a size to start with. Dragging the
  edge between two trades width between them, and the table is always filled exactly.
- **Selection** (`RowSelection::One` or `Many`): a click selects. With `Many`, Ctrl adds or removes a
  row, Shift takes everything in between and Ctrl+A all. The arrow keys, Page Up and Down, Home and
  End move the selection once the rows have focus. `TableState::selected` lists it.
- **Opening**: `TableState::opened` names the row of a double click or Enter, for one frame.
- **Buttons in cells** take their own clicks, which then don't select the row. Rows are
  `table_row_height()` high, and what is taller is cut off.
- `changed()` is true when the selection or the order did.

Give the table a `height`, or `grow` in a column of a set height, and it scrolls inside that.

## Charts

`chart(id)` starts a chart with axes. Add series to it, then options, and end with `build`, which
returns an element as wide as its parent:

```rust
use g1_uic::{chart, donut_chart};

let revenue = chart("revenue")
    .labels(&["Jan", "Feb", "Mar", "Apr"])
    .bar("Orders", &[18.0, 21.0, 20.0, 26.0])
    .line("Forecast", &[17.0, 20.0, 23.0, 26.0])
    .reference(25.0, "Target")
    .format(|v| format!("${v:.0}K"))
    .smooth()
    .build();
let visits = donut_chart("visits", &[("Search", 4210.0), ("Direct", 2380.0)])
    .center_label("Visits")
    .build();
```

| Chart | Made with |
| --- | --- |
| Line, area, bar, or a mix | `chart` with `line`, `area` and `bar`, one value per label |
| Stacked, horizontal | the same with `stacked`, or `horizontal` when every series is bars |
| Scatter, bubble, line over numbers | `chart` with `points`, `bubbles` and `xy_line` |
| Histogram | `chart` with `histogram`, which counts the values itself |
| Pie, donut | `pie_chart`, `donut_chart`; past eight slices the smallest become "Other" |
| Radar | `radar_chart` with `area` or `line`, one value per axis |
| Heatmap | `heatmap_chart`; values on both sides of zero get a color for each side |
| Candlestick | `candlestick_chart` with a `Candle` per label |

- **Values** are `f64`. `NAN` leaves a gap in a line. `Chart::format` sets how they are written on
  the axis, in tooltips and with `value_labels`. The value axis follows the data and ends on round
  numbers unless `range` fixes it. There is one value axis: show two measures of different size
  as two charts.
- **Colors** come from eight hues, chosen for the surface's lightness and starting near the theme's
  accent; a single series has the accent itself. A series past the eighth is gray, so split such a
  chart. `Chart::color` overrides the color of the series added last.
- **Input**: the pointer shows a tooltip. A focused chart moves through its values with the arrow
  keys, Home and End. A click or Enter reports the label, slice, cell or point through
  `Element::selected`. Clicking a legend entry hides its series, and hovering over it fades the
  others. The id keeps this from frame to frame, so give every chart its own.
- **Live charts**: `window(from, len)` shows only a stretch of the category axis, counted in values
  and in fractions of them, so raising `from` a little each frame scrolls; see
  [Live charts](#live-charts).
- **Small charts**: `bare` draws only the marks, over the whole element, at any height. It takes no
  input, so clicks reach the row or button the chart is in.
- **Drawing**: curves are `DrawCommand::Shape`s, anti-aliased by the renderer at the window's
  resolution, and bars and grid lines lie on whole pixels. A line with more values than the screen
  has columns is reduced to the highest and lowest in each. `sparkline` is the small, axis-free
  form for a table row or a card.

### Live charts

A chart of the last minute gets a value each second and scrolls in between. Keep a few values more
than it shows, on both sides:

```rust
use g1_uic::{Chart, chart};

/// `loads` starts with the oldest value. `age` is how far the current second has come, `0..1`.
fn load_chart(loads: &[f64], times: &[String], age: f64) -> Chart {
    chart("load")
        .labels(times)
        .area("Load", loads)
        .range(0.0, 100.0)
        .window(1.0 + age, 60.0)
        .ticks(&[(0.0, "60 s"), (0.5, "30 s"), (1.0, "now")])
}
```

- **Dropping a value**: when a new one comes in, remove the first and start `age` over. Lowering
  `from` by one with it draws the same picture, so nothing jumps. This holds while `from` is at least
  1, or 2 with `smooth`, whose curve at a value depends on the one before.
- **At the edges** lines, areas, bars and heatmap cells are cut off, and the values just outside go on
  shaping the line there. The value on the right edge needs a next one to be drawn towards.
- **The value axis** fits every value given, so it makes room before a peak scrolls in. `range` keeps
  it from moving at all.
- **`ticks`** puts text at fixed places, `0.0` being the left edge and `1.0` the right, where labels
  would move along. It also saves measuring every label in every frame. Tooltips show the labels.
- `window` works with everything that has a category axis: lines, areas, bars, candlesticks and the
  columns of a heatmap. `ticks` needs an axis along the bottom, so not horizontal bars.

## Density

`UicTheme::with_density` makes controls, rows and padding tighter (`Compact`) or roomier
(`Comfortable`) and adjusts the base text size. `UicTheme::dense(length)` applies the same to a
size of your own.

## Motion

`UicTheme::with_motion` picks `Motion::Off`, `Subtle` (the default) or `Fluid` for every spring:
switches and selection pills, accordions and select menus opening, and toasts, dialogs, drawers and
the command palette coming in.

An overlay animates out only while it is still built. Wrap it in `presence`, every frame:

```rust,ignore
let overlay = presence("settings", self.open, || drawer("Settings", "", true, body, footer, &mut self.open));
```

## Closing overlays

`modal_backdrop`, `alert_dialog`, `drawer` and `command_palette` set the `open` flag they are given
to `false` on Escape or a click outside, and `select` closes its menu the same way. One press of
Escape closes one thing, the innermost first. Build one inside `persistent(|| ..)` when it needs an
answer and should stay.

## Scale

`UicTheme::with_scale(1.25)` draws the whole interface that much larger than by default: text, controls, icons and
spacing together. It multiplies the monitor's HiDPI scale, which the window applies by itself. At the default scale
`apply_theme` zooms the view by 1.1, so a component size of 10 units covers 11 logical pixels.

Pixel's shape (stepped corners, a ringed panel border, a blocky progress bar) is part of the theme.
Blueprint's is a second outline around panels, dashed outline buttons and hatched accent progress;
inside `ornate`, `card` also gets a dimension line and `card_header` a figure number.
`panel_frame(element)` gives a panel of your own the same outline.

## Flair

Components are plain by default in every theme, which suits any application. A theme's showier
parts are asked for one call at a time, by building it inside `ornate`:

```rust,ignore
card().child(ornate(|| card_header("Inbox", "3 new"))) // window buttons, shapes, a title bar
ornate(|| heading("Weekly report", 2));                 // [ CAPS ] or lowercase titles
ornate(|| app_shell(sidebar, topbar, body, None, None)) // scenery behind the window
```

`theme_backdrop(&theme)` returns the scenery or pattern of Glass, Fluent, Terminal, Blueprint, Game
and Pixel as an element to put first in any clipped box.

## Toasts

A view keeps a `Toasts`, pushes messages onto it and adds `toast_layer(&mut toasts)` as the last
child of its root element. The layer floats the cards over the window at `Toasts::position`
(a corner or the middle of the top or bottom edge, bottom center by default), stacks the newest
nearest that edge and removes each after `Toasts::duration`, 3 seconds by default. `toast` is the
card alone, for placing by hand.

## Translation

Write the interface in one language and wrap its text in `tr!`. The text is its own key: a
[catalog](#catalogs) for another language maps it to a translation, and text a catalog lacks shows
as written, so an app can be translated a piece at a time.

```rust
use g1_uic::{Catalog, set_catalog, tr, trn};

let german = r#"{
    "Save": "Speichern",
    "Hello, {name}!": "Hallo, {name}!",
    "menu|Open": "Öffnen",
    "{n} files": { "one": "{n} Datei", "other": "{n} Dateien" }
}"#;
set_catalog(Catalog::parse_json("de", german).expect("a valid catalog"));

assert_eq!(tr!("Save"), "Speichern");
assert_eq!(tr!("Hello, {name}!", name = "Ada"), "Hallo, Ada!");
assert_eq!(tr!(in "menu", "Open"), "Öffnen");
assert_eq!(trn!(3, "{n} file", "{n} files"), "3 Dateien");
# set_catalog(Catalog::default());
```

`tr!` returns a `String` to pass to any component: `btn_primary(&tr!("Save"))`. The catalog in use
belongs to the process, so `set_catalog` changes the language of the whole interface, and
`Catalog::default()` returns to the source text. Give stateful components an id that is a fixed
string, not translated text, so that they keep their state across a change of language.

- `{name}` is replaced by the `name = value` argument, any `Display` value.
- `trn!(count, singular, plural)` picks the form for the count, which `{n}` stands for.
- `tr!(in "context", text)` separates equal texts that translate differently.

### Catalogs

A catalog is a JSON object per language, usually embedded with `include_str!` or read from a file
at startup. A key is the source text, `context|text` when it has a context, and for `trn!` the
plural. A plural's value has one entry per form the language needs, out of `zero`, `one`, `two`,
`few`, `many` and `other`; `other` is required. The forms follow the CLDR rules for whole numbers,
chosen by the language tag given to `parse_json`. A translation that names a placeholder its source
lacks is rejected.

`untranslated()` lists the keys that were looked up and not found, which is the list to hand to a
translator after using the app once in that language.

### Component text

Components that show text of their own look it up too. A catalog translates them with these keys:

`Cancel` (`alert_dialog`), `Copied` and `Copy` (code blocks), `Next` and `Prev` (`pagination`),
`No matching commands` (`command_palette`), `No matching log entries` (`log_viewer`), `No data`,
`Other`, `Open`, `High`, `Low`, `Close` and `Size` (charts), `No rows` (`data_table`).

Text is drawn one glyph per character from a single font, without shaping or right-to-left order,
so a language needs a font that has its characters, and scripts that join or reorder letters are
not supported.

## Command palette

`command_palette` takes the keyboard while it is shown. Up, Down and Tab move the highlight, which
the list scrolls to keep in view, Enter picks it, and Escape or a click outside closes the palette.

## Syncing the HTML reference

After editing `crates/uic/themes.json`, refresh the embedded JSON inside `gallery.html` with
`cargo run -p example-uic -- --sync-gallery`.
