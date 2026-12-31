- **Places alone are no reason in `shown`:** `src/net.rs:99, src/net.rs:3`, `src/net.rs: 88`, `src/net.rs line 88` and
  `src/net.rs:99 and src/net.rs:3` are refused, as one line goes into each entry. They counted as a reason in words, and
  nobody looked whether the lines are there. A path may hold brackets itself, as `app/(marketing)/page.tsx:12` does.
- **A run's end is told without waiting for runs over other files.** Runs of one commit in one clone are told together only
  where their uncommitted changes are the same too.
