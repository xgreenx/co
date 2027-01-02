- **`review_compact_at` of `[common]` in `roles.toml` is the size at which a conversation that holds a review is compacted.** With
  a lower `compact_at` there, Claude Code shortens a conversation of work by itself, in the middle of a turn too, and `co hook
  compact` puts that off for one of a review.
  - Without the key a review keeps the size of `[common]`. One smaller than `compact_at` is refused.
  - `co hook settings` prints the `PreCompact` hook for it, and `co settings check` asks for that.
  - The hook counts what came into a conversation since its last call, such as a review that was laid there whole.
  - A session that started with a larger window is compacted between two turns, at the size that the settings name now.
  - A version before this one refuses `roles.toml` with the key: take it out before you go back to one.
