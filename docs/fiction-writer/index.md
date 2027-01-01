# Fiction Writer

Install Fiction Writer from **App Store → Discover → Creative & Media**. Launch it from the desktop
or run `tess-fiction-writer`. One series holds any number of stories in a shared world.

## Find your way

The app opens on your series. Pick one, or name a new one and choose **Create series**. A series
starts on its **Overview**, which lists unsaved pages and what you can make.

**Import a series** brings one over from another device. See [Write on several devices](#write-on-several-devices).

The trash button beside a series in the list moves it to the trash after asking, with its chat folder.
Exported books stay.
Restore both from the trash in Files to get everything back. An online backup stays as it is.

The sidebar stays the same wherever you are:

| Part | What it does |
|---|---|
| Arrow beside the name | Goes back to all series |
| **Overview** and **Story chat** | The start page, and the conversation with an AI |
| **Book and export** | How the finished book looks, and its PDF and EPUB files |
| **Art** | The [pictures and 3D models](art.md) of the series |
| **From the story chat** | What the AI wants to change, marked *Add?*, *Change?* or *Delete?*, its proposals, and the models and pictures it makes. Nothing here is in the series until you allow or save it |
| **Stories** | Each story with its chapters and plans, in [groups](#group-chapters-into-arcs-and-phases) that fold |
| **World**, **Characters**, **Series plans** | Pages that every story shares. Click a heading to fold it |
| Bottom row | Whether the series is backed up, and the backup settings |

The **+** beside a heading makes a page of that kind, and the one beside a story adds its next
chapter. Clicking a page opens it. A saved page shows formatted, and **Read** and **Edit** at the top
switch between that and its Markdown text. **Changes** joins them once a saved page has [unsaved
changes](#see-what-changed). *Unsaved* marks a page with changes that
are not in the series. A search field appears once a series has eight pages.

### Switch between tabs

Everything you open gets a tab at the top: pages of the series, and briefs, proposals and previews of the
story chat. Click a tab to go from a brief to a world page and back. A page has one tab, also when the chat
shows it. Turn the wheel over the tabs or drag the bar below them to see the rest. A formatted page stays
where you scrolled.

The cross closes a tab and nothing else: the page or file stays in the sidebar, with its unsaved text.
When more than 64 files of the chat are open, the oldest closes.

### Fold long lists

Click a story, a group or a heading to fold it or open it. The number beside it says how many pages it
holds, and reads *Unsaved* when it is folded and hides a page with unsaved text. The chapters of a story with more
than 20 pages are in blocks, such as *Chapters 1–20*, and its plans in **Plans**. These start folded, and so
do **World**, **Characters** and **Series plans** with more than ten pages.

Opening a page from somewhere else unfolds its place and scrolls to it. A search looks in everything.
The app remembers what is folded for each series, on this device.

### Group chapters into arcs and phases

Ask the [story chat](#talk-about-your-story), such as “Group the chapters by phase, with the arcs inside
them”. It reads the chapters and plans, asks where an arc starts when that is unclear, and the sidebar shows the groups
at once. Groups can hold plans, characters and world pages too, and a group can hold groups, three deep. What is
in no group shows below them. The pages themselves don't change, so there is nothing to allow.

The groups are `Groups.txt` in the series folder, with one commit for each change, so they are in the
backup and on your other devices. They follow renamed and deleted pages:

```
# Stories/Rain
## Phase One
### The Bar
- 1-12
- The Bar
## Phase Two
- 13-
# Characters
## The crew
- Mara
```

`- 1-12` takes the chapters with those numbers, and `- 13-` every one from 13 on, so a new chapter joins
by itself. Other lines are titles of pages. `Plans/The Bar` is the plan when a chapter has the same title.
A page in a group and in one inside it shows in the inner one. The chat edits a copy in its folder. A copy with a mistake
is not used, and `Result.txt` tells the chat which line to correct.

Right-click a page to rename or delete it or to add it to the [prelude](#set-a-prelude-for-every-brief), a story to number its chapters or delete plans, and a proposal
to dismiss it. See [Rename, number and delete pages](#rename-number-and-delete-pages).

While the AI works, a bar at the bottom shows who is doing what, for how long, and has a **Stop** button.
It says when the AI thinks, which page it reads and how many words it has written. A chapter takes two
steps: the editor prepares the scene, then the writer writes it. Meanwhile you can open every other page to
read. **Edit** on such a page works once the AI is done.

The text appears on the page as the AI writes it, and feedback below your notes. The page follows the newest
line until you scroll up. Your own text stays until the AI is done, and **Stop** keeps it. Elsewhere, such
as in the story chat, the bar shows the newest words. Codex gives its text only when it is finished.

## Write a page

1. Choose **+** beside **World**, enter *Planet ABC* and choose **Create page**. Under **Ask the AI**,
   write “ABC is dark and full of monsters. Leave the reason for the darkness unknown.” and choose
   **Write a draft**. Or write the page yourself.
2. Change any words or facts. To have the AI do it, replace your notes with “Keep the description
   short” and choose **Revise page**. **Undo the AI’s change** brings back the text from before.
3. **Save to series** (Ctrl+S) makes the page part of the series, where the AI reads it as fact.
   **Discard changes** goes back to the saved page, after asking.
4. For a chapter, give the events in your own words: “Mara enters the bar. The bartender calls her by
   her sister’s name. She throws the first punch. End there. Close third person, past tense.”
   The editor prepares the scene and the writer turns it into prose.
5. **Get feedback** comments on continuity, English and your direction, and leaves the text alone.

When the AI has something to tell you, such as a page it could not read, it shows as a note in the bar at the
bottom or below your notes. It is never part of the page.

The AI can make mistakes or add details, so read a draft before saving it. Leaving a page or closing
the window keeps unsaved text and notes in `.git/drafts.json`.

**Add picture** below the text puts a [picture](art.md) on the page, with a caption and a size.

### See what changed

**Changes** at the top of a page compares its unsaved text with the saved page, whether you, the AI or
another device made the difference. Added words are green and underlined, removed words red and struck
through, and a line marks each paragraph with a change. Longer stretches without changes are folded. The line
below counts the words. The comparison shows the Markdown text, so changed marks such as `*` are visible too.

## Set a prelude for every brief

Right-click a saved page and choose **Add to prelude**, for a page on the writing style, the voice or
anything else the writer should always know. The writer gets these pages in full before every brief,
whether the brief comes from the story chat or from the editor. The sidebar marks them *Prelude*, and
the writer's settings and each brief list them. **Remove from prelude** takes a page out.

The saved text is what goes to the writer, so save a change before you write the next chapter. A page
is not attached to its own chapter. The editor, feedback and pages other than chapters don't get the
prelude. It belongs to the whole series, follows renamed pages and is backed up with it, as
`Prelude.txt` in the series folder.

## Rename, number and delete pages

Right-click a page in the sidebar and choose **Rename…** or **Delete…**. The dots beside a story open its
own menu.

- **Rename…** changes the name of the file. The text, its history, unsaved changes and the chat's
  proposals and drafts for the page keep together, and links to it from other pages follow. A name that
  another page has is refused.
- **Delete…** asks first. The saved text stays in the series history. Unsaved text and notes don't, and
  the question says so when there are any.
- **Number chapters…** on a story lists chapters and plans that spell their number, such as *Chapter One*
  or *Chapter 12*, and puts it in front: *01 - Chapter One*. Untick what should keep its name.
- **Delete chapter plans…** on a story lists its plans to tick. **Select plans of saved chapters** ticks
  the ones whose chapter, by number or name, is in the series.

Chapters and plans are listed, and chapters come in the book, by their number, whether it is `2`, `02` or
*Chapter Two*. Those without a number come last. A new chapter is called after the next one, such as
*11 - Chapter Eleven*, and a title of your own without a number gets the number in front.

Each change is one commit. To bring back a deleted page, find that commit in the series folder with
`git log --diff-filter=D --name-only` and take the file from the one before it:
`git restore --source=<commit>~1 -- "<path>"`. Then open the series again and save the page.

## Talk about your story

Open **Story chat**, choose **Pi · Tess**, **Codex**, **agy** or **Claude Code**, and choose
**Start a new chat**, or **Continue the last chat** to ask that program for the previous conversation
in this series. The chat stays open while you edit pages. **End chat** stops it.

**Pin beside pages** keeps the running chat on the left of the overview, your pages and the book, where
it is in **Story chat** too, so clicking a page doesn't hide or move it. Drag the divider to share the width. On a page, **Story chat** and
**Ask the AI** at the top of that side switch between the chat and the page actions. **Full view** goes
to the whole chat with its proposals, and reads **Answer the AI** when it asks about a change. **Unpin**
lets the chat go again. The app remembers the pin.

Try “Planet ABC has no sunlight. Ask me about its inhabitants before you write a page about it.”

### Let the chat change your series

The AI in the chat can write, edit and delete every page: chapters, world, characters and plans. Ask for it
in your own words, such as “Make Mara older everywhere” or “Write the next chapter”. Each page it touches
opens beside the chat, with added and removed words marked, and your series stays the same until you answer:

| Button | What it does |
|---|---|
| **Allow** | Saves the page to your series, or deletes it |
| **Don’t allow** | Leaves the page as it was. The AI's version is kept in `Taken/Accepted/` |
| **Edit first** | Opens the AI's version in the editor as unsaved text |
| **Allow all** | Saves every new and changed page. Deleting is asked page by page |
| **Later** | Closes the question. It waits in the sidebar, also when you close the app |

Unsaved text of yours in the same page stays, and gets the AI's changes where both fit together. When you
both changed the same part, yours is kept as unsaved text and a message names the page. The program in the
chat can ask for its own permission too, before it writes a file. That one is about its copy of the pages.

### Proposals

The AI can also show a version that isn't meant for the series yet, such as two openings to choose from.
It opens beside the chat and changes while the AI works. Drag the divider for more room.
Each one has a [tab](#switch-between-tabs), and the [Code Preview plugin](../code/index.md#plugins) shows it.
**Save to series** saves a proposal or a written chapter as it is. Unsaved text of yours in that page stays.
**Open in editor** takes it to its page, where you can change it first.
Saving clears the proposal, unless the AI has changed it since you opened it.
**Discuss in chat** in the editor lets the AI read that page with its unsaved changes.

To have the writer write a chapter, say what happens and ask for a brief. Read it beside the chat, choose who writes it
and choose **Write chapter**. The writer gets that brief directly, and its chapter opens in
another tab, where **Save to series** keeps it at once. Ask the chat to review it, or change the brief and write it again.

A new chapter that the AI proposes gets a number in front of its name when it has none.

Ask the chat to rename pages, or to delete many at once, such as “the plans of finished chapters can go”. It lists the
changes in a file that opens beside the chat. **Review changes** shows each one with a tick, and nothing
happens until you accept. **Dismiss**, on a right-click in **From the story chat**, takes a proposal off
the list and keeps it in `Taken/`.

Ask the chat to change how the book looks too, such as “wider margins and a larger font, and show me
a page in the dark colors”. See [Make a book](#make-a-book).

### Check a chapter for mistakes

Tick **Check for mistakes afterwards** before **Write chapter**, or under **Ask the AI** on a chapter, and a new
session of the writer's AI looks at the chapter once it is written. It compares it with the earlier chapters,
characters and world, and lists contradictions, characters who act unlike themselves, slips in time or point of view,
and parts of the brief that were missed, each with the page that shows it. It changes nothing.

Beside the chat, **See the check** below the chapter opens the list, and the chat can read it too, so you can say “correct 1 and 3”.
On a page it shows below your notes. You can read the chapter while the check runs, and **Stop** ends only the check.
The check costs about as much usage as another session that reads your series, so it is off until you tick it,
and off again when the app starts. It can be wrong or miss something.

### Programs and data

Install and sign in to the CLIs you use. Fiction Writer looks for `pi`, `codex`, `agy` and `claude`
in the same places as Code. Configure the local model in **Settings → AI** for Pi.
Fiction Writer gives [Pi](https://docs.earendil.com/pi/latest/models-configuration) its own
per-series model configuration and session directory. The other CLIs use their own accounts.
The CLI has its usual access to the computer and may send content to its provider. Review permission
requests and use a local Tess endpoint with Pi for local conversations.

The chat runs in `~/.local/share/tessos/fiction-writer/<series>/Desk`. This folder persists
outside the series repository. It contains a copy of the series in `Accepted/`, which the AI edits, shared drafts
in `Working/`, and agent output in `Drafts/`, `Briefs/`, `Writer/`, `Checks/`, `Changes/` and `Pages/`.
`Taken/` keeps each proposal as it was when you opened it in the editor, dismissed ones, and the proposals
and drafts of deleted pages. A file in `Changes/` has a line for each page:

```
- rename Stories/Rain/Chapters/Chapter One.md -> 01 - Chapter One
- delete Stories/Rain/Plans/Chapter One.md
```

The AI can open a local preview by writing its relative path to `Open.txt` and close one
through `Close.txt`. A star closes all tabs. `Active.txt` points to the last shared page or writer output.
`Answers.txt` tells the AI what you allowed, and `Groups.txt` has the [groups of the sidebar](#group-chapters-into-arcs-and-phases). The folder separates its changes from Git history. It provides no process sandbox.

## Make a book

**Book and export** makes books out of saved pages. Every story with chapters is one, in the order of
the chapter numbers. The world and character pages make a *world guide*. Unsaved text and plans stay out.

1. Choose the book, and set the paper, margins, fonts, spacing, headings, page numbers and colors on
   the left. The preview shows the real pages. Two of them lie open side by side when the window is wide.
2. To make a book of some chapters only, set **From chapter** and **To chapter**. It is titled and
   saved as, for example, *Rain - 33 to 41*. Chapters without a number stay out of it. These menus
   are there for a story with two or more numbered chapters.
3. Choose **Light PDF**, **Dark PDF**, **EPUB** or **Export all**. The files go to
   `~/Fiction/Exports/<series>/` and replace the ones from before. **Show files** opens the folder.

A chapter takes its title from the heading that starts its page, or else from the page's name:
`01 - The Bar` becomes *The Bar* with a 1 above it. A line of `***` is a scene break. HTML comments
(`<!-- -->`) stay out of the book.

**Mirror for two-sided print** swaps the inside and outside margins on left pages. Use it with
**right page** for chapters when the book is printed and bound. **Undo change** goes back to the layout
from before the AI changed it or you reset it.

An EPUB has no pages, so paper, margins, page numbers and colors do nothing there. The reading app also
picks the font, its size and light or dark. The EPUB takes over spacing, indents, justification,
hyphenation, headings, the scene break and the contents.

[typst](https://typst.app) sets the PDFs and the preview. It brings the font Libertinus Serif, and any
installed font works. The fonts are embedded in the PDF. The layout belongs to the whole series.

### For the AI in the chat

The chat controls the same things through files in its folder, so it works with every program:

| File | What it does |
|---|---|
| `Layout.txt` | Every setting, with a comment that says what it may be. A change is used at once |
| `Fonts.txt` | The fonts there are |
| `Export.txt` | A request, such as `book = Rain`, `formats = pdf-dark, epub, preview-light` and `pages = 5-8`, and `chapters = 33-41` for a part of a story. The app removes it when it starts |
| `Result.txt` | What was made, or which line is wrong. A layout with a mistake is not used |

Previews for the chat are pictures in `Pages/` that open beside it, at most four pages at a time.
`Layout.txt` is in the chat folder and so not in the backup.

## Choose the AI for a page

The **AI** section under your notes sets who does the work. The editor and writer each default to **Tess** at launch. Both use the [Tess assistant's model
settings](../agent/index.md). The editor handles worldbuilding, characters, plans, chapter briefs and
reviews. The writer runs only for chapter drafts and revisions.

Either role can use **Codex**, **agy** or **Claude Code**. Install and sign in to the corresponding
CLI (`codex`, `agy` or `claude`) so it is on the desktop session's PATH. Each uses its own account.

Under each role on one of these, **Model** and **Effort** set what it runs, also beside a brief in the
story chat. **Default** leaves it to the program's own settings. **Model** lists what the program
offers. Claude Code names no list, so it offers the latest Fable, Opus, Sonnet and Haiku. Choose
**Another model…** to type an exact name, such as one with a version. The names of agy's models include
their effort, so **Effort** shows for agy only with **Default** or a typed name. Each role remembers its
choice for each program until the app closes. Tess runs the model chosen in **Settings → AI**.

For page actions a CLI receives the prompt and working text and can read a temporary copy of the
accepted series. Content may reach the provider and count toward usage. Keep both roles on Tess
with a local server for local writing. **Stop** cancels the work and keeps your text.

## Files and backup

Each series has its own Git repository under `~/Fiction/<series>/`. Chapter files
start with their number, such as `01 - Chapter One.md`, so other programs list them in reading order too.

| Page | File |
|---|---|
| World | `World/<title>.md` |
| Character | `Characters/<title>.md` |
| Series plan | `Plans/<title>.md` |
| Story plan | `Stories/<story>/Plans/<title>.md` |
| Chapter | `Stories/<story>/Chapters/<title>.md` |
| Picture | `Pictures/<name>.jpg` or `.png` |
| What a picture was made from | `Pictures/<name>.blend` or `.svg` |
| 3D model of a page | `Models/World/<title>.blend` or `Models/Characters/<title>.blend` |

Saving a changed page commits just that page. For a backup, choose **Set up a backup** at the bottom
of the sidebar, paste the SSH or HTTPS address of an empty repository and choose **Turn on**.
Check the repository's visibility first. Use Git credentials or an SSH agent and leave secrets out
of the address. This sets `origin` and sends the existing history. Each save pushes the series' main
branch to `origin/main`, while you keep working. When a push fails the sidebar says **Backup failed**,
the commits stay on disk, and the same dialog shows why, has **Back up now** and can change the address.

### Write on several devices

1. On the first device, set up a backup as above.
2. On the other one, choose **Import a series** in the list of series, paste the same address and choose
   **Import**. The name is taken from the address, and you can change it.

The import brings the pages and their history. After that, both devices send what they save, and bring in
what the other saved when you open the series, save a page or choose **Back up now**. While the AI writes,
pages from elsewhere wait until it is done.

Changes to different paragraphs of a page are put together. When both devices changed the same part, the
series gets the page that was backed up first. The other one stays on its device as unsaved text, and a
message names the page. **Changes** shows how it differs. Save it to use it instead, or discard it. A page that one device deleted and the other changed stays.

Unsaved text, notes, the story chat and the layout of the book stay on their own device. A repository
can be imported when its `main` branch has pages in the folders of the table above. A repository with
another series is refused as a backup.
