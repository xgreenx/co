- **The daemon takes less memory for each message and each transcript entry:** what the usage count knows of a message,
  the place of its line in the log, and the ids of a transcript's entries stand in lists by their ids, without spare
  room.
