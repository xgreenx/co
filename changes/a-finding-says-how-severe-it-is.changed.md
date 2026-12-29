- **No approve leaves a serious finding for later.** A review is approved with open findings of a `low` severity alone. One of `high` or
  `medium` ends by its repair, by `withdrawn` from who raised it, by `wrong` with the team lead's message, or by a `decision` of
  the owner that names the request.
- **Small findings are not lost at the merge.** `co` writes each finding of a `low` severity that is still open into the task's plan as
  one row, `Small<number>`, for the request's author. A task does not close before its small findings are rows.
- **The log keeps what became of each finding,** and `co pr diff` prints the open ones to whoever reviews next.
- **An author's review of their own request** names its findings in typed fields too, with `--findings`.
