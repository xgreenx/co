- **The application in Slack answers from the version that users have.** A source of `slack.toml` names the workflow that
  deploys it, `at = { live = { workflow = "deploy.yml", event = "workflow_dispatch" } }`, and is read at the commit of its
  last run that succeeded. A private repository is read where its source says `private = true`, signed in as the App. The
  answerer hears each repository's version, whether a later deployment has not succeeded, and which it can't read now.
