# Changes

What each version changes for a company, and what the company has to do. `co --version` prints the number of yours.

The middle number grows when a company has to do something: a settings file, a command or a stored line it relies on has changed or gone. The last one grows for all else.

## 0.2.0

The first version with a number of its own. "Before" means a program built from the source until 23 December 2026.

**What you have to do**

- **Read the licence.** `co` is source-available under the [Functional Source License 1.1](LICENSE.md). You may use it, also at work, change it and pass it on. You may not offer it to others in a commercial product or service that takes its place or does much the same. Two years after a version comes out, that version is also under Apache 2.0.
- **Put your settings beside the program.** `co` reads them when it starts, from the file that has its name and `.toml`; before, they were built in. In your company's folder: `ln -s ../build/company.toml bin/co.toml`, then `bin/co settings`, which names the first setting that is wrong. A program without that file serves the company it was built with.
- **Place your tasks anew.** `co task rank` is gone, and old ranks are read no more. A task stands on one of three orbits: `co task move <task> now|next|later`. In `co task list --json`, `orbit` and `placed` stand in place of `rank`.

**What you may add,** each with an example in the sample's `build` folder

- `[[gate.merge.marked]]`, `[[gate.merge.asked]]` and `[[gate.merge.reasons]]` in `approvals.toml`: which files the owner merges and which the company does, after whose check.
- `page.toml`: what the owner's page never shows. Without it the page gets no answer.
- `buttons.toml`: what each button of that page does, in a sentence.
