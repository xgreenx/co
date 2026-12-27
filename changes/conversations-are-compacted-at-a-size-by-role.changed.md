- **`roles.toml` says at how many tokens a conversation is compacted.** `compact_at` of `[common]` holds for every session,
  and a role's own, a higher one, for the conversations of its members. `co hook settings` prints both parts for
  `.claude/settings.json`: the variable `CLAUDE_CODE_AUTO_COMPACT_WINDOW` in `env`, and a `PreCompact` hook,
  `co hook compact`, where a role has a size of its own. `co settings check` asks for them.
- **Without `compact_at` Claude Code decides, also for a member that `co` wakes.** Before, `co` compacted a wake at 350,000
  tokens. Name `compact_at = 350000` in `[common]` to keep that.
