- **A place of the lock can name something at any depth,** such as `~/work/**/.env`. macOS checks it at each open, so a new
  file is closed at once, and it stays closed in a folder that is moved. With a `*` in the name, as in `~/work/**/*.pem`, it
  holds below that start alone, and a locked command can neither move nor remove any folder there: give it a narrow start.
  A locked command may make such a file where none is, and neither reads, overwrites, renames nor removes one.
