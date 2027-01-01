- **A closed chat is called only through one whose plugin says that it can:** some plugins took a call and dropped it, and
  nothing told them apart. A chat keeps the plugin that it started with, and one from before `inbox-push` 0.6.0 does not say
  it: none goes through such a chat any more, those on 0.5 included, which passed calls on, until `/reload-plugins` is typed
  there. It costs no call, and the managers read in which chat to type it. Calls that were counted before come back once.
