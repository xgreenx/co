- **Give the user of the runs on your build server a systemd manager of its own, then put this `server/run.sh` there:** install
  `dbus-user-session` and call `loginctl enable-linger dev`. A run that takes more than 40 % of the machine's memory then ends
  alone; before, all runs shared one limit, and one could end another. Without the manager each run is refused, with the reason.
