- **A coworker's request is reviewed in a conversation of its own for each role,** and read again in that same one, however long
  after and whoever reads. A coworker is somebody outside the staff whom GitHub names one of the repository's own people. Their
  requests shared a conversation with other work before, and a re-review began anew once the cache was gone.
- **Their new words stand at the start of a re-review,** before the change. A verdict on such a request answers each word that
  speaks to a finding of the reviewer's role. In a long thread the newest is printed, and `co pr words <link>` prints older ones.
- **What we find goes to the author as one comment that a team lead sends:** `co pr reply <link>` writes the draft with the findings
  and the answers, and `co pr reply <link> --send` posts it once. The lead of the task is asked once a round is over, or a word of
  theirs waits, and again for a finding that they pushed for and that its reviewer found not mended. After a merge the comment says what is for a next change. Nobody who linked the request is told to push.
- **A finding on such a request says `goes_out`:** `yes`, `money`, `keys` or `design`. A verdict without it is refused, and so is
  a `changes` without findings. All but `yes` stays out of the draft, and a comment that tells of it is not sent.
- **`[[kept_back]]` in `reviews.toml` keeps findings on files back** until the entry is taken out: `repo`, `paths`, `decision`.
- **A company without an App** gets the same draft: its lead posts the comment by hand and names its link as `posted`.
- **What the owner writes on such a request** goes to the team lead, as does a review without words.
- **The approval on GitHub and the merge wait** until the author was sent all of it.
