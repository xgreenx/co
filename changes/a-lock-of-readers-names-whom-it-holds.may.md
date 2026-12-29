- **`who` in `[lock.readers]` of `shell.toml` names whom the lock that closes reading alone holds.** With
  `who = { all-but = ["manager"] }` a manager whom `who` of `[lock]` leaves out too starts commands without any lock, by the
  app's session alone. A session that is no member's then stands under that lock. Without the line all stays as before.
  Such a session then starts with the table's `vars` too, so an owner's own `aws` or `docker` reads the files they name.
  This holds from `co settings lay --lock` on, which lays the new script.
