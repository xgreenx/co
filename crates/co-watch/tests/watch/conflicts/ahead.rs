//! Who hears of a conflict before the ready request that brings it merges, and how a branch takes in the squash of one
//! that it holds.

use std::process::Command;

use co_core::Build;
use co_fixtures::{
    settings::off,
    staff::hired,
};
use co_store::{
    roster::FOLDER,
    settings::SettingsSet,
};

use super::*;

/// The settings of the sample company.
const SAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../co-fixtures/build");

/// Who links the ready request, and by which name others know them.
const OTHER: (&str, &str) = ("local_peer", "dry-peer");

/// Lays the sample company's settings, with `row` for the repository whose main branch is watched and `method` for how
/// requests merge.
fn telling(row: &str, method: &str) -> impl FnOnce(&Path) -> SettingsSet {
    move |folder| {
        fs::create_dir_all(folder).expect("a folder");
        for file in fs::read_dir(SAMPLE).expect("the sample") {
            let file = file.expect("a file");
            if file.path().is_file() {
                fs::copy(file.path(), folder.join(file.file_name())).expect("a copy");
            }
        }
        let rows = format!(
            "[[main]]\nrepo = \"{REPO}\"\nworkflows = {{}}\nrepair = \"30m\"\n{row}\n"
        );
        fs::write(folder.join("runs.toml"), rows).expect("the rows");
        let approvals = folder.join("approvals.toml");
        let text = fs::read_to_string(&approvals).expect("the approvals");
        let sample = format!("\"{REPO}\" = \"squash\"");
        assert_eq!(text.matches(&sample).count(), 1);
        let asked = format!("\"{REPO}\" = \"{method}\"");
        fs::write(approvals, text.replace(&sample, &asked)).expect("the method");
        SettingsSet::of(&Build::at(folder)).expect("the settings")
    }
}

/// The advice where nobody is to build on the ready one.
const ALONE: &str =
    "Leave these lines until it has merged, and take `main` in once then.";

/// The advice to the author of one that is ready too.
const SECOND: &str = "Whichever merges second takes `main` in once, then.";

impl Desk {
    /// A company that tells of conflicts ahead and squashes, whose request 9 is a draft.
    fn ahead() -> Desk {
        let mut desk = Desk::of(telling("conflicts_ahead = true", "squash"));
        desk.drafts(true);
        desk
    }

    /// Has GitHub tell whether request 9 is a draft.
    fn drafts(&mut self, draft: bool) {
        self.head().draft = draft;
        self.news.hear(&event(Kind::PullRequest, Some(9), None));
    }

    /// Commits `text` in [`FILE`] on top of `from` as the head of request `n`, and leaves the work tree at it.
    fn commits(&mut self, n: u64, from: &str, text: &str) -> Head {
        let work = self.work();
        work.run(&["checkout", "-q", "--detach", from]);
        self.put(FILE, text);
        work.commit_paths(&["."], "A request");
        work.run(&[
            "push",
            "-q",
            "-f",
            "origin",
            &format!("HEAD:refs/pull/{n}/head"),
        ]);
        Head {
            sha: commit_id(&work.head()),
            draft: false,
            branch: format!("branch-{n}"),
            ..self.head().clone()
        }
    }

    /// Has `author` open the ready request 10, with `text` in [`FILE`].
    fn readies(&mut self, author: &str, text: &str) {
        let head = self.commits(10, "origin/main", text);
        self.links_as(author, 10, head);
    }

    /// Lands `text` in [`FILE`] on main as the squash of request 10, which is merged then.
    fn squashes(&mut self, text: &str) {
        let mut merged = self.head().clone();
        merged.state = PrState::Merged;
        self.stands(pull(10).to_string(), merged);
        self.news.hear(&event(Kind::PullRequest, Some(10), None));
        self.work()
            .run(&["checkout", "-q", "--detach", "origin/main"]);
        self.put(FILE, text);
        self.lands("The ready one (#10)");
    }
}

/// The notice of request 9 that 10 goes before it, with the advice of a repository that squashes.
fn ahead() -> Tell {
    let ready = pull(10);
    let text = format!(
        "T-0001: {URL} conflicts with each of these, which are ready to merge:\n- {ready}, {}'s: {FILE}\nSolve it now, on top \
         of {ready}: `git fetch origin branch-10 && git merge FETCH_HEAD`. Push, then put your request onto it: `gh pr edit \
         {URL} --base branch-10`. It then shows your own lines alone, and merges after that one. Once that has merged, \
         `main` goes in without the same conflict: where it needs a command, you hear it. Or leave these lines until then, and take `main` in once.",
        OTHER.1
    );
    Tell::notice(at_its_work(), text, Wake::Ride)
}

/// Breaks: tell the author of the ready one; tell a pair at each look or each push; wake for it; or forget at a new read of
/// the request that it was told.
#[test]
fn a_draft_s_author_hears_once_of_the_ready_request_it_will_conflict_with() {
    let mut desk = Desk::ahead();
    desk.readies(OTHER.0, "the ready one\ntwo\n");
    assert_eq!(desk.look(), [ahead()]);
    let head = desk.commits(9, "origin/main", "the request again\ntwo\n");
    desk.head().sha = head.sha;
    desk.news.hear(&event(Kind::PullRequest, Some(9), None));
    assert_eq!(desk.look(), [], "it was told");
    assert_eq!(desk.files(), None, "it merges into main still");
}

/// The kept answer says that they merge where git would find a conflict, so a second try shows. Break: try two heads again.
#[test]
fn two_heads_already_tried_are_not_tried_again() {
    let mut desk = Desk::ahead();
    desk.readies(OTHER.0, "the ready one\ntwo\n");
    assert_eq!(desk.look(), [ahead()]);
    let request = desk.told.0.get_mut(&pull(9)).expect("the request");
    let met = request.meets.get_mut(&pull(10)).expect("the ready one");
    met.files.clear();
    desk.news.hear(&event(Kind::PullRequest, Some(9), None));
    assert_eq!(desk.look(), []);
}

/// Break: tell where the settings do not say so, or advise a branch on top of the ready one where its commits land anew, or none where
/// they land as they are.
#[test]
fn the_settings_of_a_repository_say_whether_and_what_its_authors_hear() {
    let ahead = ahead();
    let on_top = ahead.text.lines().last();
    for (row, method, heard) in [
        ("", "squash", None),
        ("conflicts_ahead = false", "squash", None),
        ("conflicts_ahead = true", "rebase", Some(ALONE)),
        ("conflicts_ahead = true", "merge", on_top),
    ] {
        let mut desk = Desk::of(telling(row, method));
        desk.drafts(true);
        desk.readies(OTHER.0, "the ready one\ntwo\n");
        let told = desk.look();
        let last = told.first().and_then(|tell| tell.text.lines().last());
        assert_eq!(last, heard, "{row}, {method}");
    }
}

/// Breaks: advise a branch on top of one that lacks commits of main which the request holds, so that it shows those as its
/// own; or none on top of one that holds more of main.
#[test]
fn a_draft_that_holds_more_of_main_than_the_ready_one_is_told_to_leave_the_lines() {
    let ahead = ahead();
    let on_top = ahead.text.lines().last();
    for (newer, heard) in [(9, Some(ALONE)), (10, on_top)] {
        let mut desk = Desk::ahead();
        let work = desk.work();
        work.run(&["checkout", "-q", "--detach", "origin/main"]);
        let start = work.head();
        desk.put("beside.txt", "main goes on\n");
        desk.lands("Beside both (#11)");
        let from = |n| {
            if n == newer {
                "origin/main"
            } else {
                start.as_str()
            }
        };
        let head = desk.commits(9, from(9), "the request\ntwo\n");
        desk.head().sha = head.sha;
        let head = desk.commits(10, from(10), "the ready one\ntwo\n");
        desk.links_as(OTHER.0, 10, head);
        let told = desk.look();
        let last = told.first().and_then(|tell| tell.text.lines().last());
        assert_eq!(last, heard, "{newer} holds the newer main");
    }
}

/// Breaks: tell of two that merge; or of two by one author, who knows both.
#[test]
fn two_that_merge_and_two_of_one_author_are_told_to_nobody() {
    for (author, text) in [
        (OTHER.0, "one\ntwo\nthree\n"),
        (AUTHOR, "the ready one\ntwo\n"),
    ] {
        let mut desk = Desk::ahead();
        if author == OTHER.0 {
            let head = desk.commits(9, "origin/main", "one\ntwo\nthree\n");
            desk.head().sha = head.sha;
        }
        desk.readies(author, text);
        assert_eq!(desk.look(), [], "{author}");
    }
}

/// Break: try two that land on different branches.
#[test]
fn a_ready_request_of_another_base_is_told_to_nobody() {
    let mut desk = Desk::ahead();
    let work = desk.work();
    work.run(&["push", "-q", "origin", "origin/main:refs/heads/next"]);
    let mut head = desk.commits(10, "origin/main", "the ready one\ntwo\n");
    head.base = "next".to_owned();
    desk.links_as(OTHER.0, 10, head);
    assert_eq!(desk.look(), []);
}

/// Break: tell of the other one too, before either merges into main.
#[test]
fn two_that_conflict_with_main_hear_of_main_alone() {
    let mut desk = Desk::ahead();
    desk.readies(OTHER.0, "the ready one\ntwo\n");
    desk.work()
        .run(&["checkout", "-q", "--detach", "origin/main"]);
    desk.put(FILE, "main goes on\ntwo\n");
    desk.lands("Beside both (#11)");
    let told = desk.look();
    assert_eq!(told.len(), 2);
    for tell in told {
        assert!(!tell.text.contains("conflicts with each"), "{}", tell.text);
    }
}

/// Break: tell the one of the lower number, or neither; or advise a ready one to take the other's commits in.
#[test]
fn of_two_ready_ones_that_of_the_higher_number_hears() {
    let mut desk = Desk::of(telling("conflicts_ahead = true", "squash"));
    desk.readies(OTHER.0, "the other one\ntwo\n");
    let told = desk.look();
    let to: Vec<&str> = told.iter().map(|tell| tell.address.as_str()).collect();
    assert_eq!(to, [OTHER.0]);
    assert!(told[0].text.contains(&format!("- {URL}, ")));
    let last = told[0].text.lines().last();
    assert_eq!(last, Some(SECOND), "it could merge first");
}

/// Break: ask work of an author whose request a block holds, or never tell of it.
#[test]
fn a_blocked_request_hears_once_the_block_has_ended() {
    let mut desk = Desk::ahead();
    let writes = |desk: &Desk, body: Body| {
        let lead = session("local_team-lead");
        let written = desk.tasks.append("T-0001", &lead, body, None);
        written.expect("a write");
    };
    writes(&desk, blocker("B1", &format!("{URL} waits.")).into());
    desk.readies(OTHER.0, "the ready one\ntwo\n");
    assert_eq!(desk.look(), []);
    writes(&desk, resolved("B1").into());
    desk.news.hear(&event(Kind::PullRequest, Some(9), None));
    assert_eq!(desk.look(), [ahead()]);
}

/// It stood on the ready one's branch until that merged, and GitHub moved it to the main one. The commands that the message
/// names run as they stand. Break: name them without `-s ours`, or after main.
#[test]
fn a_branch_on_top_of_a_squashed_one_takes_main_in_without_the_conflict() {
    let mut desk = Desk::ahead();
    desk.readies(OTHER.0, "the ready one\ntwo\n");
    let on_top = desk.work().head();
    let below = "HEAD:refs/heads/branch-10";
    desk.work().run(&["push", "-q", "origin", below]);
    let head = desk.commits(9, &on_top, "both\ntwo\n");
    let own = head.sha.to_string();
    desk.head().sha = head.sha;
    desk.head().base = "branch-10".to_owned();
    desk.news.hear(&event(Kind::PullRequest, Some(9), None));
    assert_eq!(desk.look(), [], "it holds the ready one");
    desk.squashes("the ready one\ntwo\n");
    desk.work()
        .run(&["push", "-q", "origin", ":refs/heads/branch-10"]);
    desk.head().base = "main".to_owned();
    desk.news.hear(&event(Kind::PullRequest, Some(9), None));
    desk.put("b.txt", "beside it\n");
    desk.lands("Beside it (#11)");

    let told = desk.look();
    assert_eq!(told.len(), 1);
    let mut quoted = told[0].text.split('`');
    let commands = quoted.find(|text| text.starts_with("git fetch"));
    let work = desk.work();
    work.run(&["checkout", "-q", "--detach", &own]);
    let ran = Command::new("sh")
        .args(["-c", commands.expect("the commands")])
        .current_dir(&work)
        .output()
        .expect("a shell");
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stdout)
    );
    let own = work.run(&["diff", "--name-only", "origin/main", "HEAD"]);
    assert_eq!(own, FILE);
    let text = fs::read_to_string(work.join(FILE)).expect("the file");
    assert_eq!(text, "both\ntwo\n");
}

/// `-s ours` drops what the branch does not hold. Breaks: name it where the ready one went on after the branch began; or
/// where the squash holds more than the ready one did.
#[test]
fn a_squash_of_more_than_the_branch_holds_is_merged_and_solved() {
    for landed in ["the ready one, mended\ntwo\n", "the ready one\ntwo\nmore\n"] {
        let mut desk = Desk::ahead();
        desk.readies(OTHER.0, "the ready one\ntwo\n");
        let on_top = desk.work().head();
        let head = desk.commits(9, &on_top, "both\ntwo\n");
        desk.head().sha = head.sha;
        desk.news.hear(&event(Kind::PullRequest, Some(9), None));
        desk.look();
        desk.squashes(landed);
        let told = desk.look();
        assert_eq!(told.len(), 1, "{landed}");
        assert!(!told[0].text.contains("ours"), "{}", told[0].text);
        assert!(told[0].text.contains("Take `main` in and solve:"));
    }
}

/// Two parents hold both sides, so git asks nothing again. Break: tell of the ready one, or of its merge.
#[test]
fn a_branch_on_top_of_one_that_lands_by_a_merge_hears_nothing() {
    let mut desk = Desk::ahead();
    desk.readies(OTHER.0, "the ready one\ntwo\n");
    let on_top = desk.work().head();
    let head = desk.commits(9, &on_top, "both\ntwo\n");
    desk.head().sha = head.sha;
    desk.news.hear(&event(Kind::PullRequest, Some(9), None));
    assert_eq!(desk.look(), []);
    let work = desk.work();
    work.run(&["checkout", "-q", "--detach", "origin/main"]);
    let line = "Merge pull request #10 from acme/ready";
    work.run(&["merge", "-q", "--no-ff", "-m", line, &on_top]);
    work.run(&["push", "-q", "origin", "HEAD:refs/heads/main"]);
    desk.news.hear(&event(Kind::Push, None, Some("main")));
    assert_eq!(desk.look(), []);
    assert_eq!(desk.files(), None);
}

/// Break: take the lead who stands in for both authors for the author of both.
#[test]
fn two_whose_authors_are_off_are_not_by_one_author() {
    let both = [(AUTHOR, "dry-developer"), OTHER];
    let mut desk = Desk::of(|folder| {
        let mut set = telling("conflicts_ahead = true", "squash")(folder);
        for (_, name) in both {
            set.limits.limits.extend(off(name).limits);
        }
        set
    });
    let staff = both.map(|(session, name)| {
        hired("2026-09-01T00:00:00+00:00", session, name, "developer")
    });
    desk.tasks
        .shared()
        .write(|write| write.add_lines(FOLDER, &staff, "staff"))
        .expect("both on the staff");
    desk.drafts(true);
    desk.readies(OTHER.0, "the ready one\ntwo\n");
    let told = desk.look();
    let to: Vec<&str> = told.iter().map(|tell| tell.address.as_str()).collect();
    assert_eq!(to, ["local_team-lead"]);
}
