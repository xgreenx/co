- **`co pr take` prints the change under review itself,** in place of the names of files: the ask, the whole diff with
  each changed function and each deleted file, the callers, the tests, the small files that the change names, what its
  functions use, and the form. No line of a file stands there twice. The first line names its size. It prints 30,000
  characters at once. Where the settings of Claude Code raise `bashOutputMaxChars`, put the same number into
  `CO_OUTPUT_SHOWN` under their `env`: it prints as many then, up to 128,000; what is longer comes by `co pr take <link>
  --part <n>`, whose commands the first part names. The form names each part that was not printed, and a second take at
  the same commit prints the ask and the form alone. A reviewer asked again gets the whole change where another's
  `changes` stand. Of the decisions it lists those of the row, and counts the others with the commands that print them.
