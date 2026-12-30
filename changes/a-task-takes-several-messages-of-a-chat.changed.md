- **A task takes several messages from Slack, each with a row and a thread of its own:** `co task new --into <task> --row <row>`
  gives it another one. A cancel ends that message's work alone, and no thread hears of another one's pull requests.
  `co task thread <task>/<row> --slack <S-…>` says which message's thread hears of the row, and `co slack say` names such a
  message by its row, `T-…/<row>`, or its number.
