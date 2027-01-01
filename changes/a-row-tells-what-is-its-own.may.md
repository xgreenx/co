- **The owner's page can show at each row of a plan what is its own.**
  - `page.talk` asked with a `row` answers its notes, the questions about it with the owner's answers, what merged for it and its
    end too, no longer the comments alone. In the talk of the whole task each answer, note, question and end says its `row`.
  - A row's end is a new entry, `ended`: `done`, `dropped`, or `split` with the rows that go on with it, and the pull requests
    that merged for it. A row that is open again has none.
  - `page.waits` tells in `row` which row a question is about, and a task's decisions tell in `rows` which ones they hold for.
  - `page.mail` counts in `rows` what is unread at each row, those that ended too.
  - A day's merges stand at the last of them, so the day is unread again after a later one.
- **`co tell T-0001/Menu` tells the owner something about one row.** A name that the plan does not have is refused. An answer to why its
  time ran out is `co tell T-0001/Menu --part work`; `--row` is gone.
