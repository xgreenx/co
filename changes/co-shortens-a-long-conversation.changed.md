- **A role's `compact_at` in `roles.toml` may be lower than that of `[common]`.** `co` then has the plugin that delivers messages
  compact each conversation of the role that is longer, between two turns, whatever messages or asks are open.
  - `co msg prompt --clears <conversation>` prints `compact` in place of `clear`. It is empty: the summary is Claude Code's own.
  - `co msg shortened` tells the daemon what became of it, which logs the size before and after, or why it was refused.
  - `[leads]` in `fresh.toml` has no effect any more: a team lead's conversation is no longer ended for an empty one.
  - A version before this one refuses `roles.toml` with a lower size: take it out before you go back to one.
