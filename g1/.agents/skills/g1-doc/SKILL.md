---
name: g1-doc
description: Working with g1-doc - shows documents in a g1-ui view with its own HTML and CSS engine (parser, cascade, layout, painting), image decoders, links, selection and a reader look - Document, DocumentView, Look, Resource, markdown, decode_image, encode_jpeg. Use when using g1::doc or changing anything in crates/doc.
---

# g1-doc

User-facing docs: `docs/doc/index.md`. Example: `examples/doc` (an HTML viewer).

## What's in it

| Item | For | File |
|---|---|---|
| `Document` | a page read into its tree, sheets and pictures | `src/document.rs` |
| `Resource`, `ResourceKind` | an image or style sheet the page refers to | `src/document.rs` |
| `markdown` | Markdown into the HTML of a page | `src/markdown.rs` |
| `DocumentView`, `Look` | the widget: scrolling, links, selection, zoom | `src/view.rs` |
| `decode_image` | PNG, JPEG, GIF, BMP and SVG bytes into an `Image` | `src/image/` |
| `encode_jpeg` | an `Image` into a JPEG file, such as to keep or send a picture | `src/image/jpeg_write.rs` |
| (private) SVG | drawings from elements, paths and strokes, the rasterizer | `src/svg/` |
| (private) HTML | parser, tree, entities, quirks | `src/html/` |
| (private) CSS | sheets, selectors, values, colors, media queries | `src/css/` |
| (private) style | the cascade, computed `Style`, browser defaults, HTML attributes | `src/style/` |
| (private) layout | box tree, blocks, lines, flex, grid, tables | `src/layout/` |
| (private) painting | the visible part of a layout into `DrawCommand`s | `src/paint.rs` |
| (private) fonts | installed fonts by family name, character widths | `src/fonts.rs`, `src/sys/` |

## When to use what

- Files on disk, HTML or Markdown: `Document::open`. Mail, archives, anything with parts of its own:
  `Document::html_with`. Text you wrote yourself: `Document::html`.
- Help or article text that should look like the app: `Look::Reader`. A preview: `Look::Page`.
- A preview that follows its file: `DocumentView::update_document`, which keeps the place. Another page:
  `set_document`, which starts at the top.
- For markup your own program makes, elements of `g1-ui` are simpler than HTML.

## How it's built

The steps, each from the result of the one before: `html::parse` → `Document` (asks for resources) →
`style::compute` → `layout::boxes::build` → `layout::layout` → `Painter::paint`. `DocumentView::refresh`
keeps the styles until the theme, look or a media rule they depend on changes (`Watched`), and the
layout until the size does. Only painting runs every frame.

- **Items and groups.** A `Layout` is a flat list of `Item`s in paint order, in page coordinates. A
  `Group` clips, scrolls or fixes everything in it, so scrolling moves nothing in the layout. The
  painter skips items in `chunks`.
- **Input uses the last painted frame**: `Screen` has the rectangles of texts, links and groups.
- **Pictures** are pixels or a `Drawing`. The view's list is the document's pictures and after them the
  `<svg>` elements of the page, which are built with the styles. The painter's `Cache` keeps images
  made for a size: shrunk pictures, rendered drawings, gradient tiles and small tiles joined.
- **SVG** elements get no box and no style in the tree. `Cascade::visit` hands an `<svg>` to
  `svg::build`, which asks the cascade for each style with the parent it is drawn in, so `<use>`
  inherits from where it is used. Definitions (patterns, clips, masks, markers) start from `fresh`.
  The HTML parser makes names lower case: `lineargradient`, `viewbox`.
- **Addresses in CSS** are rebased on their own sheet when it is parsed, so a value names the picture
  by the same address in `Pictures::addresses`.
- **The page's background** is taken from the root or the body, and is an item before all others.
- **Links** are numbers on boxes and items, one more than an index in `targets`. A block in a link
  or `<summary>` gets a box item even when it paints nothing, since items are what can be clicked.
- **Text** is one string for the whole page in reading order; a selection is two byte offsets in it.
- **Measuring** places a box and takes it back (`mark`, `take_back`). Anything new that placing adds
  to must be in `Mark`, and moved by `shift`.
- **Absolute boxes** wait in `Layouter::absolute` until the positioned box around them has its size.
  Every path that skips content has to pass them on, a line without text included (`place_unseen`).
- **Limits against hostile pages:** the depth of the tree, spans, picture sizes and file sizes are
  bounded, and so are the elements a drawing makes and the pixels it may touch. Layout recurses, and has to fit the one megabyte stack of a Windows main thread.

- **Markdown** is read line by line. Quotes and list items call `Writer::blocks` again on their lines
  without the prefix, up to `DEEPEST`. `Inline` goes through a paragraph once and changes the piece where
  emphasis or a link began when it finds the end, so long hostile lines stay quick.

## Changing it

- Behaviour through the view is tested in `tests/view.rs` with frames and input but no window. Use
  boxes of known sizes and check pixels, so that installed fonts don't matter.
- `broken_pages_are_shown_without_panicking` damages `tests/page.html` at random; add new markup and
  CSS to that page so it is covered.
- A click and a drag differ by whether the selection moved since the press, not by whether there is
  one: a double click selects a word and still follows the link.
- Compare a layout with a browser on the same page word by word: `Range.getClientRects` there, the
  text items here. Chrome takes 13 px for plain `monospace`, rounds ascent and descent to whole
  pixels and floors half the leading, and the layout does the same. Different fonts behind
  `monospace` or `serif` explain most of what drifts.
- The bottom margin of a closed `<details>`'s summary merges with what follows, and a `<legend>` sits
  lower than in browsers.
- Compare drawings with `rsvg-convert` on the SVG files of a system: decode both and count the pixels
  that differ. Installed fonts and filters explain what is left.
- Keep large values such as a `Style` out of the frames of recursive layout functions, or
  `deep_nesting_fits_a_small_stack` overflows.
- A property needs its parsing in `style/apply.rs` (`background.rs` and `ink.rs` for theirs), a field in `Style`, and `is_inherited` when
  children take it over. Update "What is supported" in the docs.
- Looks can only be judged by the human: ask them to run `cargo run -p example-doc`.
