- **Every list says whose move a pull request waits for by one rule, in the same words.** `co task list` and
  `co task show` take the daemon's judgement, as the page does, and else what the thread tells: "its author: make the
  changes that are asked for", where they said "author". `status.md` and a merge without GitHub go by the thread. The page
  counts the approves that a merge of the base carries.
- **The document of `co task list --json` has version 2.** A pull request has its `state` and its `mover`, as
  `{"author": "answer"}`. Its `turn` is `null` once it is merged or closed, and holds what the thread `asks` in place of
  `who`. `co usage --json` refuses a kept document of version 1: print it anew.
