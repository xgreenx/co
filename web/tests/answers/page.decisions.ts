// `cargo run -p co-web --example samples` writes this file.

import type { Decisions } from '../../answers.js'

export const decisions: Decisions = {
  "decisions": [
    {
      "id": "P-0002",
      "day": "2026-05-04",
      "task": "T-0001",
      "words": "Leave the search as it is until the summer.",
      "settles": "The search stays as it is until the summer.",
      "replaced_by": null
    },
    {
      "id": "P-0001",
      "day": "2026-05-02",
      "task": null,
      "words": "Leave the search as it is.",
      "settles": "The search stays as it is.",
      "replaced_by": "P-0002"
    }
  ],
  "next": null,
  "unread": 0
}
