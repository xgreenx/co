// `cargo run -p co-web --example samples` writes this file.

import type { Moves } from '../../answers.js'

export const traffic: Moves = {
  "asks": [
    {
      "id": "M-200014",
      "since": "2026-05-04T10:15:00+00:00",
      "from": "dev-2",
      "to": "dev-1",
      "read": "2026-05-04T10:16:00+00:00",
      "review": false,
      "state": "waiting",
      "task": "T-0004"
    },
    {
      "id": "M-200003",
      "since": "2026-05-02T10:00:00+00:00",
      "from": "rev-1",
      "to": "dev-2",
      "read": null,
      "review": false,
      "state": "old",
      "task": null
    },
    {
      "id": "M-200012",
      "since": "2026-05-04T10:12:00+00:00",
      "from": "dev-1",
      "to": "rev-1",
      "read": null,
      "review": true,
      "state": "waiting",
      "task": "T-0001"
    }
  ],
  "messages": [
    {
      "id": "M-200011",
      "at": "2026-05-04T10:11:00+00:00",
      "from": "rev-1",
      "to": [
        "dev-2"
      ],
      "kind": "answer",
      "re": null,
      "task": null
    },
    {
      "id": "M-200012",
      "at": "2026-05-04T10:12:00+00:00",
      "from": "dev-1",
      "to": [
        "rev-1"
      ],
      "kind": "ask",
      "re": null,
      "task": "T-0001"
    },
    {
      "id": "M-200013",
      "at": "2026-05-04T10:13:00+00:00",
      "from": "rev-1",
      "to": [
        "dev-1"
      ],
      "kind": "answer",
      "re": null,
      "task": "T-0001"
    },
    {
      "id": "M-200014",
      "at": "2026-05-04T10:15:00+00:00",
      "from": "dev-2",
      "to": [
        "dev-1"
      ],
      "kind": "ask",
      "re": null,
      "task": "T-0004"
    }
  ],
  "more": false
}
