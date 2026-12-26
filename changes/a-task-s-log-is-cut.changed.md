- **A task's log past 256 kB is closed as a part,** `events-0001.jsonl` and on, by the write that adds the next line, in the
  same commit. That line begins the new `events.jsonl`. Each line stays, and each write stores a short file again, not
  the whole history. A `co` from before logs in parts reads only the newest file.
