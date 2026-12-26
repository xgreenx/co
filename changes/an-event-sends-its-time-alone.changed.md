- **An event of a request sends an open page its time alone:** `page.stream` sent the task's whole entry again, with all
  its decisions, since the request's `since` stood in it and moved with each event. `since` is null now, in `page.tasks`
  too.
