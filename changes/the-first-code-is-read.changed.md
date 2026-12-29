- **The lints read the first code of a repository.** A branch that begins from a commit without code is compared with nothing,
  so that all of its code counts as new. Before, each of its files was told as not read, and no later try helped. What of
  such a change can't be read is now told as its own fault, and the guards of its contracts are asked about.
