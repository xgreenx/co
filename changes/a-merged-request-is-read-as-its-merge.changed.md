- **`co callers` answers for a merged request by its link.** It reads the commit that the request merged as against the one
  before it, with the compiler's lints and the call paths. Before, it said to ask again, and no later try helped. Where
  that commit changes fewer files than the request, it says which `--since` to give. A closed one is read from its head.
- **What a lint says keeps its backslashes,** so a printed pattern can be copied, and a line break in it becomes a space.
