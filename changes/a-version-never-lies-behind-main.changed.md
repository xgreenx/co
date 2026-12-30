- **`co version` brings no version that lies behind the one that main names.** Main is read again before and after a trial, so
  a version whose request merged meanwhile gets no second one. An open request that main has passed is closed with a
  sentence, and `co pr merge` refuses it. `co version back` takes main back as before, and so does
  `co pr merge … --reverts <PR link>`.
