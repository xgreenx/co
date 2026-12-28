- **The daemon asks the question about a request's design by itself,** once for a request, before it calls the request's
  architect. The call says what an architect with an empty memory answered at which commit, or why no answer came. No
  failed or late question holds the call, and a waiting seat can be taken. `co shape ask --code` stays for the requests of
  people outside the staff, and for an architect who asks again at another commit.
- **The event `shape-asked` keeps the commit whose code was read** as `head`. A version before this one passes over it.
