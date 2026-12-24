// `cargo run -p co-web --example samples` writes this file.

import type { Talk } from '../../answers.js'

export const talk: Talk = {
  "entries": [
    {
      "place": "2026-05-04T09:20:00/W-0003",
      "day": "2026-05-04",
      "at": "2026-05-04T09:20:00+00:00",
      "kind": "word",
      "id": "W-0003",
      "text": "Print the day on the bill too.",
      "task": "T-0001",
      "readers": [
        {
          "member": "lead-1",
          "asked": true,
          "read": false,
          "until": null
        },
        {
          "member": "manager",
          "asked": false,
          "read": false,
          "until": null
        }
      ],
      "stands": {
        "is": "sent",
        "to": "lead-1",
        "since": "2026-05-04T09:20:00+00:00"
      },
      "settled": []
    },
    {
      "place": "2026-05-04T09:05:00/M-200004",
      "day": "2026-05-04",
      "at": "2026-05-04T09:05:00+00:00",
      "kind": "answer",
      "to": "W-0002",
      "by": "lead-1",
      "text": "The calendar is ready: https://github.com/acme/site/pull/12 has it."
    },
    {
      "place": "2026-05-04T09:00:00/W-0002",
      "day": "2026-05-04",
      "at": "2026-05-04T09:00:00+00:00",
      "kind": "word",
      "id": "W-0002",
      "text": "When can I see the calendar?",
      "task": "T-0001",
      "readers": [
        {
          "member": "lead-1",
          "asked": true,
          "read": true,
          "until": null
        },
        {
          "member": "manager",
          "asked": false,
          "read": false,
          "until": null
        }
      ],
      "settled": []
    },
    {
      "place": "2026-05-02T10:00:00/P-0001",
      "day": "2026-05-02",
      "at": "2026-05-02T10:00:00+00:00",
      "kind": "said",
      "text": "They pay at the door.\nNo card, no account.",
      "settled": [
        {
          "id": "P-0001",
          "text": null,
          "replaced_by": "P-0002"
        },
        {
          "id": "P-0002",
          "text": "Customers pay at the door.",
          "replaced_by": null
        }
      ]
    },
    {
      "place": "2026-05-01T00:00:00/1",
      "day": "2026-05-01",
      "at": null,
      "kind": "said",
      "text": "I want a shop for seeds.",
      "settled": []
    }
  ],
  "next": null,
  "hidden": 0
}
