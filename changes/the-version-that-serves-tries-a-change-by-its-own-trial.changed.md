- **A change is tried by the trial of the version that serves, before it merges.** The check `ci` builds that version
  from its tag and has it try the new program as it tries the next version before it installs it: with its own steps and
  its own answers for GitHub. Where it refuses, `ci` fails with the words of its step, so a change that would keep every
  later version from coming live is seen before its merge.
