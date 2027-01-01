- **`co run add --commit <id> --mac <reason>` starts in every repository:** each such run goes over a copy of its commit, with no
  line in `lanes.toml`. What `made` of `server.toml` says for the repository, such as its packages, is made in that copy first.
  No package runs a script of its own there, and where something is made the run has a home folder of its own. A `made` line
  now has to work on your own machine too.
- **A commit that no copy can hold is refused with what to do instead:** one with submodules, or of a clone whose `origin` names
  no repository.
