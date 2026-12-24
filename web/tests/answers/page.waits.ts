// What waits on a made-up company's owner.

import type { Waits } from '../../answers.js'

export const waits: Waits = {
  items: [
    {
      n: 1,
      by: 'lead-1',
      what: 'Offer delivery on Sundays?',
      recommend: 'yes',
      since: '2026-05-04T09:30:00Z',
      details: {
        task: 'T-0001',
        step: 'The calendar is built; Sunday is its last open day.',
        why: 'One in five orders asks for a Sunday.',
        act: [
          'Say yes or no to the manager',
        ],
        because: 'It costs one more driver and brings more than that.',
        choices: [
          {
            say: 'yes',
            then: 'The calendar opens Sundays from June.',
          },
          {
            say: 'no',
            then: 'Sunday stays grey in the calendar.',
          },
        ],
        takes: 'one answer',
        by: 'before June',
        undo: 'Close Sundays again; orders already placed are still driven.',
        holds: [
          {
            row: {
              task: 'T-0001',
              row: 'Calendar',
            },
          },
          {
            member: 'dev-1',
          },
        ],
      },
      mark: '1111111111111111111111111111111111111111111111111111111111111111',
      stand: null,
    },
    {
      n: 2,
      by: 'lead-1',
      what: 'Merge the calendar',
      recommend: 'yes',
      since: '2026-05-04T10:00:00Z',
      link: 'https://github.com/acme/site/pull/12',
      details: {
        task: 'T-0001',
        step: 'Written and reviewed.',
        why: 'Customers choose a day in it.',
        act: [
          'Open https://github.com/acme/site/pull/12 and press "Merge"',
        ],
        because: 'Every check has passed and rev-1 has approved it.',
        choices: [
          {
            say: 'yes',
            then: 'The shop shows it within the hour.',
          },
          {
            say: 'no',
            then: 'dev-1 changes what you name.',
          },
        ],
        takes: 'two presses',
        undo: 'Merge the change that takes it out again.',
      },
      mark: '2222222222222222222222222222222222222222222222222222222222222222',
      stand: {
        is: 'ready',
        mark: '5f1c',
        shown: {
          words: 'Merge',
          facts: [
            {
              name: 'Pull request',
              text: 'acme/site#12',
            },
            {
              name: 'Commit',
              text: '4be1d2f0c7a94e63b1a8d5520f9e7c3318d6a4b7',
            },
            {
              name: 'Merged',
              text: 'squash',
            },
            {
              name: 'Approval',
              text: 'yours, given first',
            },
            {
              name: 'Title',
              text: 'A calendar of the days without delivery',
            },
          ],
          notes: [],
          passkey: false,
        },
      },
    },
    {
      n: 3,
      by: null,
      what: 'Order new paper',
      recommend: 'yes',
      since: '2026-05-03T10:00:00Z',
      mark: '3333333333333333333333333333333333333333333333333333333333333333',
      stand: null,
    },
  ],
  blockers: [
    {
      blocker: {
        task: 'T-0002',
        id: 'B1',
      },
      by: 'dev-1',
      what: 'Which town comes second?',
      recommend: 'the one by the sea',
      since: '2026-05-04T10:30:00Z',
    },
  ],
  lists: [],
  hidden: 1,
  later: [],
  later_hidden: 0,
  unread: 0,
}
