- **A failed command whose output lost its end says so again.** Claude Code keeps the first 30,000 bytes of it, or as many
  as the settings say, and then takes out the middle, so that 10,000 characters stay. `co hook failed` compared those with
  the limit and said nothing. It now counts the middle too, and names the messages that stood there.
