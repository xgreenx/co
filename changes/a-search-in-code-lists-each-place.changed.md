- **`co code "<text>"` answers as a search does, and with the functions:** first a line for each place, `file:line` and the line
  itself, then the whole functions of these places while there is room, code before its tests.
- **`co code "one|other"` looks for either,** read as `git grep -P` reads it, and `one\|other` as `git grep` does. Lines that hold the
  text sign for sign stand first. Without a `|` a text is still looked for sign for sign.
- **`--in` keeps to names and texts.** A file or lines of one beside it are read wherever they lie; before, the whole call was
  refused.
