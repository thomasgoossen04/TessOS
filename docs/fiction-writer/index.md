# Fiction Writer

Install Fiction Writer from **App Store → Discover → Creative & Media**. Launch it from the desktop
or run `tess-fiction-writer`. One series holds any number of stories in a shared world.

## Find your way

The app opens on your series. Pick one, or name a new one and choose **Create series**. A series
starts on its **Overview**, which lists unsaved pages and what you can make.

The trash button beside a series in the list moves it to the trash after asking, with its chat folder.
Exported books stay.
Restore both from the trash in Files to get everything back. An online backup stays as it is.

The sidebar stays the same wherever you are:

| Part | What it does |
|---|---|
| Arrow beside the name | Goes back to all series |
| **Overview** and **Story chat** | The start page, and the conversation with an AI |
| **Book and export** | How the finished book looks, and its PDF and EPUB files |
| **From the story chat** | What the AI proposed. These pages are outside the series until you save them, which takes them off this list |
| **Stories** | Each story with its chapters and plans. Click its name to fold it |
| **World**, **Characters**, **Series plans** | Pages that every story shares |
| Bottom row | Whether the series is backed up, and the backup settings |

The **+** beside a heading makes a page of that kind, and the one beside a story adds its next
chapter. Clicking a page opens it. A saved page shows formatted, and **Read** and **Edit** at the top
switch between that and its Markdown text. *Unsaved* marks a page with changes that
are not in the series. A search field appears once a series has eight pages.

While the AI writes, a bar at the bottom says so and has a **Stop** button. Other pages open when it is done.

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

The AI can make mistakes or add details, so read a draft before saving it. Leaving a page or closing
the window keeps unsaved text and notes in `.git/drafts.json`.

## Talk about your story

Open **Story chat**, choose **Pi · Tess**, **Codex**, **agy** or **Claude Code**, and choose
**Start a new chat**, or **Continue the last chat** to ask that program for the previous conversation
in this series. The chat stays open while you edit pages. **End chat** stops it.

Try “Planet ABC has no sunlight. Ask me about its inhabitants before you write a page about it.”
What the AI proposes opens beside the chat and changes while it works. Drag the divider for more room.
The [Code Preview plugin](../code/index.md#plugins) shows up to four live tabs.
**Open in editor** takes a proposal to its page, where you can change and save it.
Saving clears the proposal, unless the AI has changed it since you opened it.
**Discuss in chat** in the editor lets the AI read that page with its unsaved changes.

For a chapter, say what happens and ask for a brief. Read it beside the chat, choose who writes it
and choose **Write chapter**. The writer gets that brief directly, and its chapter opens in
another tab. Ask the chat to review it, or change the brief and write it again.

Ask the chat to change how the book looks too, such as “wider margins and a larger font, and show me
a page in the dark colors”. See [Make a book](#make-a-book).

### Programs and data

Install and sign in to the CLIs you use. Fiction Writer looks for `pi`, `codex`, `agy` and `claude`
in the same places as Code. Configure the local model in **Settings → AI** for Pi.
Fiction Writer gives [Pi](https://docs.earendil.com/pi/latest/models-configuration) its own
per-series model configuration and session directory. The other CLIs use their own accounts.
The CLI has its usual access to the computer and may send content to its provider. Review permission
requests and use a local Tess endpoint with Pi for local conversations.

The chat runs in `~/.local/share/tessos/fiction-writer/<series>/Desk`. This folder persists
outside the series repository. It contains copies of accepted pages in `Accepted/`, shared drafts
in `Working/`, and agent output in `Drafts/`, `Briefs/`, `Writer/` and `Pages/`.
`Taken/` keeps each proposal as it was when you opened it in the editor.
The AI can open a local preview by writing its relative path to `Open.txt` and close one
through `Close.txt`. A star closes all tabs. `Active.txt` points to the last shared page or writer output.
The folder separates proposals from Git history. It provides no process sandbox.

## Make a book

**Book and export** makes books out of saved pages. Every story with chapters is one, in the order of
the chapter titles. The world and character pages make a *world guide*. Unsaved text and plans stay out.

1. Choose the book, and set the paper, margins, fonts, spacing, headings, page numbers and colors on
   the left. The preview shows the real pages. Two of them lie open side by side when the window is wide.
2. Choose **Light PDF**, **Dark PDF**, **EPUB** or **Export all**. The files go to
   `~/Fiction/Exports/<series>/` and replace the ones from before. **Show files** opens the folder.

A chapter takes its title from the heading that starts its page, or else from the page's name:
`01 The Bar` becomes *The Bar* with a 1 above it. A line of `***` is a scene break. HTML comments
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
| `Export.txt` | A request, such as `book = Rain`, `formats = pdf-dark, epub, preview-light` and `pages = 5-8`. The app removes it when it starts |
| `Result.txt` | What was made, or which line is wrong. A layout with a mistake is not used |

Previews for the chat are pictures in `Pages/` that open beside it, at most four pages at a time.
`Layout.txt` is in the chat folder and so not in the backup.

## Choose the AI for a page

The **AI** section under your notes sets who does the work. The editor and writer each default to **Tess** at launch. Both use the [Tess assistant's model
settings](../agent/index.md). The editor handles worldbuilding, characters, plans, chapter briefs and
reviews. The writer runs only for chapter drafts and revisions.

Either role can use **Codex**, **agy** or **Claude Code**. Install and sign in to the corresponding
CLI (`codex`, `agy` or `claude`) so it is on the desktop session's PATH. Each uses its configured
model and account. For page actions a CLI receives the prompt and working text and can read a temporary copy of the
accepted series. Content may reach the provider and count toward usage. Keep both roles on Tess
with a local server for local writing. **Stop** cancels the work and keeps your text.

## Files and backup

Each series has its own Git repository under `~/Fiction/<series>/`. Chapter titles sort as text,
so use numbers like `01` and `02` for reading order.

| Page | File |
|---|---|
| World | `World/<title>.md` |
| Character | `Characters/<title>.md` |
| Series plan | `Plans/<title>.md` |
| Story plan | `Stories/<story>/Plans/<title>.md` |
| Chapter | `Stories/<story>/Chapters/<title>.md` |

Saving a changed page commits just that page. For a backup, choose **Set up a backup** at the bottom
of the sidebar, paste the SSH or HTTPS address of an empty repository and choose **Turn on**.
Check the repository's visibility first. Use Git credentials or an SSH agent and leave secrets out
of the address. This sets `origin` and sends the existing history. Each save pushes the series' main
branch to `origin/main`, while you keep working. When a push fails the sidebar says **Backup failed**,
the commits stay on disk, and the same dialog shows why, has **Back up now** and can change the address.
Resolve diverging histories with Git before retrying.
