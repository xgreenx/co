- **A member at rest begins an empty conversation though old asks are open.** `[rest]` of `fresh.toml` kept a long one that the
  cache no longer holds for as long as any ask that the member read or sent was unanswered, or an answer waited to be read, so
  the next message wrote it whole again. Now an ask keeps it only for as long as `cached` says after the member read it, and not
  once it is parked. A row in work or a missing summary still does. The empty conversation begins with the open asks.
