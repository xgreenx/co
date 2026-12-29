- **Give the application the right `files:read`** at https://api.slack.com/apps, under OAuth & Permissions, and install it to the
  workspace again. Where Slack then shows another `xoxb-` token, type it in with `co slack key`. Without the right the application
  says that a file did not load.
- **Restart the daemon before the application:** a daemon of an earlier version refuses a task or a question that has files.
