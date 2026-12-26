- **`co update name` is gone:** only the hook after a merge asked it. A script of yours that runs it reads
  `readlink bin/co-current` in its place, once `co update` ended. `co settings lay` writes the hook without it.
