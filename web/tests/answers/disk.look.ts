// `cargo run -p co-web --example samples` writes this file.

import type { DiskLook } from '../../answers.js'

export const disk: DiskLook = {
  "looked_at": "2026-05-04T10:20:00+00:00",
  "looking": false,
  "failed": null,
  "free": 61203283968,
  "kinds": [
    {
      "kind": "builds",
      "name": "Build folders",
      "ticked": true,
      "up_to": false,
      "bytes": 52000000000,
      "things": 2,
      "mark": "54e688a95e47d1c9f9db9b93ae8828c16a3e7831f514197293dd4cfa3657973e",
      "goes": [
        {
          "name": "work/site/target",
          "bytes": 40000000000
        },
        {
          "name": "work/timetable/target",
          "bytes": 12000000000
        }
      ],
      "stays": [
        {
          "name": "work/calendar/target",
          "why": "a build runs in it"
        }
      ]
    },
    {
      "kind": "caches",
      "name": "Downloaded packages",
      "ticked": true,
      "up_to": false,
      "bytes": 4300000000,
      "things": 1,
      "mark": "91ec3b7fa67517977833040e99d28886f3f2ae0d900edc448814d22200ef3e03",
      "goes": [
        {
          "name": "downloads/npm",
          "bytes": 4300000000
        }
      ],
      "stays": []
    },
    {
      "kind": "packages",
      "name": "Installed packages",
      "ticked": true,
      "up_to": true,
      "bytes": 12400000000,
      "things": 1,
      "mark": "d66c4b74658a3875899d803620d72de25e8844fc3debeadc2ff6fdc531fe5e84",
      "goes": [
        {
          "name": "work/site/node_modules",
          "bytes": 12400000000
        }
      ],
      "stays": []
    },
    {
      "kind": "images",
      "name": "Docker images",
      "ticked": false,
      "up_to": true,
      "bytes": 0,
      "things": 0,
      "mark": "6155c6f758c1b7d1463bc824c821f4e0a5f3a17944efaa2c3a104d72298dd71d",
      "goes": [],
      "stays": []
    }
  ],
  "docker_off": false,
  "by_settings": false,
  "freeing": null,
  "run": null,
  "run_failed": null,
  "docker": null
}
