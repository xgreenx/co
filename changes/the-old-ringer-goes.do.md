- **Unload launchd's job for `co msg ring` once this version serves, and take its file away:** `launchctl bootout
  gui/$(id -u)/<prefix>.ring`, then the file `<prefix>.ring.plist` in `~/Library/LaunchAgents`. The command is gone, so launchd
  would start it in vain at each login.
- **After a way back to the version before, a seat may stand open once more** whose reader took it in the last moments of this
  version: they take it again.
