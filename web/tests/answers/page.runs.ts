// `cargo run -p co-web --example samples` writes this file.

import type { TestRuns } from '../../answers.js'

export const runs: TestRuns = {
  "since": "2026-05-04T07:20:00+00:00",
  "requests": [
    {
      "pr": {
        "owner": "acme",
        "repo": "app",
        "number": 7
      },
      "title": "Show three buses at each stop",
      "owner": "dev-1",
      "task": "T-0002",
      "read": "2026-05-04T10:18:00+00:00",
      "through": false,
      "checks": [
        {
          "name": "Lints",
          "stands": "passed",
          "since": "2026-05-04T10:14:00+00:00",
          "ended": "2026-05-04T10:15:00+00:00"
        },
        {
          "name": "Tests on Linux",
          "stands": "runs",
          "since": "2026-05-04T10:14:00+00:00",
          "ended": null
        },
        {
          "name": "The shop's pages",
          "stands": "waits",
          "since": "2026-05-04T10:14:00+00:00",
          "ended": null
        }
      ]
    },
    {
      "pr": {
        "owner": "acme",
        "repo": "site",
        "number": 34
      },
      "title": "Seeds by weight",
      "owner": null,
      "task": null,
      "read": "2026-05-04T10:16:00+00:00",
      "through": true,
      "checks": [
        {
          "name": "Lints",
          "stands": "passed",
          "since": "2026-05-04T10:01:00+00:00",
          "ended": "2026-05-04T10:02:00+00:00"
        },
        {
          "name": "Tests on Linux",
          "stands": "passed",
          "since": "2026-05-04T10:01:00+00:00",
          "ended": "2026-05-04T10:06:00+00:00"
        },
        {
          "name": "Tests on a Mac",
          "stands": "waits",
          "since": "2026-05-04T10:01:00+00:00",
          "ended": null
        }
      ]
    },
    {
      "pr": {
        "owner": "acme",
        "repo": "site",
        "number": 36
      },
      "title": "A calendar without the days nobody delivers",
      "owner": null,
      "task": null,
      "read": "2026-05-04T09:52:00+00:00",
      "through": false,
      "checks": [
        {
          "name": "Lints",
          "stands": "passed",
          "since": "2026-05-04T09:45:00+00:00",
          "ended": "2026-05-04T09:46:00+00:00"
        },
        {
          "name": "Tests on Linux",
          "stands": "failed",
          "since": "2026-05-04T09:45:00+00:00",
          "ended": "2026-05-04T09:51:00+00:00"
        },
        {
          "name": "The shop's pages",
          "stands": "passed",
          "since": "2026-05-04T09:45:00+00:00",
          "ended": "2026-05-04T09:48:00+00:00"
        }
      ]
    }
  ],
  "here": [
    {
      "id": 40,
      "owner": "dev-1",
      "what": {
        "task": "T-0001",
        "repo": "site",
        "holds": false,
        "command": "npm test",
        "front": null
      },
      "added": "2026-05-04T08:50:00+00:00",
      "started": "2026-05-04T08:51:00+00:00",
      "ended": {
        "at": "2026-05-04T08:58:00+00:00",
        "how": "passed"
      }
    },
    {
      "id": 41,
      "owner": "rev-1",
      "what": {
        "task": "T-0002",
        "repo": "site",
        "holds": false,
        "command": "npm test",
        "front": null
      },
      "added": "2026-05-04T08:55:00+00:00",
      "started": null,
      "ended": {
        "at": "2026-05-04T08:58:00+00:00",
        "how": "answered"
      }
    },
    {
      "id": 42,
      "owner": "dev-1",
      "what": {
        "task": "T-0001",
        "repo": "site",
        "holds": false,
        "command": "npm run lint",
        "front": null
      },
      "added": "2026-05-04T09:10:00+00:00",
      "started": "2026-05-04T09:10:00+00:00",
      "ended": {
        "at": "2026-05-04T09:12:00+00:00",
        "how": "passed"
      }
    },
    {
      "id": 43,
      "owner": "rev-1",
      "what": {
        "task": "T-0002",
        "repo": "site",
        "holds": false,
        "command": "npm run pages",
        "front": null
      },
      "added": "2026-05-04T09:15:00+00:00",
      "started": null,
      "ended": {
        "at": "2026-05-04T09:20:00+00:00",
        "how": "not_run"
      }
    },
    {
      "id": 44,
      "owner": "dev-1",
      "what": {
        "task": "T-0001",
        "repo": "site",
        "holds": false,
        "command": "npm test basket",
        "front": null
      },
      "added": "2026-05-04T09:30:00+00:00",
      "started": "2026-05-04T09:31:00+00:00",
      "ended": {
        "at": "2026-05-04T09:36:00+00:00",
        "how": "failed"
      }
    },
    {
      "id": 45,
      "owner": "rev-1",
      "what": {
        "task": "T-0002",
        "repo": "site",
        "holds": false,
        "command": "npm test menu",
        "front": null
      },
      "added": "2026-05-04T09:40:00+00:00",
      "started": "2026-05-04T09:41:00+00:00",
      "ended": {
        "at": "2026-05-04T09:44:00+00:00",
        "how": "passed"
      }
    },
    {
      "id": 46,
      "owner": "dev-1",
      "what": {
        "task": "T-0001",
        "repo": "site",
        "holds": false,
        "command": "npm test",
        "front": null
      },
      "added": "2026-05-04T10:02:00+00:00",
      "started": "2026-05-04T10:05:00+00:00",
      "ended": null
    },
    {
      "id": 47,
      "owner": "rev-1",
      "what": {
        "task": "T-0002",
        "repo": "site",
        "holds": false,
        "command": "npm run pages",
        "front": null
      },
      "added": "2026-05-04T10:08:00+00:00",
      "started": null,
      "ended": null
    },
    {
      "id": 48,
      "owner": "dev-1",
      "what": {
        "task": "T-0001",
        "repo": "site",
        "holds": false,
        "command": "npm test basket",
        "front": "The shop is down without it."
      },
      "added": "2026-05-04T10:12:00+00:00",
      "started": null,
      "ended": null
    }
  ]
}
