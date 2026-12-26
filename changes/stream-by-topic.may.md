- **A page may ask `page.stream` with `by_topic=true`:** the answer then has each topic by itself, so another view brings
  only the topics that the page did not hold. The decisions and the open requests of a task are entries of their own
  there, `decided` and `requests`, and a row that moves no longer sends them again. The sample is
  `page.stream.by_topic.json`. Without the word the answer stays as it was.
