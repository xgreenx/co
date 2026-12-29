- **How long a push waits for a machine that takes none of its checks is a setting:** `push_waits = "15m"` of `lanes.toml`, and as
  long without the line. The commit then goes unchecked, but never past a check that failed on another machine, or past what
  the lints refuse. Write the line once this version serves: the one before refuses settings with it.
