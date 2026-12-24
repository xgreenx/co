// `cargo run -p co-web --example samples` writes this file.

import type { Waits } from '../../answers.js'

export const waits: Waits = {
  "items": [
    {
      "n": 1,
      "by": "lead-1",
      "what": "Offer delivery on Sundays?",
      "recommend": "yes",
      "since": "2026-05-04T09:30:00+00:00",
      "details": {
        "task": "T-0001",
        "step": "The calendar is built; Sunday is its last open day.",
        "why": "One in five orders asks for a Sunday.",
        "act": [
          "Say yes or no to the manager"
        ],
        "because": "It costs one more driver and brings more than that.",
        "choices": [
          {
            "say": "yes",
            "then": "The calendar opens Sundays from June."
          },
          {
            "say": "no",
            "then": "Sunday stays grey in the calendar."
          }
        ],
        "takes": "one answer",
        "by": "before June",
        "undo": "Close Sundays again; orders already placed are still driven.",
        "holds": [
          {
            "row": {
              "task": "T-0001",
              "row": "Calendar"
            }
          },
          {
            "member": "dev-1"
          }
        ]
      },
      "mark": "469bf0306979da4c3b22d6148c2a2313923323f313daea3b8c4000f7da106159",
      "stand": null
    },
    {
      "n": 2,
      "by": "lead-1",
      "what": "Merge the calendar",
      "recommend": "yes",
      "link": "https://github.com/acme/site/pull/12",
      "since": "2026-05-04T10:00:00+00:00",
      "details": {
        "task": "T-0001",
        "step": "Written and reviewed.",
        "why": "Customers choose a day in it.",
        "act": [
          "Open https://github.com/acme/site/pull/12 and press \"Merge\""
        ],
        "because": "Every check has passed and rev-1 has approved it.",
        "choices": [
          {
            "say": "yes",
            "then": "The shop shows it within the hour."
          },
          {
            "say": "no",
            "then": "dev-1 changes what you name."
          }
        ],
        "takes": "two presses",
        "undo": "Merge the change that takes it out again."
      },
      "mark": "7d1feb32c3a6108d8dac5e501202c230aa6bc4b98d9a0049fb52d5f8a1282608",
      "stand": {
        "is": "ready",
        "shown": {
          "words": "Merge",
          "facts": [
            {
              "name": "Pull request",
              "text": "https://github.com/acme/site/pull/12"
            },
            {
              "name": "Commit",
              "text": "0123456789abcdef0123456789abcdef01234567"
            },
            {
              "name": "Goes into",
              "text": "main"
            },
            {
              "name": "Merged",
              "text": "squash"
            },
            {
              "name": "Approval",
              "text": "yours, given first"
            },
            {
              "name": "Title",
              "text": "A calendar of the days without delivery"
            },
            {
              "name": "What it does",
              "text": "The site's next release has this change."
            }
          ],
          "notes": [],
          "passkey": false
        },
        "mark": "75f2fd322b68442f2805ee417d364ca65c29da2b71f0683cdc03ffff4d3e8ddf"
      }
    },
    {
      "n": 3,
      "by": null,
      "what": "Order new paper",
      "recommend": "yes",
      "since": "2026-05-03T10:00:00+00:00",
      "mark": "5e5048250b927feac11c477a8eef858c1de348223e2d8ac38ad253610acfb7f6",
      "stand": null
    }
  ],
  "blockers": [
    {
      "blocker": {
        "task": "T-0002",
        "id": "B1"
      },
      "by": "dev-1",
      "what": "Which town comes second?",
      "recommend": "the one by the sea",
      "since": "2026-05-04T10:30:00+00:00"
    }
  ],
  "lists": [],
  "hidden": 1,
  "later": [],
  "later_hidden": 0,
  "unread": 0
}
