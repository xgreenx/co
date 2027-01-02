- **A check can name a group of steps, such as `outside` or `lasting write`.** The list stands in
  `intents/<owner>/<name>/groups.txt` of the company's build folder, one for each repository, and `co check` reads it by itself.
  The name then stands wherever a step does, and behind `in` where all its steps are calls. Several steps with `or` between them
  count as one without a name. A name in the list that the code no longer has is told with its group and line, and what rests on
  its absence is "can't tell". `co-intents --groups <list>` takes such a file.
