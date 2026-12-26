- **The daemon asks git once what two commits differ by,** which holds the other, and which commits lie between them. That
  never changes, so it is kept in memory for whoever asks next, up to 256 MiB of patches. Before, each list of a request's
  files started four programs again each hour, though neither end had moved.
