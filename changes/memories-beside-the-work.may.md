- **The daemon can look for the memories that fit a member's step while the work goes on.** `co hook post`, `failed`, `prompt` and
  `stop` tell it of each call, prompt and last words, and a later hook hands over what a look found, once, with the step that it was
  about. Nothing waits for a look and nothing is refused. No finder is built in yet, so nothing is looked for.
  - `co memory on <member>` turns it on for one member and `co memory on` for all, which a manager or a team lead may; `co memory off`
    ends it for all, and every member may. Both hold at once, in the sessions that run too. It is off until somebody turns it on.
  - `~/.local/state/co/memory-looks.jsonl` gets one line for each look that ended: when, how, the ids of what it found, its dollars and how many
    calls later it was read. No word of a conversation stands in it.
