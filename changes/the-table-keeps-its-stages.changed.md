- **The table keeps the stage of each row through a start of the daemon.** What was last told is kept on the disk, and stands,
  marked as last known, until GitHub is read anew: in `page.table` as `last_known`, in `co order` and `co task show` in words.
  Before, a row with a request had no stage until all requests were read. Nothing is decided by a stage that is last known.
- **A change of `runs.toml` is taken as the daemon runs,** as one of routing, approvals or limits is: the daemon starts anew for
  it no more, except where it left a part of the file off at its start.
