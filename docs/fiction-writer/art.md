# Pictures and art

**Art** in the sidebar of [Fiction Writer](index.md) has every picture and 3D model of the series. A picture
can stand on any page, and goes into the book preview, the PDFs and the EPUB with it.

## Put a picture on a page

1. Open the page and choose **Add picture** below its text, or drop a file on the page.
2. Choose a file (PNG, JPEG, GIF, BMP or SVG) and name it, or pick a picture that the series has.
3. Say what it shows. Screen readers read that aloud, also in the exported books. A caption is optional.
4. Choose the size and **Add picture**, then save the page.

| Size | In a book |
|---|---|
| **In the text** | Between two paragraphs, as wide as the text and at most about half a page high |
| **Full page** | On a page of its own, while the text goes on around it |
| **Chapter opener** | Above the number and title of the chapter |

In **Edit** the picture goes after the paragraph with the cursor, and otherwise to the end of the page. It is a
plain Markdown image, which other programs show too:

```
![A grey ship in a hangar](../../../Pictures/The%20Merlin.jpg#page "The Merlin, before the war")
```

The text in brackets says what it shows, the quoted text is the caption, and `#page` or `#opener` at the end of the address
is the size. Change them in **Edit**.

## Rename and delete

Choose a picture under **Art**. The line below it names the saved pages that show it. **Rename…** changes the
address on those pages too. **Delete…** leaves the picture in the series history only, and a page that still shows
it says so. An export never stops for a picture: it leaves out a missing or broken one, and the message after the export
and the line below the preview name it and its page.

## Files

Pictures are in `Pictures/` of the series folder. A JPEG up to 3 MB and a PNG up to 600 KB stay as they are. Other
pictures become a JPEG with a longest side of at most 3600 pixels, over white where they were transparent, since each
version stays in the history for good. What a camera writes into a photo, such as where it was taken, is left out.

`Models/World/` and `Models/Characters/` have the 3D model of the page with the same name. A model is renamed and
deleted with its page. `Pictures/<name>.blend` is the model that a picture was made from, and goes along with it.

Everything is in the backup and on your other devices. When two devices changed the same picture or model, the
series uses the one that was backed up first, and the other is kept as *<name> - other version*. Delete the one
you don't want. For a model, **Use this version** puts it in the place of the first.
