- **Lost events of GitHub come back within minutes:** once no event came for five minutes, the daemon asks GitHub for
  those whose delivery failed. It asks again while the silence lasts, and once more after the first event that ends it.
  The log says how many came back, and why it asked.
