- **The first call of `co pr push` works for every member on a private repository.** It signs in as every other fetch of
  a member's command does, and no longer by the login of `gh`, which is closed to members. The second call, with
  `--seen`, pushes by that login as before.
