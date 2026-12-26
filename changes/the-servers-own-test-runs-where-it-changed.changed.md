- **The build server's own test runs only for a request that changes `server/`.** It waits for a minute in all, and each other
  request's check ends that much sooner. On `main` it runs each time.
