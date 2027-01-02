- **`co code` reads a path in the clone that holds it,** wherever it is typed: a whole path or one that begins with `..`, in `--in` and
  `--history` too. The answer names that clone, and the commands in it begin with `cd <clone> &&`. Paths of several clones in one
  call are refused, each with its clone. Before, such a path was looked for as a text in the folder where it was typed.
- **A search of `co code` no longer fails over a folder that git may not open.**
