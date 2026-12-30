- **A question or a task from Slack reaches the manager with the thread it stands in:** each message with who wrote it,
  their role, its time, its links and the names of its files. One that stands in no thread brings the last messages of
  its channel, 20 of one day at most. What an alert shows beside its text is read too. The
  preview of a page and a message passed on stand by themselves, as the words of somebody else than who posted them.
- **`manager_reads` of `slack.toml` says whose words the manager reads there,** beside those of whoever asked and of the
  application: `"askers"`, who may ask, without a line; `"members"`, each full member of a listed workspace too; or
  `"everybody"`, with guests, programs, linked pages and messages passed on. Of the others the message counts how many
  messages and how many people there are. A version before this one refuses a file with the line. A credential is never kept.
- **`co slack thread S-0007` prints all that is kept of it,** where the message quotes only the end. An assistant gets
  everybody's words there, any other member the same choice as the message.
- **`co slack forget` of any message of a thread lets go of the whole thread that was kept with it.** The
  message's name is kept without its words, so that no later question or task brings that thread again.
- **Take the daemon to this version before the application.** A version before this one doesn't read the record of the
  chat once this one has written a thread there.
