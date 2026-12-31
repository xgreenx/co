- **Unload launchd's job for `co msg ring` once this version serves, and take its files away:** `launchctl bootout
  gui/$(id -u)/<prefix>.ring`, then `<prefix>.ring.plist` in `~/Library/LaunchAgents` and `.co-settings-ring` in your
  checkout's `bin`, which no update removes. The command is gone: a job with `KeepAlive` starts it in vain again and again,
  and logs each refusal, until it is unloaded.
- **After a way back to the version before, a seat may stand open once more** whose reader took it in the last moments of this
  version: they take it again.
