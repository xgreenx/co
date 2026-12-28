- **Take the table `[versions]` out of `page.toml` before the update:** this version refuses the file while it stands.
  `co` no longer reads which versions a repository pins for two networks. The question `versions.read`, the view of the
  page and the page `versions` that a mention in Slack could quote are gone. A check in that repository can tell it.
