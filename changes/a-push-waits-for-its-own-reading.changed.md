- **A push waits for the reading of its own commit alone** where a build server reads for the lints: the commit of main that it
  changes is read beside it, and a head whose merge waits is read after its answer. The server reads four commits at a time in
  place of one, once it has this version's `server/run.sh`. The daemon's log tells how long each reading and its steps took.
