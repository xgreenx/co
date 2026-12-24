// `cargo run -p co-web --example samples` writes this file.

import type { MergeTitles } from '../../answers.js'

export const titles: MergeTitles = {
  "titles": [
    {
      "pr": {
        "owner": "acme",
        "repo": "site",
        "number": 28
      },
      "title": "Show the opening hours"
    },
    {
      "pr": {
        "owner": "acme",
        "repo": "site",
        "number": 31
      },
      "title": "Print the menu for summer"
    }
  ]
}
