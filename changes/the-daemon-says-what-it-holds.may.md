- **`co costs` ends with what the daemon keeps in memory now.** It asks the daemon, which counts each of its kept tables
  only then and holds no lock longer than that one count, and prints a line for each: its kind, how many entries it
  holds and how many of those belong to an open request, the bytes it holds and the bytes of its single largest entry.
  The bytes are an estimate each table makes of the buffers it owns. No text of a conversation leaves the daemon. The
  first table is the file diffs the open requests hold, whose patch text is most of their bytes.
