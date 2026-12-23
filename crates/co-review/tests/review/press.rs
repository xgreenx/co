//! What the owner reads before he presses a merge or an approval, and what leaves it without a button.

use std::fs;

use co_core::company::OWNER_LOGIN;
use co_core::{Build, Meaning, PrState, PullRequestRef, Verdict};
use co_fixtures::github::FakeGitHub;
use co_fixtures::tasks::{HEAD, URL};
use co_github::{Login, MergeMethod, MergeStatus, ReviewDecision, RollupState};
use co_messages::button::fixed::Look;
use co_messages::button::{Act, Shown};

use crate::fixture::{Desk, Outcome, approve};
use crate::merge::{MainMerge, OLD, github, with};

/// PR 9's merge into `main`, with the owner's approval first or without.
fn merge(how: MergeMethod, approves: bool) -> Outcome<Act> {
    merge_into("main", how, approves)
}

/// [`merge`] into `base`.
fn merge_into(base: &str, how: MergeMethod, approves: bool) -> Outcome<Act> {
    Ok(Act::Merge {
        pr: URL.parse()?,
        head: HEAD.parse()?,
        base: base.to_owned(),
        how,
        approves,
    })
}

/// PR 9's approval.
fn approval() -> Outcome<Act> {
    Ok(Act::Approve {
        pr: URL.parse()?,
        head: HEAD.parse()?,
    })
}

impl Desk {
    /// `act` as the owner reads it before a press.
    fn before(&self, github: &FakeGitHub, act: &Act) -> Outcome<Look> {
        let mut co = self.co("manager");
        let buttons = co.build.buttons()?;
        let look = co.before_press(github, &buttons, act)?;
        look.ok_or_else(|| "an act of no pull request".into())
    }

    /// The same where it can be pressed.
    fn ready(&self, github: &FakeGitHub, act: &Act) -> Outcome<Shown> {
        match self.before(github, act)? {
            Look::Ready(shown) => Ok(*shown),
            Look::Stopped(why) => Err(format!("stopped: {why:?}").into()),
        }
    }

    /// Why it can't.
    fn stopped(&self, github: &FakeGitHub, act: &Act) -> Outcome<String> {
        match self.before(github, act)? {
            Look::Stopped(why) => Ok(why.join("\n")),
            Look::Ready(shown) => Err(format!("it can be pressed: {shown:?}").into()),
        }
    }
}

/// What `shown` says under `name`.
fn fact<'s>(shown: &'s Shown, name: &str) -> Option<&'s str> {
    let part = shown.facts.iter().find(|part| part.name == name)?;
    Some(part.text.as_str())
}

/// Breaks, each in turn: leave out who approved the head, and nobody reads that no reviewer did; stop at a missing review,
/// and the owner has no button.
#[test]
fn a_merge_says_who_approved_its_commit_and_what_is_open_on_it() -> Outcome {
    let desk = Desk::open()?;
    let act = merge(MergeMethod::Squash, false)?;
    let shown = desk.ready(&github(), &act)?;
    assert_eq!(fact(&shown, "Goes into"), Some("main"));
    assert_eq!(fact(&shown, "Files"), Some("1"));
    assert_eq!(fact(&shown, "Approved by"), None);
    assert_eq!(shown.notes, ["No reviewer approved this commit."]);

    let needs = ["team-lead", "security-auditor"];
    desk.write_as("team-lead", approve(URL, "team-lead", &needs))?;
    let shown = desk.ready(&github(), &act)?;
    let lacks = format!("{URL} has no approve of security-auditor that counts at its head.");
    assert_eq!(shown.notes, [lacks]);

    desk.write_as("security-auditor", approve(URL, "security-auditor", &needs))?;
    let running = with(|ci, _, _| ci.state = Some(RollupState::Pending))?;
    let shown = desk.ready(&running, &act)?;
    assert!(fact(&shown, "Approved by").is_some(), "{shown:?}");
    assert_eq!(shown.notes, ["checks still running"]);
    Ok(())
}

/// An approve counts here as it does for the merge command. Breaks: name those at the head alone, and the owner reads that
/// nobody approved what a merge of `main` carried on; or count one given on another base, and nothing tells of a review
/// that the command would miss.
#[test]
fn an_approve_counts_on_its_base_and_past_a_merge_of_main() -> Outcome {
    for (sha, on_base, by, notes) in [
        (OLD, true, Some("dry-team-lead"), &[][..]),
        (HEAD, false, None, &["No reviewer approved this commit."]),
    ] {
        let desk = Desk::open()?;
        let given = Verdict {
            sha: Some(sha.to_owned()),
            ..approve(URL, "team-lead", &["team-lead"])
        };
        desk.write_as("team-lead", given)?;
        let mut co = desk.co("manager");
        co.carry = Box::new(MainMerge { on_base });
        let buttons = co.build.buttons()?;
        let look = co.before_press(&github(), &buttons, &merge(MergeMethod::Squash, false)?)?;
        let Some(Look::Ready(shown)) = look else {
            return Err(format!("{look:?}").into());
        };
        assert_eq!(shown.notes, notes);
        assert_eq!(fact(&shown, "Approved by"), by);
    }
    Ok(())
}

/// The files are known, on `main`. Break: ask for the files alone, and a merge into a branch nobody wrote of is pressed
/// once.
#[test]
fn a_merge_is_known_by_the_branch_it_goes_into() -> Outcome {
    let desk = Desk::open()?;
    let folder = tempfile::tempdir()?;
    let repo = URL.parse::<PullRequestRef>()?.repo;
    let known = format!(
        "[[act]]\ndoes = \"merge\"\nrepository = \"{repo}\"\nbranch = \"main\"\npaths = [\"**\"]\nonce = true\n\
         says = \"The site gets it.\"\n"
    );
    fs::write(folder.path().join("buttons.toml"), known)?;
    let buttons = Build::at(folder.path()).buttons()?;
    let into = |base: &str| -> Outcome<Shown> {
        let github = with(|ci, _, _| ci.base = base.to_owned())?;
        let act = merge_into(base, MergeMethod::Squash, false)?;
        match desk.co("manager").before_press(&github, &buttons, &act)? {
            Some(Look::Ready(shown)) => Ok(*shown),
            look => Err(format!("it can't be pressed: {look:?}").into()),
        }
    };
    let main = into("main")?;
    assert_eq!(
        (fact(&main, "What it does"), main.again.as_deref()),
        (Some("The site gets it."), None)
    );
    let other = into("release")?;
    assert_eq!(
        (fact(&other, "Goes into"), fact(&other, "What it does")),
        (Some("release"), None)
    );
    assert_eq!(other.again.as_deref(), Meaning::Unknown.again());
    Ok(())
}

/// Break: show the branch GitHub names in place of the act's, and nothing tells the two apart.
#[test]
fn a_merge_that_goes_into_another_branch_by_now_is_stopped() -> Outcome {
    let desk = Desk::open()?;
    let moved = with(|ci, _, _| ci.base = "release".to_owned())?;
    let why = desk.stopped(&moved, &merge(MergeMethod::Squash, true)?)?;
    assert!(why.contains("goes into release now, not into main"), "{why}");
    let shown = desk.ready(&moved, &approval()?)?;
    assert_eq!(fact(&shown, "Goes into"), Some("release"));
    Ok(())
}

/// GitHub asks for an approval. Break: count that as a stop though the press gives it, or not where the press doesn't.
#[test]
fn a_missing_approval_stops_only_a_merge_that_gives_none() -> Outcome {
    let desk = Desk::open()?;
    let blocked = with(|_, merge, _| {
        merge.status = MergeStatus::Blocked;
        merge.decision = Some(ReviewDecision::ReviewRequired);
    })?;
    desk.ready(&blocked, &merge(MergeMethod::Squash, true)?)?;
    let why = desk.stopped(&blocked, &merge(MergeMethod::Squash, false)?)?;
    assert!(why.contains("does not merge"), "{why}");
    Ok(())
}

/// Break: offer it, and GitHub refuses the press.
#[test]
fn an_owner_approves_no_pull_request_of_their_own() -> Outcome {
    let desk = Desk::open()?;
    let own = with(|ci, _, _| ci.opener = Login::from(&*OWNER_LOGIN))?;
    for act in [merge(MergeMethod::Squash, true)?, approval()?] {
        let why = desk.stopped(&own, &act)?;
        assert!(why.contains("nobody approve their own"), "{why}");
    }
    desk.ready(&own, &merge(MergeMethod::Squash, false)?)?;
    Ok(())
}

/// Break: show an approval of a commit the pull request has left behind.
#[test]
fn neither_has_a_button_at_another_commit_or_once_it_is_closed() -> Outcome {
    let desk = Desk::open()?;
    for (github, says) in [
        (with(|ci, _, _| ci.head = "b".repeat(40))?, "read what changed first"),
        (with(|_, merge, _| merge.state = PrState::Closed)?, "is closed"),
    ] {
        for act in [merge(MergeMethod::Squash, true)?, approval()?] {
            let why = desk.stopped(&github, &act)?;
            assert!(why.contains(says), "{why}");
        }
    }
    Ok(())
}

/// Break: stop the approval too, and the owner can't approve what merges after its base; or say nothing of it.
#[test]
fn what_stops_a_merge_is_read_before_an_approval() -> Outcome {
    let desk = Desk::open()?;
    for (github, says) in [
        (with(|ci, _, _| ci.draft = true)?, "is a draft"),
        (with(|_, merge, _| merge.status = MergeStatus::Dirty)?, "conflicts"),
        (
            with(|_, merge, _| merge.status = MergeStatus::Unknown)?,
            "still working out",
        ),
    ] {
        let why = desk.stopped(&github, &merge(MergeMethod::Squash, true)?)?;
        assert!(why.contains(says), "{why}");
        let shown = desk.ready(&github, &approval()?)?;
        assert!(shown.notes.iter().any(|note| note.contains(says)), "{shown:?}");
    }
    Ok(())
}

/// Break: take the method the act names on trust.
#[test]
fn a_merge_by_a_method_its_repository_does_not_take_is_stopped() -> Outcome {
    let desk = Desk::open()?;
    let no_squash = with(|_, merge, _| merge.methods.squash = false)?;
    let why = desk.stopped(&no_squash, &merge(MergeMethod::Squash, false)?)?;
    assert!(why.contains("allows no squash"), "{why}");
    let no_rebase = with(|_, merge, _| merge.rebaseable = false)?;
    let why = desk.stopped(&no_rebase, &merge(MergeMethod::Rebase, false)?)?;
    assert!(why.contains("can't rebase"), "{why}");
    desk.ready(&no_rebase, &merge(MergeMethod::Merge, false)?)?;
    Ok(())
}

/// A merge with an approval is read again after the approval. Break: tell a check that failed meanwhile as a stop here
/// and as a note there, and the merge goes out past it; or count the approval that was given as news.
#[test]
fn what_came_after_the_owner_read_a_merge_is_told_apart() -> Outcome {
    let desk = Desk::open()?;
    let asks = with(|ci, merge, _| {
        ci.state = Some(RollupState::Pending);
        merge.status = MergeStatus::Blocked;
        merge.decision = Some(ReviewDecision::ReviewRequired);
    })?;
    let read = desk.ready(&asks, &merge(MergeMethod::Squash, true)?)?;
    let after = merge(MergeMethod::Squash, false)?;

    let approved = with(|ci, _, _| ci.state = Some(RollupState::Pending))?;
    assert_eq!(desk.ready(&approved, &after)?.unread(&read), Vec::<String>::new());

    let failed = with(|ci, _, _| ci.state = Some(RollupState::Failure))?;
    let news = desk.ready(&failed, &after)?.unread(&read);
    assert!(matches!(news.as_slice(), [note] if note.contains("failed")), "{news:?}");

    let elsewhere = with(|ci, _, _| ci.base = "release".to_owned())?;
    let why = desk.stopped(&elsewhere, &after)?;
    assert!(why.contains("goes into release now"), "{why}");
    Ok(())
}

/// Break: take the base or the method from anywhere else than GitHub and the company's settings, and the act's button is
/// closed from its first minute.
#[test]
fn the_act_of_a_pull_request_is_read_as_it_stands_now() -> Outcome {
    let desk = Desk::open()?;
    let mut co = desk.co("manager");
    let pr: PullRequestRef = URL.parse()?;
    let github = github();
    let read = co.merge_of(&github, &pr, true)?;
    let Act::Merge { how, .. } = read else {
        return Err(format!("no merge: {read:?}").into());
    };
    assert_eq!(read, merge(how, true)?);
    desk.ready(&github, &read)?;
    assert_eq!(co.merge_of(&github, &pr, false)?, merge(how, false)?);
    assert_eq!(co.approval_of(&github, &pr)?, approval()?);
    Ok(())
}

/// Break: read the approval alone, and the owner merges with a button that says "Approve".
#[test]
fn an_approval_that_merges_says_so_and_asks_once_more() -> Outcome {
    let desk = Desk::open()?;
    let set = with(|_, merge, _| merge.by_itself = true)?;
    let again = desk.ready(&set, &approval()?)?.again.unwrap_or_default();
    assert!(again.starts_with("This approval merges it: "), "{again}");
    let again = desk.ready(&github(), &approval()?)?.again.unwrap_or_default();
    assert!(!again.contains("merges it"), "{again}");

    let why = desk.stopped(&set, &merge(MergeMethod::Squash, true)?)?;
    assert_eq!(
        why,
        format!("GitHub merges {URL} by itself once it is approved: give it an approval's button.")
    );
    desk.ready(&set, &merge(MergeMethod::Squash, false)?)?;
    Ok(())
}

/// Break: leave out the ruling, and nobody reads why
/// the owner is asked at all.
#[test]
fn a_merge_says_what_it_needs_the_owner_for() -> Outcome {
    let desk = Desk::open()?;
    let act = merge(MergeMethod::Squash, false)?;
    assert_eq!(fact(&desk.ready(&github(), &act)?, "It needs you for"), None);

    let mut guarded = github();
    let workflow = ".github/workflows/ci.yml".to_owned();
    guarded.files.insert(URL.to_owned(), vec![workflow.clone()]);
    let shown = desk.ready(&guarded, &act)?;
    let why = fact(&shown, "It needs you for").unwrap_or_default();
    assert!(why.starts_with(&workflow), "{shown:?}");

    let many = (0..3000).map(|n| format!("docs/{n}.md")).collect();
    guarded.files.insert(URL.to_owned(), many);
    let why = desk.stopped(&guarded, &act)?;
    assert!(why.contains("doesn't list every file"), "{why}");
    Ok(())
}
