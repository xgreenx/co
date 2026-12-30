- **A step that is refused over unread messages leaves them unread** in a Claude Code session: the refusal names each with its
  sender, and the hook behind the call brings the text. Before, `co` printed the text with the refusal and counted it as read, so
  a message was lost where a script had sent that output to a file. `co hook failed` now brings unread messages as `co hook
  post` does. A caller without hooks, as a terminal, still has the text printed with the refusal.
