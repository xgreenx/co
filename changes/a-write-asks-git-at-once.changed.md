- **A write to the store asks git its three questions at the same time.** They ran in turn under the store's lock, which each
  other writer waits for: 98 ms, now 65, on a store of some 8,000 files.
