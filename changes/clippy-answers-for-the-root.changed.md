- **What Clippy finds in another workspace of a commit refuses no push:** with `clippy = "here"` the answer covers the
  workspace at the root, as `cargo clippy --workspace` there does. The rest stands in the log as a note. A workspace
  that cargo can't read, such as one whose dependencies a script fetches, is named there only for an error at a line of
  its files.
