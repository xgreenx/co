- **`build/watches.toml` has the daemon run programs of yours that watch something,** each at its own pace, and tell its
  alarm: once when it begins, once when it changes or ends, and once when a program can't read. The programs stand in
  `build/checks/`. Without the file nothing runs.
