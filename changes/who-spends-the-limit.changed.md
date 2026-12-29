- **GitHub's hourly limit is counted for a member's `gh` too:** a call that takes a token of the App from the daemon stands
  under its member in `co github`, by its route and without its values. When a limit runs out, the alert names the largest
  caller of all, and where that is a member, they hear of it at once.
- **`co github` and `co costs` read the daemon's own folder** where another harness sets `HOME`, in place of "nothing asked".
