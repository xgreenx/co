- **A set of `questions.toml` may take `approve = true`:** a reviewer is asked its questions at each review, and only an
  approve waits for the answers, given at the head it approves. A verdict with `changes` goes through without them.
- **The key `closing` of `questions.toml` is gone:** a file that holds it is refused. A set without a `role` and with
  `each_review = true` asks every reviewer.
