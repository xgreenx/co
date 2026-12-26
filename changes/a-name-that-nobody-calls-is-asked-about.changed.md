- **The lint `no-caller` asks about each function and constant that a change adds without a caller outside tests, or whose
  last caller it takes out,** also in a file that the change does not touch. It goes by the index of who calls whom that
  the daemon keeps, and starts as `told`. A name that a new line may mean counts as called until the index of the
  request's head tells.
