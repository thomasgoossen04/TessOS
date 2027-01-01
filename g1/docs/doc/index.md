# g1-doc

Documents in a `g1-ui` view, for previews and help pages: an HTML and CSS engine that lays out and
draws a page as one element of your UI. It is written for this purpose instead of embedding a
browser, which would bring a large native dependency, its own processes and a different API on each
platform.

A document can come from anywhere, so showing one is safe by construction: scripts never run, and
nothing is loaded from the network. What a page refers to is only shown when the program hands it
over.

```rust,no_run
use g1_doc::{Document, DocumentView};
use g1_ui::{AppOptions, Cx, Element, View, column};

struct App {
    page: DocumentView,
}

impl View for App {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let page = self.page.view(cx, "page");
        if let Some(link) = self.page.take_link() {
            cx.set_window_title(&link);
        }
        column().full_size().child(page)
    }
}

let page = DocumentView::new(Document::open("page.html")?);
g1_ui::run(&mut App { page }, AppOptions::default())?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

With the umbrella crate, enable the `doc` feature and use `g1::doc`.

## Opening a document

| Call | Images and style sheets |
|---|---|
| `Document::open(path)` | files the page names by a relative address |
| `Document::html(text)` | only those inside the page, in `data:` addresses |
| `Document::html_with(text, load)` | `load` is called for each and returns its bytes, or `None` to leave it out |

Of the images in style sheets, only those in rules that apply to something on the page are asked for.
`missing` lists what is not shown, so a program can offer to load it. `Document` can be read on
another thread, which keeps the window responsive for a page with many pictures.

```rust
use g1_doc::{Document, ResourceKind};

let source = "<title>Report</title><link rel=stylesheet href=a.css><img src=b.png>";
let document = Document::html_with(source, &mut |resource| match resource.kind {
    ResourceKind::Stylesheet => Some(b"body { color: navy }".to_vec()),
    ResourceKind::Image => None,
});
assert_eq!(document.title(), "Report");
assert_eq!(document.missing()[0].url, "b.png");
```

### Markdown

`markdown(text)` turns Markdown into HTML for `Document::html_with`; `Document::open` does it for files
that end in `.md` or `.markdown`. It reads CommonMark's format with GitHub's tables, task lists,
strikethrough and bare links, gives headings the `id` GitHub does so that links to them work, and shows
settings between `---` lines above the text as code. HTML in the text is kept, which is safe because a
document runs no scripts. The page has no style of its own: `Look::Reader` shows it in the app's theme.

```rust
use g1_doc::{Document, markdown};

let page = markdown("# Notes\n\n- [x] **done**\n");
assert!(page.starts_with("<h1 id=\"notes\">Notes</h1>"));
let document = Document::html(&page);
assert!(document.missing().is_empty());
```

## Showing it

Keep one `DocumentView` for as long as the document is open, and call `view(cx, id)` in every frame
it is visible. The element fills the space its parent gives it. The page is laid out again only when
its size, look or zoom changes, and the text at the top stays where it was.

| Item | For |
|---|---|
| `look` | `Look::Page` keeps the page's own colors and fonts; `Look::Reader` leaves its styles out and shows it in the app's theme, in one readable column |
| `zoom` | how large it is drawn; the page is laid out for the width that leaves |
| `take_link`, `hovered_link` | following links and showing where they go; the address is as the page gives it |
| `scroll_to` | going to an element by its `id` or `name` |
| `selected_text` | what is selected |
| `set_document` | another document, with the same look and zoom |
| `update_document` | a changed version of the document, which stays where it was scrolled to |

The view handles links within the page, opens and closes `<details>`, selects text by dragging and
words by double click, and copies with Ctrl+C. It scrolls with the wheel, the scroll bars and the
usual keys. Ctrl with the wheel is left to the program, which can read it from `Cx::events` and
change `zoom`.

The app's theme decides what a page's `prefers-color-scheme` rules see, in either look.

## What is supported

- **HTML**: any markup, repaired the way browsers do, with `<table>`, lists, `<details>`, form
  controls as pictures of themselves, and the attributes old pages are styled with. Pages without a
  doctype get the quirks browsers give them.
- **Layout**: blocks with collapsing margins, inline text, floats, tables, flexbox, grid with
  areas and `auto-fit`, `relative`, `absolute` and `fixed` positions, and parts that scroll on their
  own.
- **Style**: the cascade with `@import` and `@media`; rules in `@supports` and `@layer`, which count
  as supported and as in the order they are written; selectors up to `:has`,
  `:is` and `:nth-child`; variables, `calc`, `min`, `max` and `clamp`; modern color functions;
  borders, rounded corners and shadows; backgrounds in layers of images and of linear and radial
  gradients, with their position, size, repeat, origin and clip; `::before` and `::after`.
- **Images**: PNG, JPEG, GIF (its first frame), BMP and SVG, in `<img>` and as backgrounds.
  `decode_image` reads one by itself, and `encode_jpeg` writes one as a JPEG file.
- **SVG**: files and `<svg>` in the page, drawn at the size they are shown at so they stay sharp when
  zoomed. Shapes, paths, text, `<use>` and `<symbol>`, gradients, patterns, markers, clip paths, masks
  and opacity, styled by attributes and by the page's CSS. An SVG file shows only the images inside
  it, in `data:` addresses. The reader look keeps drawings and leaves out backgrounds.
- **Fonts**: the installed TrueType fonts (`.ttf`), found by family name, with stand-ins for common
  families that are missing.

A video or frame takes its space and is left empty. Web fonts, animations, SVG filters, text along a
path and transforms outside of an SVG have no effect. A background that is fixed to the window or
uses `background-clip: text` is approximated: it scrolls along, or gives the text one of its colors.
Text runs left to right, one glyph for each character, so scripts that join letters or run right to
left don't read correctly.
