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

## Make art with the story chat

Ask the [story chat](index.md#talk-about-your-story) in your own words: “Make a drawing of the Merlin, as the
chapters describe it”. The AI builds a 3D model of it in [Blender](https://www.blender.org), which runs in the background, and
makes pictures of the model. Blender is optional: install it with `sudo pacman -S blender`. Pictures on pages work without it.

1. **It reads first.** It tells you what your pages say about the subject, where they say nothing and where they
   contradict each other, and which ideas are its own. You decide.
2. **It shows two or three rough silhouettes.** Choose one, or say what you miss.
3. **It builds and draws**, and the model and the picture beside the chat change with each round. Say what should be
   different. To show what you have in mind, drop reference pictures on the chat.
4. **You save it.** A model of a page and a picture go into the series when you click **Save to series** below them. Until
   then they stay in the chat's folder.

| To | Do |
|---|---|
| Turn a model | Drag it. Scroll to come closer |
| Talk about a part | Click it, then **Mention**. Its name is in your prompt |
| Go back one step | **Undo last change** below the model or picture |
| Stop a picture that takes long | **Stop** in the bar at the bottom |
| Talk about something that is saved | **Discuss** under **Art** |

A picture can be a plain render, or drawn in ink and chalk on toned paper, in pencil or as an ink wash. A draft takes seconds, a
final one up to several minutes, and the first one on a computer about a minute more. On a graphics card the same picture
made twice can differ in a stroke here and there.

The AI works with scripts, which can do anything that you can do on this computer. So its program asks you before it runs one.
For Pi, which has no such question, Fiction Writer asks. agy takes no tools and uses commands, for which it asks.

## A cast of models

A model belongs to the world or character page with its title, such as `World/The Merlin.md`. Right-click the page and
choose **Show its model**. The chat uses the saved model in every later picture, so a ship looks the same each time.

To change one, ask the chat. It works on a copy, and **Replace in series** puts that in the place of the saved one. Pictures that you
have stay as they are. The earlier model stays in the series history.

## Scenes

Ask for several things together: “Tessa touches the Merlin in the hangar”. The chat puts copies of the saved models in one
scene, with a room, lights and a camera. People are simple figures without a face, which it can pose. They work small in a
picture, from behind or in shadow. Portraits and recognizable faces are beyond this method. For those, add a picture from elsewhere.

## Maps, emblems and blueprints

Ask for what is flat in the same way: “a star chart of the route”, “the emblem of the harbor guard”, “a blueprint of the Merlin with the engine and
the cockpit labeled”. The chat draws it as an SVG file and makes a picture of that. It needs no Blender unless it shows a model.

Flat drawings and models mix. A sheet can have views of your models from any side at one scale, as lines or in one of the
drawing styles, cut open to show the inside, with:

- labels whose lines end on the part they name,
- measurements and a ruler that come from the model, so they are right for it,
- other pictures of the series, text, frames and paper of any color.

A blueprint shows the same ship as your other pictures. After a change of the model, ask for the blueprint again: views, lines and numbers follow it.
Text in a drawing is small in a book, so look at the book preview before you export.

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
deleted with its page. `Pictures/<name>.blend` is the model that a picture was made from, or `Pictures/<name>.svg` the
drawing, and goes along with it. A drawing uses the saved models themselves, and the picture stays as it is when they change.

Everything is in the backup and on your other devices. When two devices changed the same picture or model, the
series uses the one that was backed up first, and the other is kept as *<name> - other version*. Delete the one
you don't want. For a model, **Use this version** puts it in the place of the first.
