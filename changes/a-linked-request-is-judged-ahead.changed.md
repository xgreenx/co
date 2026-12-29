- **The first `co self-merge try` of a request answers at once.** The daemon judges a request when a task links it, and keeps
  the answer. That costs GitHub four to five calls, once for each request.
