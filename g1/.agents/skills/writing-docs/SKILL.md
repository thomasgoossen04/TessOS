---
name: writing-docs
description: How documentation, crate skills and comments are written in g1 - docs describe what something is, why it is done this way and how to use it, never current state or plans; they live in a namespaced docs/ tree with an index.md per folder; every building block has a skill in .agents/skills/g1-<block>/ kept current with each change; code comments are kept to a minimum (a //! file overview and /// on items only when needed). Use before writing or changing docs, README, a crate skill, doc comments or code comments, and before finishing any change to a crate.
---

# Writing docs and comments

## Describe what is, never the current state

Every piece of documentation, and every comment, describes the thing as it is: **what** it is,
**why** it is done this way, and **how** to use it (where that applies). Write as if it has always
been like this.

Never write about status, progress, plans or history:

- no "currently", "for now", "at the moment", "still", "not yet", "planned", "coming soon", "WIP";
- no `TODO`, `FIXME` or "temporary" notes;
- no "new", "changed from", "used to", "was rewritten", "since version x";
- no descriptions of what the code doesn't do yet.

Plans and open work belong in your report to the human, and history belongs in commit messages.
If something is temporary in the code, make the code say so in a way a tool enforces (for example
`#[expect(lint)]`, which fails the check once it is no longer needed), not in a comment.

## Comments in code

Keep comments to a minimum. Code says what it does through its names and structure; when it needs a
comment to be understood, first try better names or smaller functions.

- **Top of the file:** a `//!` comment with a short, high-level explanation of what the file is
  for and how its parts fit together. In `lib.rs` it is the crate overview: a few lines, then a pointer
  to the crate's folder in `docs/` when there is more to say.
- **On items** (functions, structs, enums, fields, traits, macros): a `///` comment **only when it is
  needed**, i.e. when the name and signature don't already say what the item is and how to use it:
  units, invariants, what an error case means, a non-obvious side effect, a platform-only field.
  `/// Returns the length.` on `fn len()` is noise; leave it out.
- **No other comments**: no comments inside function bodies, no commented-out code, no section
  banners. The one exception is a `// SAFETY:` comment above each `unsafe` block (see `writing-g1`).

## Docs live in `docs/`

Explanations longer than a doc comment (design, rationale, guides, how blocks fit together) go in
Markdown under `docs/`, organized as a tree that can be read from the top down:

```
docs/
├── index.md                 # one line per folder: what it covers
├── core/                    # one folder per crate, named like crates/<block>
│   ├── index.md             # what the block is, why it exists, one line per page below
│   ├── parallel-for.md
│   └── arenas.md
├── gpu/
│   ├── index.md
│   ├── shaders.md
│   └── backends/            # a topic with several pages gets its own folder + index.md
│       ├── index.md
│       └── metal.md
└── repo/                    # how the repository works: tooling, layout, conventions for people
    └── index.md
```

- Every folder has an `index.md` listing its pages and subfolders, each with a one-line summary.
  Keep it up to date whenever you add, rename or remove a page: it is how agents and people find
  things without opening every file.
- One topic per page, named after the topic in `kebab-case`. Folders follow the crate names, then
  the topic structure; no folders by document type (`guides/`, `reference/`).
- A page starts with a `#` title and one or two sentences saying what it covers. Then: what it is,
  why it is designed this way, how to use it, with short examples.
- Link between pages with relative links instead of repeating content. Each fact has one home.
- When you change behaviour, change the docs that describe it in the same commit.

### Examples in docs compile

Rust code blocks in `docs/` pages are doc tests. Include each page in its crate once, in `lib.rs`:

```rust
#[cfg(doctest)]
#[doc = include_str!("../../../docs/core/parallel-for.md")]
struct DocsParallelFor;
```

Mark blocks that aren't meant to compile as `text` (or `rust,ignore` with a reason in the
surrounding prose).

## The `g1` command shows all of this

`g1 docs`, `g1 search` and `g1 skill` (see the `g1-tool` skill) print doc comments, guides and skills
to agents in small parts. The first sentence of a doc comment, page or section is its one-line
summary there, so make it say what the thing is for. Tests of `g1-tool` fail when a `g1::..` path in
a guide or skill names something that doesn't exist.

## Crate skills

Every building block `g1-<block>` has a skill in `.agents/skills/g1-<block>/SKILL.md`, written for
agents who use the block from other code or change it. The block's `-macros` crate is part of its
skill; the umbrella `g1` crate has none (wiring it is in `new-building-block`). `cargo xtask check`
fails when a block has no skill.

**`docs/` explains the block to anyone; the skill tells an agent how to work with it.** Don't repeat
what the docs say: link to the page. A skill holds:

- **Front matter**: `name: g1-<block>`, and a `description` that names what the block provides and
  says when to use the skill ("Use when using ... or changing anything in crates/<block>").
- **What's in it**: a table of the public items in groups, with what each is for under `For`. The
  `g1` command shows that text for items without a doc comment, so write names in backticks.
- **When to use what**: which item to reach for in which situation, and what it replaces.
- **How it's built**: the layout, the internal design and the invariants code relies on (`unsafe`
  soundness arguments, determinism guarantees, hidden items that macros expand to), so a change
  doesn't break them.
- **Changing it**: the pitfalls met so far, how to test it, and what a change must also touch.

**Keep it current.** A commit that changes a block's public API, behaviour or internals updates its
skill in the same commit, as it does the docs. When you learn something the hard way while working
on a block (a pitfall, a test that misleads, an invariant that isn't obvious), add it to the skill
before you finish. Skills follow the same rule as docs: describe what is, never history or plans.

## What stays out of `docs/`

- `README.md` at the root: the front page for people (what g1 is, how to start).
- `AGENTS.md` and `.agents/skills/`: how agents work in this repo and with each block (see crate
  skills above), not what the framework is.
