- **`stored-form` asks about a change that breaks a reader alone:** a kind or a field that is gone or has another name, a
  field that has to be there now, a new one where the version before refuses what it does not know, or another case for all
  names. A new kind and a new field that may be missing pass, and so does a name that `rename` or `alias` still reads.
- **`ask-in-loop` asks about a loop that waits for each answer alone.** It passes over a loop that an answer ends, one whose
  next ask is given the last answer, one with a comment above the loop or the ask, and a function that asks behind a
  condition, since it may hold the answer. A socket on the same machine counts no more.
- **`branches-on-one-value` asks nothing in tests.**
