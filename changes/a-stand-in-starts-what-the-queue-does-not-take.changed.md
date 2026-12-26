- **A stand-in's call that the queue does not take starts the real program at once,** as it did before the stand-in:
  `cargo update`, `cargo clean`, `forge fmt` and the like; the owner's commands stay refused. `co cargo` typed by hand
  still refuses what is neither queued nor light. `co playwright` has npx install no Playwright for a light command:
  it starts the project's own, or one from npx's cache or a global install.
