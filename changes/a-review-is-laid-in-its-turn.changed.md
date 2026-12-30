- **No chat waits for what is read for the review of another one.** The daemon starts the chats that go on with a row first, and
  takes each review in a pass of its own. A review that was laid into a chat just before the daemon stopped counts as printed
  there, so its reader's next take tells only what is new.
