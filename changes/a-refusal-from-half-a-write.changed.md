- **A command that refuses while a write of the task store is at work decides anew once that write has ended.** It could read
  a task's log before the write and its plan after it, so `co take` said that rows read otherwise than `co plan` last wrote
  them.
