- **The questions and answers on a pull request are kept in a file of its own,** `answers/<owner>-<repo>-<n>.jsonl` in
  its task's folder, so that a write for one request no longer rewrites those of all others. `answers.jsonl` of a task
  is still read for a request without its own file, and the first new line for one brings its older lines along.
