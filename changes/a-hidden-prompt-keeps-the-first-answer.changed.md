- **A review that stands again after a compaction leaves room for what the model's first answer read.** In a chat that another
  session's message started, the plugin keeps that answer with the results of its tools, so that the prompt cache holds the whole
  first request. `co` counts those results before it lays the review again, and says so where they leave no room.
