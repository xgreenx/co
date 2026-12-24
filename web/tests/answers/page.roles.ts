// `cargo run -p co-web --example samples` writes this file.

import type { Roles } from '../../answers.js'

export const roles: Roles = {
  "roles": [
    {
      "id": "developer",
      "title": "Developer",
      "description": "Builds what the plan names, with a test for each change.",
      "model": "opus",
      "effort": "medium",
      "tools": [
        "Read",
        "Edit",
        "Bash"
      ],
      "skills": [
        "plain-words"
      ],
      "opens": [
        {
          "when": "before a change of the shop",
          "what": "docs/shop.md"
        }
      ],
      "prompt": [
        {
          "depth": 0,
          "title": null,
          "text": "---\nname: developer\n---\nYou build the shop."
        },
        {
          "depth": 1,
          "title": "How you work",
          "text": "Write the test first.\n\n- One change at a time.\n- <b>No markup</b> of yours is drawn."
        },
        {
          "depth": 2,
          "title": null,
          "text": null
        },
        {
          "depth": 2,
          "title": "When you are done",
          "text": "Say what you did not check. Load `plain-words` for it."
        }
      ],
      "members": [
        {
          "name": "dev-1",
          "current": true
        },
        {
          "name": "dev-2",
          "current": false
        },
        {
          "name": "dev-3",
          "current": null
        }
      ],
      "reviews": [],
      "changed": {
        "at": "2026-05-03T15:00:00+00:00",
        "subject": "Ask for the test first",
        "pr": {
          "owner": "acme",
          "repo": "site",
          "number": 8
        }
      }
    },
    {
      "id": "reviewer",
      "title": "Reviewer",
      "description": null,
      "model": "opus",
      "effort": "high",
      "tools": [
        "Read"
      ],
      "skills": [],
      "opens": [],
      "prompt": [
        {
          "depth": 0,
          "title": null,
          "text": "---\nname: reviewer\n---"
        },
        {
          "depth": 1,
          "title": "What you look for",
          "text": "What breaks an order."
        }
      ],
      "members": [
        {
          "name": "rev-1",
          "current": true
        }
      ],
      "reviews": [
        {
          "asked": "always",
          "any_of": [
            "reviewer"
          ],
          "paths": []
        },
        {
          "asked": "security",
          "any_of": [
            "reviewer",
            "auditor"
          ],
          "paths": [
            {
              "repo": "acme/site",
              "globs": [
                "pay/**",
                "login/**"
              ]
            }
          ]
        }
      ],
      "changed": {
        "at": "2026-05-01T06:00:00+00:00",
        "subject": "Write the roles",
        "pr": {
          "owner": "acme",
          "repo": "site",
          "number": 3
        }
      }
    }
  ],
  "unread": 0
}
