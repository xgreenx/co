- **A command that ended keeps no chat any more, however it ended.** A chat that changes its conversation waits while a
  command runs in its background. One that `TaskStop` ended counted as running for good, and the chat stood still. Now a
  command counts only while its process runs, and a `co msg wait` that began beside it does not pass for it.
