// What a made-up company's machine could delete.

import type { DiskKind, DiskLook } from '../../answers.js'

const kind = (kind: string, name: string, more: Partial<DiskKind>): DiskKind => ({
  kind,
  name,
  frees: 'mac',
  ticked: true,
  mark: `${kind}-1`,
  bytes: 0,
  things: 0,
  goes: [],
  stays: [],
  ...more,
})

export const disk: DiskLook = {
  looked_at: '2026-05-04T10:00:00Z',
  looking: false,
  failed: null,
  free: 61_203_283_968,
  docker_off: false,
  kinds: [
    kind('builds', 'Build folders', {
      bytes: 52_000_000_000,
      things: 2,
      goes: [
        { name: 'work/site/target', bytes: 40_000_000_000 },
        { name: 'work/timetable/target', bytes: 12_000_000_000 },
      ],
      stays: [{ name: 'work/calendar/target', why: 'a build runs in it' }],
    }),
    kind('caches', 'Caches', { bytes: 4_300_000_000, things: 1, goes: [{ name: 'downloads of npm', bytes: 4_300_000_000 }] }),
    kind('images', 'Images', { frees: 'docker', bytes: 850_000_000, things: 1, goes: [{ name: 'postgres:17', bytes: 850_000_000 }] }),
    kind('build_cache', 'Build cache', { frees: 'docker', ticked: false, bytes: 6_000_000_000, things: 1, goes: [{ name: 'a layer of the shop', bytes: 6_000_000_000 }] }),
  ],
  freeing: null,
  run: null,
  run_failed: null,
}
