# The g1 command

`g1` (crate `g1-tool`, in `tool/`) answers questions about g1 with just the part that was asked for:
a signature, a section of a guide, one function's source. It is made for AI agents, for whom reading
a whole source file costs far more than the few lines they need from it.

## Running it

- In a g1 checkout: `cargo g1 docs ui`. It is built from the checkout, so nothing is installed.
- In a project that uses g1: `g1 docs ui`, after `cargo install --path <g1>/tool`, or
  `cargo install --git https://github.com/thomasgoossen04/g1.git g1-tool`.

An agent reads the output of `g1 skill` at the start of a session: it says what g1 is, lists the
blocks and explains the commands. It has the front matter of a skill, so
`g1 skill > .agents/skills/g1/SKILL.md` makes it one in any project.

## Commands

| Command | Prints |
| --- | --- |
| `g1 skill` | the skill for the start of a session |
| `g1 skill ui`, `g1 skill writing-g1` | the skill of a block or topic |
| `g1 docs` | every block, one line each |
| `g1 docs ui` | a block's overview, guides and public items |
| `g1 docs ui::TextField` | an item: docs, public fields, methods, traits, and where guides and examples use it |
| `g1 docs ui/controls`, `g1 docs ui/controls#textfield` | a guide, or one section |
| `g1 search <words>` | the items, guide sections and skills that match best, as commands to run |
| `g1 example ui::TextField` | functions in the examples and tests that use an item |
| `g1 example ui` | what the block's example shows, and its files |
| `g1 src ui::TextField::new` | the source of one item; private items work too |
| `g1 src ui::controls` | the outline of a module with line numbers |

Paths can be written as in code (`g1::ui::TextField`), and core's items need no block
(`g1 docs parallel_for`). A name that doesn't exist gives an exit code of 1 and the closest names.

An answer over 150 lines is cut off and ends with the command that prints the rest: `--from <line>`
goes on from there, `--all` prints everything.

## Which g1 it answers from

The checkout around the current folder; otherwise the one the Cargo project there depends on, as
`cargo metadata` reports it, so the answers match the version the project builds with; otherwise the
one the program was built from.

## How it reads the source

It scans the source files each time it runs, which takes less than a tenth of a second, so there is
no index that could be out of date. The scanner is written by hand: it splits a file into tokens,
reads the declarations and skips function bodies. That needs no parser crate or nightly compiler, and
it works on code that doesn't compile, which is common while an agent is changing it.

It follows `mod` and `use` as the compiler does, so an item is listed under every name a user can
write, also when it is re-exported from another block. Inside `g1::error!` and `g1::bitflags!` it
reads the declarations; what other macros generate is not shown.

For an item without a doc comment, a block's overview and the item's page say what the
"What's in it" table of the block's skill says about it.
