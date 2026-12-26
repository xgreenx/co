- **Writes of the task store that arrive together land in one commit.** While the daemon applies one, the others gather, and
  the next commit takes them all. Each is judged with those before it applied and has its own answer: a refused or a stale
  one stops no other, and where the one commit fails, each is written by itself.
- **The daemon looks for edits by hand once a minute, and where another program wrote or a write failed,** and no longer
  before each write. An edit of a task's text then waits for that look; an edited log is put back by the next write that adds to it.
