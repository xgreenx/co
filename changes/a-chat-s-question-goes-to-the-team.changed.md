- **The application in Slack passes on what it can't answer.** A question that no source answers for sure goes to the team, with
  what the asker and the application said before it in the thread, and nobody else's words. The asker reads at once that the team was
  asked. The answer comes into the thread while they may still ask there, and `co slack forget` takes both posts back.
  `team_an_hour`, `team_person_an_hour` and `team_kept_for_writers` under `[limits]` of `slack.toml` bound how many go on in an
  hour: 10, 3 and 3 without a line.
