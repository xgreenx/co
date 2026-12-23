// `cargo run -p co-page --example samples` writes this file.

import type { Members } from '../../answers.js'

export const members: Members = {
  "members": [
    {
      "name": "dev-1",
      "role": "developer",
      "state": "working",
      "since": "2026-05-04T10:00:00+00:00"
    },
    {
      "name": "dev-2",
      "role": "developer",
      "state": "idle",
      "since": "2026-05-02T09:00:00+00:00"
    },
    {
      "name": "dev-3",
      "role": null,
      "state": "off",
      "since": null
    },
    {
      "name": "rev-1",
      "role": "reviewer",
      "state": "headless",
      "since": null
    }
  ]
}
