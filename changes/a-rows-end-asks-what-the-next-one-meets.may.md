- **The end of a row can ask whoever did it what the next one would meet too, and count what comes of it.** It asks in one of two ways,
  where the line on a note stood: in the answer of `co finish` or in the notice of the last merge. It comes once for each row, wakes
  nobody and holds nothing back. A row that was given up asks nobody.
  - `asks` is for one sentence on what cost time or surprised there. `drafts` shows each line of the member's own summary on what was
    tried and failed, and asks nothing where there is none.
  - `co memory learned T-0001/Menu --body-file -` reads the sentence, or takes the number of a draft in place of the option, records it
    and asks what makes a note of it. `nothing` and a note's id are answers too. An answer for a row counts for its task, whose
    close then asks that member no more.
  - `[row_end]` of `build/memory.toml` says whom: `asks` and `drafts` are `"nobody"`, `"all"` or a list of names. Without it the line on
    a note stays for everybody. An older version of `co` refuses the table, so take it out before a step back.
  - `co settings check` refuses a name there that no member has.
  - While one of them names nobody, `build/unreleased.toml` needs an entry for it, `row_end.asks` or `row_end.drafts` of `memory.toml`.
