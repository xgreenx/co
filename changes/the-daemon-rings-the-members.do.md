- **Take the version whose trial asks a daemon to ring first, and this one after it.** An older version tries this one by
  `co msg ring` and refuses it.
- **`co msg ring` rings nobody and only stays. Keep launchd's job for it until the version after this one:** a way back to the
  version before needs it, for its daemon rings nobody, and no update loads an unloaded job again.
- **While a ringer of the version before still ends, the daemon waits for its lock** and rings within seconds after. The managers
  hear of it where that takes more than a minute.
