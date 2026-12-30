- **The hook after a tool call asks a daemon over a copy of a store only when something is new.** Such a daemon calls no reviewer,
  so it never knew who runs what, and each tool call asked it again. Every daemon now opens its mailroom knowing who works on
  which row.
