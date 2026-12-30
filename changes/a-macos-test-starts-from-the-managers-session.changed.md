- **A macOS test of a commit starts from the manager's own session too.** `co run add --commit <SHA> --mac macos -- <test>`
  is taken there where no sandbox holds the session, as it is from a terminal. A member's session, and any that a sandbox
  holds, is refused as before.
