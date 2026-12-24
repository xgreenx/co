// `cargo run -p co-web --example samples` writes this file.

import type { Versions } from '../../answers.js'

export const versions: Versions = {
  "report": {
    "run": "https://github.com/acme/site/actions/runs/7",
    "at": "2026-05-04T08:15:00+00:00",
    "images": [
      {
        "name": "shop",
        "state": "same",
        "testnet": "1.4.0",
        "mainnet": "1.4.0",
        "hold": null,
        "releases": []
      },
      {
        "name": "timetable",
        "state": "testnet_ahead",
        "testnet": "2.2.0",
        "mainnet": "2.0.0",
        "hold": {
          "reason": "the new stops open in June",
          "owner": "dev-2",
          "expires": "2026-06-01",
          "pr": "https://github.com/acme/site/pull/9"
        },
        "releases": [
          "v2.1.0",
          "v2.2.0"
        ]
      },
      {
        "name": "scanner",
        "state": "testnet_only",
        "testnet": "0.1.0",
        "mainnet": null,
        "hold": null,
        "releases": []
      },
      {
        "name": "database",
        "state": "unparsed",
        "testnet": null,
        "mainnet": null,
        "hold": null,
        "releases": []
      }
    ]
  },
  "failed": null
}
