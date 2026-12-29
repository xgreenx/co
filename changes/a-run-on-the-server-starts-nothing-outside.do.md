- **Put this `server/run.sh` on your build server.** A run finds `/run/user` empty there, so it no longer reaches the user's
  systemd, which could start a program outside the run's memory and time limits that went on after its end.
