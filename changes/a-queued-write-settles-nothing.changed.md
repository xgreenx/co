- **A write of the task store that waited for another one goes on at once when its turn comes.** It asks git for the files
  that the write before it changed, and brings the store to its last commit only where one of them was edited, where a
  write was cut or where the branch moved without co. Every write that had waited did so before, under the store's lock.
