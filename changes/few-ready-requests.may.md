- **A repository has at most five open requests that are ready or finished:** the next `gh pr create`, a draft too, and the
  next `gh pr ready` are refused with the name of the open request that lies nearest, its author and the files both
  change. A draft is finished once its tests passed and its last commit is ten minutes old. Only a request that a member
  goes on with counts. `most_ready` of the repository's `[[main]]` row in `runs.toml` sets another number.
- **`co pr join <link>` puts the commits of your branch onto the branch of another request,** each with its author. The
  request's text lists the piece, its author is told, your own request is closed with a link and its rows go along. A
  conflict pushes nothing and names the files.
- **One that has to stand alone says why** in a line of its text: `Alone: <why>`. It joins no other, and waits for a place like the rest.
- **Where a repository has more already, the authors of the youngest hear which older one to join,** once for each request,
  with the command.
