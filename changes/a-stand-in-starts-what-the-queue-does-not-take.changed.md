- **A stand-in's call that the queue does not take starts the real program at once,** as it did before the stand-in:
  `cargo update`, `cargo clean`, `forge fmt` and the like; the owner's commands stay refused. `co cargo` typed by hand
  still refuses what is neither queued nor light. `co playwright` starts a light command only with the Playwright the
  project holds, never one npx would download.
