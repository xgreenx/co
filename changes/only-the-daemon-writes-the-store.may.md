- **Only the daemon writes the task store:** a command hands its write over and writes nothing by itself any more. While the
  daemon starts anew, the command waits for it up to a minute; where none answers, or one of another version does, it ends
  with "the write was not taken" and the store is as before. The first write of a new store still comes before its daemon.
  To mend the store by hand, a team lead, the manager or a person at a terminal sets `CO_STORE_REPAIR=<why>` for that one
  command. A manager whom only an open task names counts as one there.
