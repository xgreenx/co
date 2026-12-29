- **`who` in `[lock.readers]` of `shell.toml` names whom the lock that closes reading alone holds.** With
  `who = { all-but = ["manager"] }` a manager whom `who` of `[lock]` leaves out too starts commands without any lock, by the
  app's session and the present conversation alone. A session that is no member's then stands under that lock. Without the
  line all stays as before.
