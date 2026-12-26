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

## Tools

| Tool | Command | What it does |
|---|---|---|
| `model_guide` | `tess-code model-guide` | Tells the agent how to make models and work on them with you |
| `model_run` | `tess-code model-run FILE SCRIPT` | Runs a Python script on a model, or starts one |
| `model_info` | `tess-code model-info FILE` | Lists parts and materials, and the part you chose |
| `model_look` | `tess-code model-look FILE [--part NAME] [--from SIDE]` | Makes a picture for the agent |
| `model_undo` | `tess-code model-undo FILE` | Takes back the last run |
| `model_export` | `tess-code model-export FILE TO` | Writes a GLB, glTF, FBX, OBJ or STL file |

- **A run changes all or nothing.** When a script fails, the model stays as it was.
- **A run is checked.** The agent hears which parts and materials changed, and what is wrong: parts that touch
  nothing, faces that are inside out, holes, points without a face, parts without a name or a material.
- **The last 30 versions** can be undone until the agent closes or starts a new conversation. Undoing is refused
  when you changed the model since, so it never takes away your work.
- **Scripts can do anything** that you can do on this computer, like the agent's own commands. That is why the
  agent's program asks before it runs one, undoes or exports, as it does for commands.
- Models and exports have to be in the project's folders.

**Agents see their models**, a switch under the plugin, gives the agent pictures of what it made, so that it
notices bad proportions before you do. Turn it off where agents shouldn't judge looks. They work from numbers
then.

## Rules of a project

The guide says how to work and nothing about style. What your models should look like, how large and detailed
they are, how they are named and where they are exported to belongs in the project's own files for agents.
