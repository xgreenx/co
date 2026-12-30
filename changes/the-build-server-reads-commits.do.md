- **Before this version serves, make your build server ready to read commits for the lints:** put this `server/run.sh` there, and
  the programs that "Setting it up" in `server/README.md` names. With the old script no push of a repository that leaves gets an
  answer from Clippy or the lints.
- **Name in `here` under `[leaves]` in `lanes.toml` each repository whose build reads a folder of `[reads]` in `compiles.toml`:**
  the server gets none of these folders, so such a build fails there.
