- **A command that writes takes the tasks and plans as the store keeps them,** and reads again only those it changes itself.
  Each look within a write read the log and the plan of every task anew: nine files for each task in one `co finish`.
