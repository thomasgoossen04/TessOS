# Preview (`tess-preview`)

`tess-preview` shows files without opening a program for each kind, and makes the pictures that the
[file browser](../files/index.md) has of files. It only shows: nothing in it changes a file.

[Code](../code/index.md#changes) uses the same 3D viewer. Its model reader can take the model and
the files it refers to from a Git revision.

## The window

Open it with *Open in Preview* in the file browser, with *Open with*, or with `tess-preview <files>`. For a
single file it goes through the others in its folder too. It follows a file that changes, such as a page you
are writing, and stays where you were in it.

| Keys | What they do |
|------|--------------|
| `Left`, `Right` | The page before or after in a file with pages, and else the file before or after |
| `Ctrl+Left`, `Ctrl+Right` | The file before or after |
| `Ctrl` with `+`, `-` or the wheel | Larger and smaller |
| `Ctrl+0` | All of it, or a document at its own size |
| `Ctrl+O` | Other files |
| `Esc` | Closes the window |

The wheel magnifies a picture where the mouse is, and dragging moves it. In a PDF or comic it scrolls, and
turns the page at its end; with `Ctrl` it magnifies. A model turns when it is dragged, moves with `Shift` or
the middle button and comes closer with the wheel; a click marks a part.

*Open*, or *Play* for video and sound, starts the app you chose for these files, when that is another one.
*Open in Papers* is there for a PDF that you want to search, print or unlock with its password.

## What it shows

| Files | How |
|-------|-----|
| Pictures | PNG, JPEG, WebP, AVIF, HEIC, JPEG XL, TIFF, BMP, ICO, QOI, TGA, EXR, HDR, DDS, PSD, JPEG 2000 and netpbm. GIF and WebP move |
| SVG | Drawn at the size it is shown at, so it stays sharp |
| Web pages | With the styles and pictures beside them |
| Markdown, notebooks | In the desktop's theme; `.ipynb` with the results that are saved in it |
| Word, PowerPoint, LibreOffice | Texts, tables and pictures, without the layout of the pages |
| Excel, CSV, TSV | As tables, with the first 1000 rows of each sheet |
| PDF, comics, EPUB | Page by page |
| 3D models | GLB, glTF, OBJ, STL and PLY |
| Fonts | The alphabet and a sentence |
| Video | One frame of it, and its size and length |
| Sound | Its cover, title and how loud it is over time |
| Archives | The list of what is in them |
| Text and code | With line numbers and colors |

A file whose name says nothing is recognized by how it starts.

**Looking at a file is safe.** Scripts in pages don't run, nothing loads from the network, and nothing in an
archive is unpacked to the disk. Links open in the browser when they lead to the web.

Documents are drawn by [g1-doc](../../g1/docs/doc/index.md). ImageMagick, FFmpeg, Poppler and bsdtar read what it
doesn't, each with a limit on its time and output.

## Previews for the file browser

`tess-preview --thumbnail 224 -- <file>` prints 224 rows of 224 pixels, four bytes each (red, green, blue and
opacity), and fails when there is nothing to show. It opens no window and needs no graphics card.

Documents, tables and code are drawn as a sheet of paper, always light, so that a preview fits every theme.
Models stand alone without a background, books and music have their cover.

It is a program of its own rather than a part of the file browser, so that a broken file can end it and
not the desktop, and one that takes too long can be stopped.

## Which files open in it

Pictures and PDFs open in Preview [by default](../desktop/index.md#opening-files), and so do kinds that no other
app is there for, such as 3D models, fonts, e-books and Office documents. Text, comics, video and sound have
apps of their own. *Default apps* in [Settings](../settings/index.md) changes all of it.
