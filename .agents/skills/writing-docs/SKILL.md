---
name: writing-docs
description: How documentation, app skills and comments are written in TessOS - docs describe what something is, why and how, never current state or plans; they live in a docs/ tree with an index.md per folder; every app has a skill kept current with each change, written so an AI on an installed TessOS can change the app; comments are minimal. Use before writing or changing docs, README, a skill, doc comments or code comments.
---

# Writing docs and comments

## Describe what is, never the current state

Every doc and comment describes the thing as it is: **what** it is, **why** it is done this way and
**how** to use it. Never status, progress, plans or history: no "currently", "for now", "not yet",
"planned", "new", "used to", no `TODO`/`FIXME`. Plans go in `PLAN.md`, history in commit messages.
`docs/architecture.md` is the one place where decided-but-unbuilt design is written, as the design.

## Comments in code

Follow g1's rules (`cargo g1 skill writing-docs`): a `//!` overview at the top of
each file, `///` on items only when the name and signature don't say enough, no other comments except
`// SAFETY:` above `unsafe` blocks.

## Docs live in `docs/`

```
docs/
├── index.md          # one line per page and folder
├── architecture.md   # the design and every decision
├── g1-wishlist.md    # larger g1 changes TessOS wants
├── <app>/            # one folder per app, named like crates/<app>
│   └── index.md
├── iso/              # topics that are not one app: the ISO, packages, the base system
└── repo/             # how the repository works, for people
```

- Every folder has an `index.md` listing its pages and subfolders with a one-line summary each. Keep
  it current when you add, rename or remove a page.
- One topic per page, named in `kebab-case`. A page starts with a `#` title and one or two sentences
  on what it covers. Link instead of repeating; each fact has one home.
- Change the docs in the same commit as the behaviour they describe.

g1's docs and skills are in `g1/docs/` and `g1/.agents/skills/`, and describe g1 without TessOS.

## App skills

Every app `tess-<app>` has `.agents/skills/tess-<app>/SKILL.md`. These skills ship with the source on
every installed TessOS, where the AI reads them before changing an app for its owner. So write them
for an agent that has the source and the skill, but not this repo's history:

- **Front matter**: `name: tess-<app>`, and a `description` saying what the app does and "Use when
  using or changing anything in crates/<app>".
- **What's in it**: the modules, one line each on what they are for, and the docs page.
- **How it's built**: the structure, the config and state files it reads and writes, how it talks to
  other TessOS parts, and the invariants a change must keep.
- **Changing it**: how to build, test and install a changed version, the pitfalls met so far, and what
  a change must also touch.

Don't repeat `docs/`: link to it. Keep it current in the same commit as every change to the app.
