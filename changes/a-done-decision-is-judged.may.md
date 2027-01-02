- **The daemon has each of the owner's decisions judged once it is done:** one call to the model, without a tool and without the
  prompt cache, says whether somebody can use it again. `[decided]` in `build/reader.toml` turns it on, with the moment `from` which
  decisions count and the most `dollars` that one judgement may cost, out of `dollars_a_day`. Without the table none is judged.
  - One that holds until another replaces it is judged as it is recorded, any other once it is over. One that was replaced is not.
  - A yes waits as a note by `judge` for the notes' reader. A no stands in the decisions log, with its reason.
  - Members' notes go first: a decision is judged only while no note is due.
  - None of a task in `closed` of `build/notes.toml` is judged, nor one that names such a task or holds a key.
  - `co decision add`, `sort` and `end` end the note that was made of a decision they replace, change or end. So do words
    that are marked as a closed task's later. An answer on the
    owner's page that replaces a decision now sends the members' notes on it back to their reader, as `co decision add` does.
  - A version before this one refuses `reader.toml` with that table, so take it out before you go back to one. It reads the
    decisions log as before.
