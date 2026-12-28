- **A new version stops for what broke, not for how its log says it:** a duty that fails, an error, a panic or a state
  file that does not read. The daemon writes each of them down as it happens, so a reworded line of the log is no new
  fault. A warning that the time before had not is printed and stops nothing.
- **A duty that fails gets its next turn first:** where one began to fail since the version serves, the look waits until
  that turn is over, five minutes at most.
- **`[log] starts` in `version.toml` has no effect any more.** You can delete it.
