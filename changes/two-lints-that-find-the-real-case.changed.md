- **`stored-form` asks about a change that breaks a reader alone:** a kind or a field that is gone or has another name, a
  field that has to be there now, a new one where the version before refuses what it does not know, or another way to tell
  the kinds apart. The name that is written and the one that is read are each compared exactly: an `alias` for an old name
  does not help the version before, so that is asked about too. A new kind and a new field that may be missing pass, and
  so does a field that `rename` stores under its old name.
- **`ask-in-loop` asks about a loop that waits for each answer alone.** It passes over a loop that an answer ends, one whose
  next ask is given the last answer, and a function that asks behind a condition, since it may hold the answer. A socket
  on the same machine counts no more, and neither does a call that gives a future nobody waits for in the loop.
- **`branches-on-one-value` asks nothing in tests.**
