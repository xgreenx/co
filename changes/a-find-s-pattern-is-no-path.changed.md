- **The pattern of a `find` that stops at a folder names no closed path:** `cd work; find . -name target -prune -o -print`
  runs also where `work/target` is closed.
