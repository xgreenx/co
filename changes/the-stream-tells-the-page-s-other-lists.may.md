- **`page.stream` tells seven more topics:** `switches`, `notes`, `gripes`, `wishes`, `roles`, `messages` and `day`. Each
  comes as a head of its own name, which keeps the order and the counts, and its items one an entry: `note`, `gripe`,
  `wish`, `role`, `message` and `happened`. `messages` holds the messages between members of the last 30 minutes, and
  `day` the tasks' events of the last 60 seconds, each with `n`, its place among the events of the same task and moment;
  an entry leaves as it leaves its window. A page that asks for none of them hears what it heard before.
