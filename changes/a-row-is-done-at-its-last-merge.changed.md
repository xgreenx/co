- **A row is done at the last merge of its requests,** and its points count from then on: its builder is free, and a row that
  waits for it goes on. Where a step that builds something is still open, its builder is asked first whether more comes.
  Rows that stand merged from before are done at the first pass. The last look goes on beside the done row: one that fails
  opens the row again, before all others, and `co look later` opens it for its builder.
- **`co look` with nothing after it lists each open look,** the oldest first: who has it, what it waits for, the day before
  which nobody looks, and how to see it.
