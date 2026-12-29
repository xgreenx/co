- **What answers a message is said by its sender, not read out of its words.** `co msg send` refuses a new message
  without one of these, and prints the same call with each. The daemon refuses it too:
  - `--ask`: an answer in words.
  - `--verdict <link>`, `--link <link>`, `--take <row>`, `--end <row>`, each as often as needed: those acts. The ask ends with
    the last of them. Its reader sees in the first line which ones are left.
  - `--notice`: nothing.
  - An answer with `--re` asks nothing back unless one of these flags says so.
- **An ask whose act can't come any more ends by itself,** as for a verdict on a pull request that merged, and its sender
  reads why.
- **A message stored by an earlier version** ends as it did there.
- **The end of a turn no longer names a notice whose words seem to ask something:** its sender said that it asks nothing.
