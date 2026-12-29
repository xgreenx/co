- **A project whose origin is an ssh address is fetched and pushed as it is.** git reaches by ssh the host that the
  company's checkout or a `[[repository]]` has as its origin, with the key that ssh picks by itself, and no other host. A
  push goes only where the project's own checkout pushes: for a fork, set it there with
  `git remote set-url --push origin <address>`. Where ssh would ask for a passphrase or about an unknown host, it ends
  with an error. A `GIT_SSH_COMMAND` of yours starts in place of ssh; `core.sshCommand` does not. With the App, GitHub
  stays on https.
