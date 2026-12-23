// `cargo run -p co-page --example samples` writes this file.

import type { Notes } from '../../answers.js'

export const notes: Notes = {
  "notes": [
    {
      "id": "N-0001",
      "text": "Unlock the label printer with its own key: https://github.com/acme/site/pull/12 has the steps.",
      "by": "dev-1",
      "since": "2026-05-01T15:00:00+00:00",
      "repositories": [
        "acme/site"
      ],
      "roles": [
        "developer"
      ],
      "event": {
        "on": "answer",
        "words": [
          [
            "label printer is locked",
            "label printer was locked"
          ]
        ],
        "lacks": [],
        "command": [
          [
            "till open"
          ]
        ]
      },
      "question": {
        "topic": "Label printer",
        "question": "What opens the label printer?"
      },
      "program": "Unlocks the printer first.",
      "shown": {
        "times": 3,
        "members": 2,
        "last": "2026-05-04T10:00:00+00:00"
      }
    },
    {
      "id": "N-0002",
      "text": "A `new price` holds from the next morning on.",
      "by": "dev-1",
      "since": "2026-05-02T15:00:00+00:00",
      "repositories": [],
      "roles": [],
      "event": {
        "on": "message",
        "words": [
          [
            "new price"
          ]
        ],
        "lacks": [],
        "command": []
      },
      "question": null,
      "program": null,
      "shown": {
        "times": 0,
        "members": 0,
        "last": null
      }
    },
    {
      "id": "N-0003",
      "text": "Seeds keep for two years in a dry room.",
      "by": "dev-1",
      "since": "2026-05-01T15:00:00+00:00",
      "repositories": [],
      "roles": [],
      "event": null,
      "question": {
        "topic": "Seeds",
        "question": "How are seeds kept and sold?"
      },
      "program": null,
      "shown": {
        "times": 0,
        "members": 0,
        "last": null
      }
    },
    {
      "id": "N-0004",
      "text": "The app rounds a weight up to ten grams.",
      "by": "dev-1",
      "since": "2026-05-03T15:00:00+00:00",
      "repositories": [
        "acme/app"
      ],
      "roles": [],
      "event": null,
      "question": {
        "topic": "Seeds",
        "question": "How are seeds kept and sold?"
      },
      "program": null,
      "shown": {
        "times": 0,
        "members": 0,
        "last": null
      }
    }
  ],
  "waiting": 1,
  "unread": 0
}
