- **`co update` says when the old version goes on serving:** a daemon that launchd did not start keeps the program it was
  started on. The update's last line now names that program, its pid and how to start the new one. It ends no process.
