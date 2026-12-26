- **A company that builds on its machine writes `[room]` into `build/checks.toml` right after the update, with its own
  numbers:** the version before refuses that table as unknown, so it goes in after the update and out again before a way
  back. Without it the free disk that co asks for falls to small defaults: `co update` keeps the binary that serves down
  to 2 GB free, where it stopped under 43, and the daemon first tells the leads under 10 GB, where it told them under 54.
  The old guard is `update_gb = 43` and `marks_gb = [54, 48, 40, 20]`. Both are GB of 10^9 bytes; `co settings check`
  refuses marks that do not fall. An update and a way back go on by the defaults, and say so, where the file does not
  read.
