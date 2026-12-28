- **A change without code builds no index of who calls whom.** The head of a request that touches only texts, settings of a
  build or the versions of dependencies is not compiled, and `co callers` says that it touches no code. The newest commit of a
  main branch with nothing else since the last index waits until a request with code is compared with it.
