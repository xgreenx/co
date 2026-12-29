- **The build that a finished request waits for gets the cores of this machine first.** The build of the next version, an
  update's own build and the runs of the queue here step back for it: on macOS they start in the class `utility`, on Linux
  with a niceness of 5. Before, the request's build stepped back for them.
