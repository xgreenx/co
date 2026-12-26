- **A member's `git` and `gh` get the App's token from the daemon,** which logs who asked for which repository. The
  token may do what the call needs and no more: a push writes code, a comment writes on issues and pull requests.
- **`co gh-app token` is gone.** `gh` and `git` take their token themselves.
