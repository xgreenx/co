- **A merge asks its builder which waiting rows it has built already.** Where rows that nobody took wait for a row whose last
  request merged, its builder is asked once, in the message that asks whether more is to come, and none of them is offered
  before the answer, or ten minutes. `co look built <task> <row> <row>...` ends each that is named with the merged requests and
  opens its look; a member it was meant for hears so.
- **Nobody is given the last look at a row that their own request built,** also where they never took the row, or it stands in
  another task.
