- **The pattern of a `find` that stops at a folder and shows files alone names no closed path:** `cd work; find . -name
  target -prune -o -type f -print` runs also where `work/target` is closed. A `find` that hands folders on keeps its
  pattern.
