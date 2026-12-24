---
name: g1
description: How to write Rust with g1 (goosestack-1) and look things up with the `g1` command instead of reading its source. Read at the start of a session in a project that uses g1.
---

# Working with g1

g1 is a set of building blocks for Rust: small APIs, few dependencies, quick builds, the same on
Linux, macOS and Windows. Everything comes from the one crate `g1`. Its core is always there, at the
root; every other block is a Cargo feature and a module of the same name (`features = ["http"]`,
`g1::http`).

## Look things up with `g1`

Don't open g1's source, guides or examples as whole files. Ask for the part you need:

| You want | Run |
| --- | --- |
| something that does X, or replaces crate Y | `g1 search <words>` |
| what a block offers | `g1 docs ui` |
| an item: signature, fields, methods, traits | `g1 docs ui::TextField` |
| a guide, or one section of it | `g1 docs ui/controls`, `g1 docs ui/controls#<section>` |
| working code that uses an item | `g1 example ui::TextField` |
| the source of one item, private ones too | `g1 src ui::TextField::new` |
| the outline of a module, with line numbers | `g1 src ui::controls` |
| when to use what in a block, its pitfalls and internals | `g1 skill ui` |

- The answers come from the g1 checkout the project uses, so they match its version. Trust them over
  what you remember.
- Core items need no block: `g1 docs parallel_for`.
- A long answer ends with the command that prints the rest.
- Before using a block for the first time in a session, run `g1 docs <block>` once.

## Blocks

{blocks}
## House style

- No async: threads, `parallel_for!`, jobs and channels.
- Plain structs with public fields and `Default`; options structs instead of builders.
- Owned values and handles (`Pool`, `Handle`) instead of lifetimes and `Rc<RefCell<..>>`.
- Look for a g1 item before adding a crate or writing a helper: `g1 search <words>`.
- One small error enum per crate, declared with `g1::error!`.

`g1 skill writing-g1` has all the rules, with reasons.
{note}
