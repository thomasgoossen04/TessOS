---
name: planning
description: How PLAN.md works in TessOS - a rolling queue of work. Read when picking up a task, finishing one, or when new work is planned. Finished items are removed and new ones are added in the same commit as the work.
---

# Planning

`PLAN.md` is a **rolling queue**, not a design document. It only holds work that hasn't been done.

## The shape of an item

```
### Short title
Why it matters, in one or two sentences.
- **Done when:** something checkable (a command that passes, a VM test, what the human sees).
- **Needs:** earlier items or g1 wishlist entries it waits on (leave out if none).
```

Don't add items that only verify finished work, such as "check X in the VM". Verification belongs in
the **Done when** of the item that builds it. When the work is finished but the human still has to
check it, remove the item and tell them what to run and what they should see.

Items are ordered: the top of **Queue** is next. **Blocked** holds items waiting on something
outside the agent's reach (the human, or a larger g1 change they have not agreed to). **Later**
holds ideas that aren't ordered yet. **Open questions** holds decisions for the human.

## Taking work

Take the top item of Queue unless the human names another. If it turns out to be too big for one
task, split it into several items in `PLAN.md` first, commit that, then start the first one.

## Finishing work

In the same commit as the last piece of the work:

1. **Remove** the finished item from `PLAN.md`. Don't keep a done list; git history is the record.
2. If the work settled a design question or changed how something works, update
   `docs/architecture.md` (and the topic's page in `docs/`) so it describes the system as it is now.
3. **Add** anything you discovered that needs doing as a new item, in the right place in the order.
   Follow-up work you are leaving behind goes in as an item, never as a TODO in code.
4. If the work built something from `docs/g1-wishlist.md`, remove it there. If it needs a larger g1
   change, add that to the wishlist and put the item that waits for it under Blocked (see `using-g1`).

## Open questions

When an item needs a decision only the human can make, add it to Open questions and tell them. Once
it's answered, record the answer in `docs/architecture.md` and remove the question.
