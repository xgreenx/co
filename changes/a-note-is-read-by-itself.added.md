- **The daemon has each waiting note read by itself,** soon after it is kept, one at a time. `dollars_a_day` in `build/reader.toml`
  turns it on and is the most that the readings of a UTC day may cost; without it, `co memory read` alone reads a note.
  - Its writer hears with a later turn what the reader said, and is not woken for it.
  - A note that rests on a message is read too, whoever may open that message. The log names the message and holds none of the
    reader's words, and a writer who may not open it reads none either.
  - A reading that fails is tried three times, then the lead of the task in `build/notes.toml` hears why, and the note is tried
    once a day.
  - `co next` shows a team lead each note that has waited a day, or that waits because the day's dollars are spent. Nobody is asked
    any more to have the notes of others read.
