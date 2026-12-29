- **A run on this machine keeps how many tests ran:** `co run list` says it as the message of its end does, in place of `not
  known here`.
- **Tests that start in several packages at once are all counted:** `pnpm -r exec vitest run` gave the last package's number. A
  test that pytest expects to fail counts as one that ran.
- **A member is asked about GitHub's hourly limit only where their `gh` made at least as many calls as went uncounted.** Else a
  developer is asked, and the alert says first how much no counted call accounts for.
- **A version that costs more all the time is told:** once it served five full eight minutes, the middle of them is set
  against the middle of those of the three versions before.
