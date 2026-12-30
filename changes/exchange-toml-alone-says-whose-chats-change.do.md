- **Name in `for` of `exchange.toml` whose chats go on with their next piece in the conversation of that piece,** and give the
  file what a new conversation begins as: `co init` lays both. `fresh_start` of `routing.toml` says nothing any more. A chat
  that `for` does not name keeps one conversation for all its work, and nobody empties it. `[leads]` of `fresh.toml` alone says
  when a team lead's long conversation ends.
- **Take `fresh_start` out of `routing.toml` and `alone` out of `limits.toml` once this version serves:** it reads the files
  either way, a later one refuses them.
- **Move `fresh.toml` out of the way for the update, and put it back without `for`, `after` and `latest`:** earlier versions
  refuse the file without them, and this one with them. Without the file nothing is summed up and no lead's conversation ends.
- **Take the table `[leaves]` out of `lanes.toml` for the update, and write it back without `programs`, `repositories`,
  `unpushed`, `guarded` and `pins`:** earlier versions refuse it without the first two, and this one with any of them. Without
  the table every run stays on this machine.
