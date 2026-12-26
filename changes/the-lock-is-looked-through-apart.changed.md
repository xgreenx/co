- **`co settings check` no longer goes through every file of the places that the lock closes,** which took seconds. It still
  compares the lock's laid files and the places themselves with the table.
- **`co lock check` prints what reads under the lock all the same:** a file in a closed place with a second name, or a link
  that leads out of one. `co lock on` and `co settings lay --lock` print it too. The daemon looks once a day and after each
  change of the lock. The look tells a count, and `co lock check` prints the places to a lead.
