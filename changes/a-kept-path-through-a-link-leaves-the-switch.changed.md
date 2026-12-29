- **The lock refuses each `kept` of `[lock.readers]` that would hold the lock's own switch:** one that reaches it through
  a link too, and one such as `~/work/**/lock`, whose names close wherever they stand. Before, such a path was taken, and
  nobody under the readers' lock could switch it off.
