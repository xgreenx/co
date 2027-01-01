- **A decision keeps the owner's whole message, and whoever builds, designs or reviews a row reads it:** `co decision add
  --message "<a few words of it, or its id>"` finds the one message in the manager's own conversation and keeps it in the
  decisions log, whole and unchanged from then on. `--on "<text>"` or `--item <n>` keeps the question that it answers. A take, a
  hand-in and a review print each message once in a conversation: the question, the message, the part that the row answers
  between ⟪ and ⟫, what of it is over, and then the summaries. A later one prints the part to answer again and names the rest by
  its decisions. The list of summaries that a take and a design's call printed
  is gone.
- **A manager reads a message before every member can:** where it holds more than the words named, `co decision add` prints it
  and asks for `--keep "<task>=<words>"`, the words that stay with that task's members, or `--keep none`; so it does where its id
  names it. It refuses a text that names such a task outside of the kept words, and a decision whose own words hold some of
  them. Words marked by a later
  decision leave every text of an earlier one: recall, the list, the page of a task. A feature answers no marked and no pasted
  words. A message that a closed task has recorded gives another task's intake the named words alone. A credential is cut out of the message, the question and the line of the
  intake.
- **`co decision show` says how sure it is that the owner typed the words:** typed in the manager's chat, typed on the page, or
  not proven; and whether the conversation says the same today.
- **The page opens at one message:** `page.talk` takes `said`, the id of a message or of a word, and answers the part around
  it.
