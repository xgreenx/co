- **`co callers uses` names the Rust files it read the names of, and the files in another language that it did not read,**
  for which it can't tell what uses their names. A change without Rust is no longer told that nothing uses its names.
- **`co pr diff` of a request from outside that adds no Rust leaves out the lint's line on free functions.**
