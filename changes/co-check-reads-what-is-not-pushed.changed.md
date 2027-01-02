- **`co check` answers on the folder as it stands, with what is not committed or not pushed.** Where Rust files changed since the
  last facts, the daemon builds the folder's files, and the call waits up to 100 seconds for them. The same files are built once.
  Where that build is not done, fails or is not to be had, the last facts answer as before: the answer says why, and each changed
  file is named as not read. The clone's index, branches and files stay as they are.
