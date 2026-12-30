- **Before this version serves, make your build server ready to read commits for the lints:** bring
  there the programs that "Setting it up" in `server/README.md` names. Without them no push of a repository that leaves gets an
  answer from Clippy or the lints.
- **Name in `here` under `[leaves]` in `lanes.toml` each repository whose build reads a folder of `[reads]` in `compiles.toml`:**
  the server gets none of these folders, so such a build fails there.
