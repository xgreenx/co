- **`expected.toml` has two new kinds of line, and the numbers of one company leave `co settings check`.** `[[size]]` says how
  many bytes texts may have together, or each part that a pattern finds in them; `"named-by-templates"` stands for the
  documents that the agent files' templates name. `[[same]]` says that a short text has each part of a long one, in its
  order. Without them the check asks no length and compares no texts: until now it asked both of `docs/rules.md` and
  `docs/flow-steps.md`.
- **`[gate.merge.admin_code]` goes.** `co` never used it. While the key stands in `approvals.toml`, each merge is the
  owner's, as with any key that `co` does not know: take it out before you update.
