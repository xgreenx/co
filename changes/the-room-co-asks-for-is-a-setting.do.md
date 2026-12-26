- **The free disk that `co update` and the daemon's disk duty ask for is set in `[room]` of `build/checks.toml`.**
  `update_gb` is the room under which `co update` keeps the binary that serves; `marks_gb`, four marks that fall, are
  where the daemon tells the leads that the disk fills up. Both are GB of 10^9 bytes; the defaults are 2 and
  `[10, 5, 2, 1]`, in place of 43 and `[54, 48, 40, 20]`. `co settings check` refuses marks that do not fall.
