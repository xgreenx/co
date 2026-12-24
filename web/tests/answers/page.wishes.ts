// `cargo run -p co-web --example samples` writes this file.

import type { Wishes } from '../../answers.js'

export const wishes: Wishes = {
  "wishes": [
    {
      "number": 1,
      "kind": "action",
      "section": "What you do on the page",
      "wish": "Close a day",
      "what": "The calendar shows it grey at once.",
      "said": "2 May",
      "state": "live",
      "written": null,
      "rows": [],
      "lost": [],
      "prs": [
        {
          "owner": "acme",
          "repo": "site",
          "number": 12
        },
        {
          "owner": "acme",
          "repo": "site",
          "number": 14
        }
      ]
    },
    {
      "number": 1,
      "kind": "wish",
      "section": "The shop",
      "wish": "A calendar of the days without delivery",
      "what": null,
      "said": "1 May, 10:00",
      "state": "in work",
      "written": "planned",
      "rows": [
        {
          "task": "T-0001",
          "row": "Calendar",
          "state": "held"
        },
        {
          "task": "T-0001",
          "row": "Paper",
          "state": "done"
        }
      ],
      "lost": [],
      "prs": []
    },
    {
      "number": 2,
      "kind": "wish",
      "section": "The shop",
      "wish": "Stops by the sea",
      "what": null,
      "said": null,
      "state": "in work",
      "written": "in work",
      "rows": [
        {
          "task": "T-0002",
          "row": "Stops",
          "state": "done"
        },
        {
          "task": "T-0002",
          "row": "Ferry",
          "state": "dropped"
        }
      ],
      "lost": [],
      "prs": []
    },
    {
      "number": 3,
      "kind": "wish",
      "section": "The shop",
      "wish": "A second colour",
      "what": null,
      "said": null,
      "state": "with you",
      "written": null,
      "rows": [],
      "lost": [
        {
          "task": "T-0001",
          "row": "Colour"
        }
      ],
      "prs": []
    },
    {
      "number": 4,
      "kind": "wish",
      "section": "The shop",
      "wish": "A paper catalogue",
      "what": null,
      "said": null,
      "state": "dropped: nobody asked for one",
      "written": null,
      "rows": [],
      "lost": [],
      "prs": []
    },
    {
      "number": 5,
      "kind": "wish",
      "section": "The shop",
      "wish": "Gift cards",
      "what": null,
      "said": null,
      "state": "built: the till takes them from Monday on",
      "written": null,
      "rows": [],
      "lost": [],
      "prs": []
    },
    {
      "number": 6,
      "kind": "wish",
      "section": "The shop",
      "wish": "A bell at the door",
      "what": null,
      "said": null,
      "state": "hangs since 2 May, 21:30, and rings",
      "written": null,
      "rows": [],
      "lost": [],
      "prs": []
    }
  ],
  "unread": 0
}
