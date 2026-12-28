- **A reviewed change goes into the main branch of a repository on this computer:** `co change merge C-0001`. The daemon
  merges the very commit that the reviewers approved, once every review is in and each test of `[[gate.merge.tested]]`
  passed on its files. It overwrites no file that somebody changed in the checkout. In a new company the manager and the
  developer may merge.
