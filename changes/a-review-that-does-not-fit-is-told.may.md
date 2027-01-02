- **A review that does not fit into its chat is told.** Where `co` lays a review that fills the chat, the message that starts the
  reader gives its size in tokens, as Claude's API counts them, the size at which Claude Code shortens a chat, and the largest kinds
  in it. The lead of the task hears the same. Nothing of the review is left out.
  - The count is free and runs no model. It goes the way of `[claude.env]`. Where nobody counts, the size is told in characters.
- **A verdict says what it rests on.** Where the chat was shortened after the change was laid in it, `co verdict` says so to its
  writer and to the lead, and the verdict says it in the thread, in `co pr state` and in the task's `status.md`. The same stands
  there where a part of the change was never read.
- **A long conversation is shortened before its chat leaves it.** One that was stored past the size of its role came back as long,
  and its first turn ran in all of it.
