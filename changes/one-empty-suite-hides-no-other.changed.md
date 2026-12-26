- **The state of the open requests is told also right after a push.** GitHub may leave one check suite of a new commit empty
  in its answer, and `co` then refused the answer for all requests. That one request is not told yet and is asked again.
