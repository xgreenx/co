- **The application in Slack reads files:** pictures (PNG, JPEG, WebP, GIF), PDFs and texts such as a log, beside the
  question, in its thread, or alone. It reads four for a message, 7 MiB together, and says of each by its number what it
  read or why it left it out: another kind, too large, a password, a credential in it, or not handed over by Slack.
- **A file goes to the team with its task or its question,** where whoever wrote that sent it too. A session without tools
  looks at each picture and each PDF first, and one that may show a credential stays out. The message names the path of each.
- **`co slack forget` deletes the files of a message too,** but for one that another message holds as well. What a session has
  read of it stays there.
- **`co slack ask` takes files:** `files = ["error.png"]` in a `[[question]]`, from the folder of the TOML file.
