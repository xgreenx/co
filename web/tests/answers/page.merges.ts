// `cargo run -p co-web --example samples` writes this file.

import type { Merges } from '../../answers.js'

export const merges: Merges = {
  "switched": {
    "to": "on",
    "by": {
      "member": "lead-1"
    },
    "at": "2026-05-04T08:40:00+00:00"
  },
  "repos": [
    "site"
  ],
  "holds": [
    {
      "pr": {
        "owner": "acme",
        "repo": "site",
        "number": 31
      },
      "by": "dev-1",
      "since": "2026-05-04T09:12:00+00:00",
      "reason": "The menu shows last year's prices."
    },
    {
      "pr": {
        "owner": "acme",
        "repo": "site",
        "number": 34
      },
      "by": "rev-1",
      "since": "2026-05-04T09:41:00+00:00",
      "reason": "It waits for https://github.com/acme/site/pull/33."
    }
  ],
  "hidden": 0
}
