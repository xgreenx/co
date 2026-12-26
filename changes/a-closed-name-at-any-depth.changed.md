- **A place of the lock can name something at any depth,** such as `~/work/**/.env`. macOS checks it at each open, so a new
  file is closed at once, and it stays closed in a folder that is moved. With a `*` in the name, as in `~/work/**/*.pem`, it
  holds below that start alone, and no folder there can be moved. A locked command may write such a file, and neither
  reads, renames nor removes it.
