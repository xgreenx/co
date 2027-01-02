- **`co check` asks what must hold in the code, and a program answers for each place.** It reads a check of three or four
  lines on standard input: which places it is about, and what must hold there. It answers yes, no or can't tell by what the
  compiler said of the code, and shows the code around each no. `co check --words` prints the language, with an example of each
  question: who reaches a place, what ran before or behind it, lost failures, forgotten cases, calls in a loop, and where an
  argument comes from. It reads Rust alone. `--at <commit>` asks about a commit and has it built first where that is needed; a
  commit of a stranger is not built. It ends with 0 where all hold, 1 at a no, 2 where a check does not run, and 3 where
  something stays open or code that serves was not read. An answer that is longer than the session shows leaves out first
  the lists that its flags add, then the code around each no, and one that is too long even so is refused. `functions` in `compiles.toml` names the repositories that it can read.
  `co costs` tells how the checks of the last seven days ended.
