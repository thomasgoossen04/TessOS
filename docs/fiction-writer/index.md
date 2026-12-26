# Fiction Writer

Install Fiction Writer from **App Store → Discover → Creative & Media**. Launch it from the desktop
or run `tess-fiction-writer`. One series holds any number of stories in a shared world.

## Direct a scene

1. Open or create a series. Choose **World**, enter *Planet ABC* and open the page.
   In Direction, write “ABC is dark and full of monsters. Leave the reason for the darkness unknown.”
   Choose **Draft**. Read the result and change any words or facts yourself.
2. To redirect the editor, replace the direction with “Keep the description short and remove the
   explanation of how the monsters hunt.” Choose **Revise**. **Undo AI** returns to the text before
   the last generated draft. **Discard** returns to the accepted page and clears its direction.
3. **Accept & save** makes the page a reference for the other agents. Use **+ New page** to
   describe a character or plan. A blank story name on a plan makes it apply to the whole series.
4. Choose **Chapter**, name the story and chapter, and give the beats in your own words.
   For example, “Mara enters the bar. The bartender calls her by her sister’s name. She gets angry
   and throws the first punch. End there. Close third person, past tense.”
   The editor prepares a brief. The writer uses the brief, direction and working text to draft prose.
5. **Review** asks the editor for feedback on continuity, English and adherence to your direction.
   It leaves the draft intact. Decide which suggestions to put into your next direction.

Agents can make mistakes or add details. Check the draft before accepting it. You can also write
and accept a page by hand. Switching pages or closing the window keeps the working text and direction
locally in `.git/drafts.json`. A dot marks a stored draft in the sidebar. Only accepted pages enter
the shared reference library.

## Choose agents

Editor and writer each default to **Tess** at launch. Both use the [Tess assistant's model
settings](../agent/index.md). The editor handles worldbuilding, characters, plans, chapter briefs and
reviews. The writer runs only for chapter drafts and revisions.

Either role can use **Codex**, **agy** or **Claude Code**. Install and sign in to the corresponding
CLI (`codex`, `agy` or `claude`) so it is on the desktop session's PATH. Each uses its configured
model and account. A CLI receives the prompt and working text and can read a temporary copy of the
accepted series. Content may reach the provider and count toward usage. Keep both roles on Tess
with a local server for local writing. **Stop agent** cancels generation and keeps your draft.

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

Accepting changed text commits just that page. For automatic backup, supply an empty repository's
SSH or HTTPS address under **Optional Git backup** and choose **Connect & auto-push**.
Check the repository's visibility first. Use Git credentials or an SSH agent and leave secrets out
of the address. Connecting adds `origin` and sends existing history if there are saved pages.
Each save pushes the series' main branch to `origin/main`. A failed push leaves the commits on disk.
**Sync** retries the push. Resolve diverging histories with Git before retrying.
