- **Your build server gets the `co` of each version by itself.** The daemon builds it there at its start. A run that comes before
  waits for it, and says why where it does not come. Runs and the readings for the lints go by that program alone: the scripts
  `run.sh`, `send.sh` and `files.sh` are gone.
