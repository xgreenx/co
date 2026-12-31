- **A review names the command that reads its code:** its text begins and ends with `co code --at <repository>@<commit>`, which
  works in any folder, and the message that starts a reader has it too. The daemon fetches the commit into the copy that readers
  open before it prints the review, also right after a push, so nobody looks for a clone.
