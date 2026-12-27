- **A session that `co` starts gets the settings file it is given:** `.claude/settings.json` of the main checkout, beside
  the user's own settings. It reads no settings, `CLAUDE.md`, skills or agents of the folder it starts in, whose copy may
  be older. While that file is not there, no session starts.
