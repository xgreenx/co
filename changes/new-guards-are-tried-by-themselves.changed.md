- **The new guards of a contract are tried without anybody asking:** once a request of the company is ready and the
  compiler has read both sides, the daemon has each guard switched off in turn on the other machine, behind every run that somebody
  waits for. It does so once for a request, at the first ready head that adds a guard: no push after it, and no run that was taken out,
  starts it again. Nothing waits for it. A request into another branch than the default one gets no such run by itself.
- **The end of such a run names each guard without which every test still passes,** with its file and line, and leaves it to
  the author whether to add a test. Before, the author had to type `co pr link` again to read them.
