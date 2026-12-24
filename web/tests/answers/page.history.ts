// `cargo run -p co-web --example samples` writes this file.

import type { Past } from '../../answers.js'

export const past: Past = {
  "entries": [
    {
      "place": "2026-05-04T07:40:00/https://github.com/acme/site/pull/12",
      "day": "2026-05-04",
      "at": "2026-05-04T07:40:00+00:00",
      "kind": "merged",
      "pr": "https://github.com/acme/site/pull/12"
    },
    {
      "place": "2026-05-04T07:30:00/item-4",
      "day": "2026-05-04",
      "at": "2026-05-04T07:30:00+00:00",
      "kind": "asked",
      "n": 4,
      "text": "Put the new basket on the site?",
      "ended": {
        "how": "approved"
      }
    },
    {
      "place": "2026-05-04T00:00:00/P-0002",
      "day": "2026-05-04",
      "at": null,
      "kind": "decided",
      "id": "P-0002",
      "text": "Seeds are sold by weight.",
      "replaced_by": null
    }
  ],
  "next": null,
  "hidden": 1
}
