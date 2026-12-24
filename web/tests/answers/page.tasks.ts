// `cargo run -p co-web --example samples` writes this file.

import type { Tasks } from '../../answers.js'

export const tasks: Tasks = {
  "tasks": [
    {
      "id": "T-0001",
      "title": "Garden shop",
      "goal": "Customers can order seeds for a day they choose.",
      "step": "execution",
      "orbit": "now",
      "placed": "2026-05-01T08:00:00+00:00",
      "paused": null,
      "merges_without_owner": true,
      "rows": [
        {
          "id": "Calendar",
          "label": "Calendar: days without delivery",
          "says": null,
          "owners": [
            "dev-1"
          ],
          "taken": "2026-05-04T09:35:00+00:00",
          "written": null,
          "free_for": null,
          "on_hold": null
        },
        {
          "id": "Basket",
          "label": "Basket: seeds by weight",
          "says": null,
          "owners": [
            "dev-2",
            "rev-1"
          ],
          "taken": null,
          "written": null,
          "free_for": null,
          "on_hold": null
        },
        {
          "id": "Receipt",
          "label": "Receipt",
          "says": null,
          "owners": [],
          "taken": null,
          "written": null,
          "free_for": "developer",
          "on_hold": null
        },
        {
          "id": "Search",
          "label": "Search",
          "says": null,
          "owners": [],
          "taken": null,
          "written": null,
          "free_for": "developer",
          "on_hold": null
        },
        {
          "id": "Labels",
          "label": "Labels",
          "says": null,
          "owners": [],
          "taken": null,
          "written": null,
          "free_for": "developer",
          "on_hold": null
        },
        {
          "id": "Opening",
          "label": "Opening",
          "says": null,
          "owners": [],
          "taken": null,
          "written": null,
          "free_for": "developer",
          "on_hold": null
        },
        {
          "id": "Stock",
          "label": "Stock",
          "says": null,
          "owners": [],
          "taken": null,
          "written": null,
          "free_for": "developer",
          "on_hold": null
        }
      ],
      "filled": {
        "done": 18,
        "all": 25
      },
      "prs": [
        {
          "owner": "acme",
          "repo": "site",
          "number": 12,
          "registered_by": "dev-1",
          "move": "merge",
          "since": "2026-05-04T09:40:00+00:00"
        }
      ],
      "decisions": [
        {
          "id": "P-0002",
          "day": "2026-05-04",
          "text": "Seeds are sold by weight."
        },
        {
          "id": "P-0001",
          "day": "2026-05-02",
          "text": "The shop opens in one country first."
        }
      ],
      "blockers": [],
      "last": "2026-05-04T09:40:00+00:00"
    },
    {
      "id": "T-0002",
      "title": "Bus times",
      "goal": "Each stop shows the next three buses.",
      "step": "execution",
      "orbit": "now",
      "placed": "2026-05-02T08:00:00+00:00",
      "paused": null,
      "merges_without_owner": true,
      "rows": [
        {
          "id": "Stops",
          "label": "Stops: the next three buses",
          "says": null,
          "owners": [
            "rev-1"
          ],
          "taken": null,
          "written": null,
          "free_for": null,
          "on_hold": null
        },
        {
          "id": "Routes",
          "label": "Routes",
          "says": null,
          "owners": [],
          "taken": null,
          "written": null,
          "free_for": "developer",
          "on_hold": null
        },
        {
          "id": "Delays",
          "label": "Delays",
          "says": null,
          "owners": [],
          "taken": null,
          "written": null,
          "free_for": "developer",
          "on_hold": null
        },
        {
          "id": "Holidays",
          "label": "Holidays",
          "says": null,
          "owners": [],
          "taken": null,
          "written": null,
          "free_for": "developer",
          "on_hold": null
        },
        {
          "id": "Night",
          "label": "Night",
          "says": null,
          "owners": [],
          "taken": null,
          "written": null,
          "free_for": "developer",
          "on_hold": null
        },
        {
          "id": "Map",
          "label": "Map",
          "says": null,
          "owners": [],
          "taken": null,
          "written": null,
          "free_for": "developer",
          "on_hold": null
        },
        {
          "id": "Screen",
          "label": "Screen",
          "says": null,
          "owners": [],
          "taken": null,
          "written": null,
          "free_for": "developer",
          "on_hold": null
        },
        {
          "id": "Sound",
          "label": "Sound",
          "says": null,
          "owners": [],
          "taken": null,
          "written": null,
          "free_for": "developer",
          "on_hold": null
        },
        {
          "id": "Tickets",
          "label": "Tickets",
          "says": null,
          "owners": [],
          "taken": null,
          "written": null,
          "free_for": "developer",
          "on_hold": null
        },
        {
          "id": "Colours",
          "label": "Colours",
          "says": null,
          "owners": [],
          "taken": null,
          "written": null,
          "free_for": "developer",
          "on_hold": null
        },
        {
          "id": "Print",
          "label": "Print",
          "says": null,
          "owners": [],
          "taken": null,
          "written": null,
          "free_for": "developer",
          "on_hold": null
        }
      ],
      "filled": {
        "done": 9,
        "all": 20
      },
      "prs": [
        {
          "owner": "acme",
          "repo": "app",
          "number": 7,
          "registered_by": "dev-1",
          "move": "reviewers",
          "since": "2026-05-04T09:30:00+00:00"
        }
      ],
      "decisions": [],
      "blockers": [
        {
          "id": "B1",
          "by": "dev-2",
          "what": "Which town comes second?",
          "to": "owner",
          "since": "2026-05-04T10:30:00+00:00"
        }
      ],
      "last": "2026-05-04T10:30:00+00:00"
    },
    {
      "id": "T-0003",
      "title": "Recipe book",
      "goal": "Families keep their recipes in one place.",
      "step": "execution",
      "orbit": "next",
      "placed": "2026-05-03T08:00:00+00:00",
      "paused": null,
      "merges_without_owner": true,
      "rows": [],
      "filled": {
        "done": 8,
        "all": 8
      },
      "prs": [],
      "decisions": [],
      "blockers": [],
      "last": "2026-05-03T08:00:00+00:00"
    },
    {
      "id": "T-0004",
      "title": "Old maps",
      "goal": "The town's old maps can be seen online.",
      "step": "execution",
      "orbit": "later",
      "placed": "2026-05-04T08:00:00+00:00",
      "paused": null,
      "merges_without_owner": true,
      "rows": [
        {
          "id": "Scans",
          "label": "Scans: sorted by year",
          "says": null,
          "owners": [],
          "taken": null,
          "written": null,
          "free_for": "developer",
          "on_hold": null
        },
        {
          "id": "Names",
          "label": "Names",
          "says": null,
          "owners": [],
          "taken": null,
          "written": null,
          "free_for": "developer",
          "on_hold": null
        },
        {
          "id": "Paper",
          "label": "Paper",
          "says": null,
          "owners": [],
          "taken": null,
          "written": null,
          "free_for": "developer",
          "on_hold": null
        }
      ],
      "filled": {
        "done": 3,
        "all": 6
      },
      "prs": [],
      "decisions": [],
      "blockers": [],
      "last": "2026-05-04T08:00:00+00:00"
    },
    {
      "id": "T-0005",
      "title": "Choir plan",
      "goal": null,
      "step": "discovery",
      "orbit": null,
      "placed": null,
      "paused": null,
      "merges_without_owner": true,
      "rows": [],
      "filled": null,
      "prs": [],
      "decisions": [],
      "blockers": [],
      "last": "2026-05-01T07:00:00+00:00"
    }
  ],
  "unread": 1
}
