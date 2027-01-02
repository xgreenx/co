- **The daemon has each waiting note read by itself,** soon after it is kept, one at a time. `dollars_a_day` in `build/reader.toml`
  turns it on and is the most that the readings of a UTC day may cost; without it, `co memory read` alone reads a note.
  - Its writer hears with a later turn what the reader said, and is not woken for it.
  - A note that rests on a message is read too, whoever may open that message. The log names the message and holds no reason
    of the reader's. A text that it put right, and its topic, go in only where the writer may open the message. A writer who may not
    reads no word of the reader's.
  - A reading that fails is tried three times, then the lead of the task in `build/notes.toml` hears why, and the note is tried
    once a day. What stops every reading, such as the account's limit or a lost sign-in, counts for no note: one is tried each hour,
    and the lead hears of it once.
  - `co next` shows a team lead each note that has waited a day, or that waits because the day's dollars are spent. Nobody is asked
    any more to have the notes of others read.
