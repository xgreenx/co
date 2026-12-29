- **`who` in `[lock.readers]` of `shell.toml` names whom the lock that closes reading alone holds.** With
  `who = { all-but = ["manager"] }` a manager whom `who` of `[lock]` leaves out too starts commands without any lock. Without
  the line it holds all whom `[lock]` leaves out, as before.
