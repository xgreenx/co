//! What each of the two members does, as a script for `/bin/sh`.

use std::path::Path;

use crate::stranger::Stranger;

/// The task, its row and the change that a new company has first.
pub(crate) const TASK: &str = "T-0001";
const ROW: &str = "First";
const CHANGE: &str = "C-0001";

/// A member of the new company.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Member {
    Reviewer,
    Developer,
}

impl Member {
    /// Each, in the order of their starts.
    pub(crate) const ALL: [Member; 2] = [Member::Reviewer, Member::Developer];

    /// Its role, which names its files too.
    pub(crate) const fn role(self) -> &'static str {
        match self {
            Member::Reviewer => "reviewer",
            Member::Developer => "developer",
        }
    }

    /// Its script. `co start` may give a member no variable, so the paths stand in the text. A file in the home tells the
    /// other one to go on, and `<role>.ended` holds the script's exit code. Nobody may be there to end a member after the
    /// proof, so its waits end with the home. The developer tries a merge without the reviewer's verdict for `refused` seconds:
    /// a merge waits for the change's check too, so the first refusal may be of that.
    pub(crate) fn script(self, stranger: &Stranger<'_>, refused: u32) -> String {
        let (home, co) = (stranger.home.display(), stranger.co.display());
        let role = self.role();
        let begins = format!(
            "exec > {home}/{role}.log 2>&1\n\
             trap 'echo $? > {home}/{role}.ended.new; mv {home}/{role}.ended.new {home}/{role}.ended' EXIT\n\
             waits() {{ [ -e {co} ] || exit 1; sleep \"$1\"; }}\n\
             set -eux\n"
        );
        begins + &self.work(&stranger.home, &stranger.co, refused)
    }

    fn work(self, home: &Path, co: &Path, refused: u32) -> String {
        let (home, co) = (home.display(), co.display());
        match self {
            Member::Developer => format!(
                "{co} take {TASK} {ROW}
git worktree add -b first-change {home}/developer main
cd {home}/developer
echo 'Our first change.' > first.txt
git add first.txt
git commit -m 'The first change'
git rev-parse HEAD > {home}/head.new
echo 'Our first change.' | {co} change open {TASK} --body-file -
{co} verdict {TASK} {CHANGE} approve --sha \"$(cat {home}/head.new)\" || echo 'an author has no verdict'
for _ in $(seq {refused}); do
  if {co} change merge {CHANGE}; then
    echo 'the change was merged without a verdict of its reviewer' >&2
    exit 1
  fi
  waits 1
done
mv {home}/head.new {home}/opened
until [ -e {home}/reviewed ]; do waits 0.2; done
# Until its check has passed.
until {co} change merge {CHANGE}; do waits 1; done
"
            ),
            Member::Reviewer => format!(
                "until [ -e {home}/opened ]; do waits 0.2; done
head=$(cat {home}/opened)
git show --stat \"$head\"
{co} verdict {TASK} {CHANGE} approve --sha \"$head\"
touch {home}/reviewed
"
            ),
        }
    }
}
