- **A change of the settings alone no longer restarts the daemon:** `co update` asks it, and it reads each file of `build/`
  again as it runs. A duty whose settings changed is made anew once its turn has ended; the others go on. A file that did
  not read at the start is taken once it does.
- **What the process is built on still needs a start,** and then all changes wait for it: `app.toml`, what the roles are
  called, the store's `writer`, `follow` of `version.toml`, `quiet` and `site` of `page.toml`, and a `docker.toml` that
  comes or goes.
