- **No approve leaves a serious finding for later.** A review is approved with open findings of a `low` severity alone. One of `high` or
  `medium` ends by its repair, by `withdrawn` from who raised it, by `wrong` with the team lead's message, or by a `decision` of
  the owner that links the request or is for its task or row.
- **Small findings are not lost at the merge.** `co` writes each finding of a `low` severity that is still open into the task's plan as
  one row, `Small<number>`, for the request's author. A task does not close before these
  rows are there and over.
- **The log keeps what became of each finding,** and `co pr diff` prints the open ones to whoever reviews next.
- **An author's review of their own request** names its findings in typed fields too, with `--findings`.
