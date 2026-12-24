// `cargo run -p co-web --example samples` writes this file.

import type { Deploys } from '../../answers.js'

export const deploys: Deploys = {
  "deploys": [
    {
      "run": "https://github.com/acme/site/actions/runs/12",
      "name": "The site",
      "started": "2026-05-04T08:00:00+00:00",
      "stands": {
        "kind": "goes"
      },
      "ends": "2026-05-04T08:21:00+00:00",
      "of": 4,
      "steps": [
        {
          "name": "Build",
          "stands": {
            "kind": "ended",
            "how": "success"
          },
          "started": "2026-05-04T08:00:10+00:00",
          "ended": "2026-05-04T08:06:40+00:00",
          "ends": null
        },
        {
          "name": "Try it",
          "stands": {
            "kind": "ended",
            "how": "success"
          },
          "started": "2026-05-04T08:07:00+00:00",
          "ended": "2026-05-04T08:12:00+00:00",
          "ends": null
        },
        {
          "name": "Roll out",
          "stands": {
            "kind": "goes"
          },
          "started": "2026-05-04T08:14:00+00:00",
          "ended": null,
          "ends": "2026-05-04T08:19:00+00:00"
        }
      ]
    },
    {
      "run": "https://github.com/acme/site/actions/runs/11",
      "name": "The site",
      "started": "2026-05-03T16:00:00+00:00",
      "stands": {
        "kind": "ended",
        "how": "failure",
        "at": "2026-05-03T16:09:00+00:00"
      },
      "ends": null,
      "of": null,
      "steps": []
    }
  ]
}
