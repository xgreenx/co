- **The build server runs the tests of a public project that nobody wrote a recipe for.** The first run of it has an image
  made with the project's packages for Rust and npm, and itself runs elsewhere; later runs go there. Nothing of the project
  runs while there is a network. Run `server/setup.sh` again: it makes the user `stranger` and the unit `build-stranger`.
  `server/README.md` names the limits.
- **The build server runs fifteen jobs at once in place of ten.** Processors and memory stood half unused while calls waited.
