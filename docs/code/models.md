# 3D models

With the Models plugin, agents make 3D models together with you: you say what you want, the agent builds it, and
you turn it around beside the chat and say what to change. It is turned on for a project under **Folders and
files**, and agents that run already get its tools after they start again.

Models are made by [Blender](https://www.blender.org), which runs in the background for each change and never
opens a window. It has to be installed (`sudo pacman -S blender`). Looking at GLB, glTF, OBJ, STL and PLY files works
without it.

## Working on a model

A model is a `.blend` file in your project. The agent changes it with small scripts, and the page beside it shows
each new version without moving your view.

| To | Do |
|---|---|
| Turn it | Drag |
| Move it | Drag with Shift, or with the middle or right button |
| Come closer | Scroll |
| Choose a part | Click it. Its name and material show below, and the agent knows which one you mean by "this" |
| Write about the part | **Mention** puts its name in the agent's prompt; you write the rest and press Enter |
| See what is behind a part | Hide it with the eye. This changes only your view |
| Look from a side | **Front**, **Side** and **Top**; the last button shows all of it again |

The lines on the ground are a power of ten apart, such as 10 cm, with a brighter one after every ten. They fade
out around the model and where they come too close together to tell apart.

**You can edit the model in Blender too.** The agent is told what you changed by hand and keeps it. Blender
doesn't notice that a file changed, so load it again (File, Revert) after the agent changed it, and save before
you ask for the next change.

## What the page shows

Colors, metal, roughness, transparency, glow and pictures on surfaces, lit by a studio that turns with you, so
that metal always has something to mirror. It has no shadows and shows neither animations nor what a game's own
shaders add. It is drawn on the processor, so it looks the same on every computer.

Metal that is set only for Blender's solid view counts as metal, since models for games often leave the rest
to the game.

## Pictures of a model

Ask for a picture, such as “draw it in ink from the front left, with a wide lens”. The agent makes quick drafts first
and a final one when you like the view. The page of the model says how far a picture is and has **Stop**, and the picture
opens beside it when the [Preview plugin](index.md#plugins) is on.

| Style | What it is |
|---|---|
| `render` | The model with light and shadow, before a light wall |
| `ink` | Ink and white chalk on toned paper, with the lines it was constructed on |
| `pencil` | Graphite on white paper |
| `wash` | Thin ink lines and watered ink |
| `silhouette` | Its shape alone, to choose between rough ideas |

Blender renders with its Cycles engine, on the graphics card when it can and otherwise on the processor. For a drawing it also
tells for each pixel which way the surface faces, how far away it is and which part it belongs to. Code draws from that
by itself: lines where parts, folds and edges are, and hatching that runs along the surfaces. A model is drawn with its own
range of light and dark, so a black and a white one both get shade and highlights. The same model and settings give the same
drawing each time.

A draft takes seconds on a graphics card. Blender is stopped after 5 minutes for a draft and after an hour for a final picture.
The first picture takes up to a minute longer, while Blender prepares itself for the card.

## Scenes

One model can bring in copies of others, with a room around them, people, lights and a camera: “Tessa touches the ship in the
hangar”. The files of those models don't change, and a later version of one doesn't change the scene. People are simple
posable figures without a face. They work small, from behind or as a silhouette, and not as portraits.

## Drawings

Agents draw flat things as SVG files, and `model_render` makes a picture of those too: diagrams, maps, emblems, posters. In such a file
`<model>` puts in a view of a 3D model, so that you can ask for a blueprint: views from several sides at one scale, cut open where you
want, with lines to the parts, measurements and a ruler. Those come from the model, and a picture made again after a change has the new ones.

Blender tells where each part is and shows, without light. The lines become strokes of the drawing, sharp at any size. Views are kept in memory, so that
moving a label takes no time. Files that the drawing names have to be in the project's folders. Nothing is loaded from the internet.

## Tools

| Tool | Command | What it does |
|---|---|---|
| `model_guide` | `tess-code model-guide` | Tells the agent how to make models and work on them with you |
| `model_run` | `tess-code model-run FILE SCRIPT` | Runs a Python script on a model, or starts one |
| `model_info` | `tess-code model-info FILE` | Lists parts and materials, and the part you chose |
| `model_look` | `tess-code model-look FILE [--part NAME] [--from SIDE]` | Makes a picture for the agent |
| `model_undo` | `tess-code model-undo FILE` | Takes back the last run, or the last version of a picture |
| `model_render` | `tess-code model-render FILE [--to FILE] [--style STYLE] …` | Makes a [picture](#pictures-of-a-model) of a model or a [drawing](#drawings) as a JPEG or PNG file |
| `model_export` | `tess-code model-export FILE TO` | Writes a GLB, glTF, FBX, OBJ or STL file |

- **A run changes all or nothing.** When a script fails, the model stays as it was.
- **A run is checked.** The agent hears which parts and materials changed, and what is wrong: parts that touch
  nothing (unless the agent marked them as floating), faces that are inside out, holes, points without a face, parts without a name or a material.
- **The last 30 versions** can be undone until the agent closes or starts a new conversation. Undoing is refused
  when you changed the model since, so it never takes away your work.
- **Scripts can do anything** that you can do on this computer, like the agent's own commands. That is why the
  agent's program asks before it runs one, undoes, exports or makes a picture, as it does for commands.
- Models, exports and pictures have to be in the project's folders. A picture never replaces a file that the agent
  didn't make.

**Agents see their models**, a switch under the plugin, gives the agent pictures of what it made, so that it
notices bad proportions before you do. Turn it off where agents shouldn't judge looks. They work from numbers
then.

## Rules of a project

The guide says how to work and nothing about style. What your models should look like, how large and detailed
they are, how they are named and where they are exported to belongs in the project's own files for agents.
