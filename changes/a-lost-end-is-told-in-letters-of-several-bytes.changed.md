- **A failed command that prints Cyrillic says too that its end is lost.** `co hook failed` added the characters of the
  missing middle to bytes, so an output in letters of several bytes seemed shorter than the limit. Each missing character
  now counts as many bytes as one of the part that came has on average.
