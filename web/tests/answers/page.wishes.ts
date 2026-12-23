// What a made-up company's owner wished for.

import type { Wish, Wishes } from '../../answers.js'

const wish = (number: number, wish: string, state: string, more: Partial<Wish> = {}): Wish => ({
  number,
  kind: 'wish',
  section: 'The shop',
  wish,
  what: null,
  said: null,
  state,
  written: null,
  rows: [],
  lost: [],
  prs: [],
  ...more,
})

export const wishes: Wishes = {
  wishes: [
    wish(1, 'Close a day', 'live', {
      kind: 'action',
      section: 'What you do on the page',
      what: 'The calendar shows it grey at once.',
      said: '2 May',
      prs: [
        { owner: 'acme', repo: 'site', number: 12 },
        { owner: 'acme', repo: 'site', number: 14 },
      ],
    }),
    wish(1, 'A calendar of the days without delivery', 'in work', {
      said: '1 May, 10:00',
      written: 'planned',
      rows: [
        { task: 'T-0001', row: 'Calendar', state: 'held' },
        { task: 'T-0001', row: 'Paper', state: 'done' },
      ],
    }),
    wish(2, 'Stops by the sea', 'in work', {
      written: 'in work',
      rows: [
        { task: 'T-0002', row: 'Stops', state: 'done' },
        { task: 'T-0002', row: 'Ferry', state: 'dropped' },
      ],
    }),
    wish(3, 'A second colour', 'with you', { lost: [{ task: 'T-0001', row: 'Colour' }] }),
    wish(4, 'A paper catalogue', 'dropped: nobody asked for one'),
    wish(5, 'Gift cards', 'built: the till takes them from Monday on'),
    wish(6, 'A bell at the door', 'hangs since 2 May, 21:30, and rings'),
  ],
  unread: 0,
}
