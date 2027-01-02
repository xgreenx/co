- **Nothing is added behind a plain read or search of code any more.** `[plain_code]` in `triggers.toml`, which had `co hook post` bring
  the whole functions of which a command such as `sed` or `grep` showed a part, is gone, and so are `co hook beside` and the line that
  named `co code` to who searched for a known name. `co code` and a review print functions whole as before. A table that is still there
  is passed over: take it out, and its entries `plain_code` and `plain_code.callers` out of `unreleased.toml`, once this version serves.
  The folder `~/.cache/co/plain` may be deleted.
