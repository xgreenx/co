- **A member in another vendor's program can start under the members' lock, with its own sign-in alone open in it.** The table
  `[lock.own]` of `build/shell.toml` says who does, and what such a member writes, where its program keeps its settings and
  which files are its sign-in. Its program alone reads and writes the sign-in and writes the settings; the commands that it
  starts do neither. Each start goes this way: a turn, the status of a sign-in and a read of the plan's usage. Where the lock is
  not laid, the member is halted and its managers are told which command lays it.
- **Antigravity's member runs commands alone.** Its tools for files are off, since they run in the program itself, and its
  sign-in is kept in a file by a variable that `co` sets. Its next turn begins a new conversation.
- **A launcher ends a status or a read of the usage that a former one left, as it does with a turn.**
