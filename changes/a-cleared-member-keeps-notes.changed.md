- **`co memory propose` works after a `/clear`:** a session keeps the flags it started with, so until now `co` found no
  conversation for a cleared one and refused each note. Now it takes the one that Claude Code's record of the session and
  the staff log both name.
