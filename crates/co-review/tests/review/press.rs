//! What the owner reads before he presses a merge or an approval, and what leaves it without a button.

use std::{
    fs,
    slice,
    sync::atomic::Ordering,
};

use co_core::{
    Build,
    Decision,
    MergesWithoutOwner,
    PrLinked,
    PrState,
    PullRequestRef,
    Verdict,
};
use co_fixtures::{
    github::{
        Batch,
        FakeGitHub,
        OWNER_LOGIN,
    },
    pr,
    tasks::{
        AT,
        HEAD,
        URL,
        commit_id,
        pull,
        verdict_of,
    },
};
use co_github::{
    Carry,
    FileDiff,
    GitHub as _,
    GitHubError,
    Lent,
    Login,
    MergeMethod,
    MergeStatus,
    ReviewDecision,
    ReviewState,
    RollupState,
};
use co_lints::Gap;
use co_messages::button::{
    Act,
    Buttons,
    Shown,
    fixed::Look,
};
use co_review::state::Kept;
use co_store::{
    roster::Change,
    task::{
        ChangedPaths,
        NoCarry,
    },
};

use crate::{
    fixture::{
        Desk,
        Outcome,
        Told,
        approve,
    },
    merge::{
        Down,
        MainMerge,
        OLD,
        allowed,
        github,
        joining,
        review,
        with,
    },
};

/// PR 9's merge into `main`, with the owner's approval first or without.
pub(crate) fn merge(how: MergeMethod, approves: bool) -> Outcome<Act> {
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

/// The files of the one pull request, as kept.
struct Listed(Option<Vec<FileDiff>>);

impl ChangedPaths for Listed {
    fn paths(&self, _: &PullRequestRef) -> Result<Option<Vec<String>>, GitHubError> {
        let paths = |files: &Vec<FileDiff>| {
            files
                .iter()
                .flat_map(FileDiff::paths)
                .map(str::to_owned)
                .collect()
        };
        Ok(self.0.as_ref().map(paths))
    }
}

impl Desk {
    /// `act` as the owner reads it before a press; the same by what was kept of `github`'s answers, which is then not
    /// asked for the pull request's state or files.
    fn before(&self, github: &FakeGitHub, act: &Act) -> Outcome<Look> {
        let mut co = self.co("manager");
        let buttons = Buttons::of(co.build)?;
        let look = co.before_press(github, &buttons, act)?;
        let pr = slice::from_ref(act.pr().ok_or("an act of no pull request")?);
        let (checks, states, spoken) = (
            github.checks(pr)?.whole()?,
            github.merge_states(pr)?.whole()?,
            github.activity(pr)?.whole()?,
        );
        let files = github.whole_files(&pr[0])?;
        let asked = || {
            let read = [Batch::MergeStates, Batch::Activity]
                .map(|batch| github.batched(batch).len());
            let counts = [
                &github.checks_asked,
                &github.looks_asked,
                &github.file_reads,
            ];
            (read, counts.map(|count| count.load(Ordering::SeqCst)))
        };
        let before = asked();
        let kept = Kept {
            ci: &checks[&pr[0]],
            merge: &states[&pr[0]],
            activity: &spoken[&pr[0]],
            files: &Listed(files.clone()),
            carry: NoCarry,
            at: AT.parse()?,
        };
        assert_eq!(co.kept_press(github, &buttons, act, (kept, files))?, look);
        assert_eq!(asked(), before, "it is kept");
        look.ok_or_else(|| "an act of no pull request".into())
    }

    /// The same where it can be pressed.
    pub(crate) fn ready(&self, github: &FakeGitHub, act: &Act) -> Outcome<Shown> {
        match self.before(github, act)? {
            Look::Ready(shown) => Ok(*shown),
            closed => Err(format!("closed: {closed:?}").into()),
        }
    }

    /// Why it can't.
    fn stopped(&self, github: &FakeGitHub, act: &Act) -> Outcome<String> {
        match self.before(github, act)? {
            Look::Stopped(why) => Ok(why.join("\n")),
            other => Err(format!("not stopped: {other:?}").into()),
        }
    }
}

/// A fact of what is shown, by its name.
trait Fact {
    /// What it says under `name`.
    fn fact<'s>(&'s self, name: &str) -> Option<&'s str>;
}

impl Fact for Shown {
    fn fact<'s>(&'s self, name: &str) -> Option<&'s str> {
        let part = self.facts.iter().find(|part| part.name == name)?;
        Some(part.text.as_str())
    }
}

/// Breaks, each in turn: leave out who approved the head, and nobody reads that no reviewer did; stop at a missing review,
/// and the owner has no button.
#[test]
fn a_merge_says_who_approved_its_commit_and_what_is_open_on_it() -> Outcome {
    let desk = Desk::open()?.audited("**")?;
    let act = merge(MergeMethod::Squash, false)?;
    let shown = desk.ready(&github(), &act)?;
    assert_eq!(shown.fact("Goes into"), Some("main"));
    assert_eq!(shown.fact("Files"), Some("1"));
    assert_eq!(shown.fact("Approved by"), None);
    assert_eq!(shown.notes, ["No approval counts for this version yet."]);

    let needs = ["developer", "team-lead", "security-auditor"];
    desk.write_as("peer", approve(URL, "developer", &needs))?;
    desk.write_as("team-lead", approve(URL, "team-lead", &needs))?;
    let shown = desk.ready(&github(), &act)?;
    let lacks =
        format!("{URL} has no approval of its newest version by security-auditor.");
    assert_eq!(shown.notes, [lacks]);

    desk.write_as("security-auditor", approve(URL, "security-auditor", &needs))?;
    let running = with(|ci, _, _| ci.state = Some(RollupState::Pending))?;
    let shown = desk.ready(&running, &act)?;
    assert!(shown.fact("Approved by").is_some(), "{shown:?}");
    assert_eq!(shown.notes, ["checks still running"]);
    Ok(())
}

/// An approve counts here as it does for the merge command. Breaks: name those at the head alone, and the owner reads that
/// nobody approved what a merge of `main` carried on; or count one given on another base, and nothing tells of a review
/// that the command would miss.
#[test]
fn an_approve_counts_on_its_base_and_past_a_merge_of_main() -> Outcome {
    for (sha, on_base, by, notes) in [
        (OLD, true, Some("dry-peer, dry-team-lead"), &[][..]),
        (
            HEAD,
            false,
            None,
            &["No approval counts for this version yet."],
        ),
    ] {
        let desk = Desk::open()?;
        for (key, role) in [("peer", "developer"), ("team-lead", "team-lead")] {
            let given = Verdict {
                sha: Some(commit_id(sha)),
                ..approve(URL, role, &["developer", "team-lead"])
            };
            desk.write_as(key, given)?;
        }
        let mut co = desk.co("manager");
        co.carry = Box::new(MainMerge { on_base });
        let buttons = Buttons::of(co.build)?;
        let look =
            co.before_press(&github(), &buttons, &merge(MergeMethod::Squash, false)?)?;
        let Some(Look::Ready(shown)) = look else {
            return Err(format!("{look:?}").into());
        };
        assert_eq!(shown.notes, notes);
        assert_eq!(shown.fact("Approved by"), by);
    }
    Ok(())
}

/// Break: show the button with no approval named.
#[test]
fn a_button_without_the_daemon_is_refused_with_what_is_not_known() -> Outcome {
    let desk = Desk::open()?;
    desk.write_as("team-lead", approve(URL, "team-lead", &["team-lead"]))?;
    let mut co = desk.co("manager");
    co.carry = Box::new(Lent::new(&Down, Carry::monotonic()).anew());
    let buttons = Buttons::of(co.build)?;
    let look = co.before_press(&github(), &buttons, &merge(MergeMethod::Squash, false)?);
    let why = look.expect_err("no answer came").to_string();
    assert!(why.contains(&Down::unknown()), "{why}");
    Ok(())
}

/// The files are known, on `main`. Break: ask for the files alone, and a merge into a branch nobody wrote of says what one
/// into `main` does.
#[test]
fn a_merge_is_known_by_the_branch_it_goes_into() -> Outcome {
    let desk = Desk::open()?;
    let folder = tempfile::tempdir()?;
    let repo = URL.parse::<PullRequestRef>()?.repo;
    let known = format!(
        "[[act]]\ndoes = \"merge\"\nrepository = \"{repo}\"\nbranch = \"main\"\npaths = [\"**\"]\n\
         says = \"The site gets it.\"\n"
    );
    fs::write(folder.path().join("buttons.toml"), known)?;
    let buttons = Buttons::of(&Build::at(folder.path()))?;
    let into = |base: &str| -> Outcome<Shown> {
        let github = with(|ci, _, _| ci.base = base.to_owned())?;
        let act = merge_into(base, MergeMethod::Squash, false)?;
        match desk.co("manager").before_press(&github, &buttons, &act)? {
            Some(Look::Ready(shown)) => Ok(*shown),
            look => Err(format!("it can't be pressed: {look:?}").into()),
        }
    };
    let main = into("main")?;
    assert_eq!(main.fact("What it does"), Some("The site gets it."));
    let other = into("release")?;
    assert_eq!(
        (other.fact("Goes into"), other.fact("What it does")),
        (
            Some("release"),
            Some("We have no description of what this does. Ask before you press.")
        )
    );
    Ok(())
}

/// Break: show the branch GitHub names in place of the act's, and nothing tells the two apart.
#[test]
fn a_merge_that_goes_into_another_branch_by_now_is_stopped() -> Outcome {
    let desk = Desk::open()?;
    let moved = with(|ci, _, _| ci.base = "release".to_owned())?;
    let why = desk.stopped(&moved, &merge(MergeMethod::Squash, true)?)?;
    assert!(
        why.contains("now merges into release. When we asked you, it was main."),
        "{why}"
    );
    let shown = desk.ready(&moved, &approval()?)?;
    assert_eq!(shown.fact("Goes into"), Some("release"));
    Ok(())
}

/// Break: count a rule of the branch as a stop, or say nothing of it beside the button.
#[test]
fn a_rule_of_the_branch_is_a_note_beside_a_merge() -> Outcome {
    let desk = Desk::open()?;
    let (blocked, squash) = (MergeStatus::Blocked, MergeMethod::Squash);
    for (status, decision, says) in [
        (
            blocked,
            Some(ReviewDecision::ReviewRequired),
            "needs an approval",
        ),
        (
            blocked,
            Some(ReviewDecision::ChangesRequested),
            "changes requested",
        ),
        (blocked, Some(ReviewDecision::Approved), "a required check"),
        (MergeStatus::Behind, None, "behind its base"),
    ] {
        let github = with(|_, merge, _| {
            merge.status = status;
            merge.decision = decision;
        })?;
        let shown = desk.ready(&github, &merge(squash, false)?)?;
        let told =
            |note: &String| note.contains(says) && note.contains("merge it anyway");
        assert!(shown.notes.iter().any(told), "{says}: {shown:?}");
    }
    let unapproved = with(|_, merge, _| {
        merge.status = blocked;
        merge.decision = Some(ReviewDecision::ReviewRequired);
    })?;
    let shown = desk.ready(&unapproved, &merge(squash, true)?)?;
    assert!(
        !shown
            .notes
            .iter()
            .any(|note| note.contains("needs an approval")),
        "{shown:?}"
    );
    Ok(())
}

/// Break: offer it, and GitHub refuses the press.
#[test]
fn an_owner_approves_no_pull_request_of_their_own() -> Outcome {
    let desk = Desk::open()?;
    let own = with(|ci, _, _| ci.opener = Login::from(OWNER_LOGIN))?;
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
        (
            with(|ci, _, _| ci.head = commit_id(&"b".repeat(40)))?,
            "has changed since this button was made",
        ),
        (
            with(|_, merge, _| merge.state = PrState::Closed)?,
            "is closed",
        ),
    ] {
        for act in [merge(MergeMethod::Squash, true)?, approval()?] {
            let why = desk.stopped(&github, &act)?;
            assert!(why.contains(says), "{why}");
        }
    }
    Ok(())
}

/// Breaks: stop the merge for the conflict, or for the rebase that GitHub can't do meanwhile, and the owner has to come
/// back for it; or say of an approval that it merges.
#[test]
fn a_conflict_is_a_note_and_the_press_waits_for_its_end() -> Outcome {
    let desk = Desk::open()?;
    let conflict = with(|_, merge, _| {
        merge.status = MergeStatus::Dirty;
        merge.rebaseable = false;
    })?;
    let waits = "If you press now, it merges by itself once that is solved.";
    for (act, merges) in [
        (merge(MergeMethod::Squash, true)?, true),
        (merge(MergeMethod::Rebase, false)?, true),
        (approval()?, false),
    ] {
        let shown = desk.ready(&conflict, &act)?;
        let note = shown
            .notes
            .iter()
            .find(|note| note.contains("conflicts"))
            .ok_or("no note")?;
        assert_eq!(note.contains(waits), merges, "{act:?}: {note}");
    }
    Ok(())
}

/// Break: pass over holds that nobody tells, and the owner approves what may be held without a word of it.
#[test]
fn an_approval_says_who_holds_the_request_or_that_nobody_can_tell() -> Outcome {
    let desk = Desk::open()?;
    let says = |text: &str| -> Outcome<bool> {
        let shown = desk.ready(&joining(&[])?, &approval()?)?;
        Ok(shown.notes.iter().any(|note| note.contains(text)))
    };
    assert!(!says("holds")?);
    desk.holds.0.replace(Some(vec![Told::hold()?]));
    assert!(says("dev-1 holds")?);
    desk.holds.0.replace(None);
    assert!(says("We can't tell right now whether")?);
    Ok(())
}

/// Breaks: stop the owner's press, or an approval, by what the lints keep; or leave it out beside the button.
#[test]
fn what_the_lints_keep_is_a_note_before_a_press() -> Outcome {
    let squash = merge(MergeMethod::Squash, false)?;
    let gaps = [
        Gap::Author("the lints refuse a.rs".to_owned()),
        Gap::Tool("a crate can't be fetched".to_owned()),
        Gap::NotYet("its build waits".to_owned()),
    ];
    for gap in gaps {
        for act in [&squash, &approval()?] {
            let desk = Desk::open()?;
            desk.lints.0.replace(Some(gap.clone()));
            let shown = desk.ready(&github(), act)?;
            let says = |note: &String| note.contains(gap.why());
            assert!(shown.notes.iter().any(says), "{gap:?}: {shown:?}");
        }
    }
    Ok(())
}

/// The owner's press decides: only GitHub itself stops it. Break: stop at any of these, and the owner has no button; or
/// leave one out, and nobody reads it before the press.
#[test]
fn what_the_company_would_wait_for_is_a_note_before_a_merge() -> Outcome {
    let stacked: PullRequestRef = "https://github.com/acme/site/pull/8".parse()?;
    let mut unlisted = github();
    let many = (0..3000).map(|n| format!("docs/{n}.md")).collect();
    unlisted.files.insert(URL.to_owned(), many);
    let mut asked = github();
    asked.posted.insert(
        URL.to_owned(),
        vec![review(1, ReviewState::ChangesRequested)],
    );
    for (github, says) in [
        (
            with(|ci, _, _| ci.draft = true)?,
            "If you press, it is marked finished and merged.",
        ),
        (
            with(|_, merge, _| merge.status = MergeStatus::Unknown)?,
            "checking",
        ),
        (
            with(|_, merge, _| merge.stacked_on = Some(stacked.clone()))?,
            "merges after",
        ),
        (
            with(|_, merge, _| merge.base = "next".to_owned())?,
            "would merge into",
        ),
        (
            with(|ci, _, _| {
                ci.failing = vec!["lint".to_owned()];
                ci.state = Some(RollupState::Failure);
            })?,
            "these checks failed: lint",
        ),
        (asked, "bo asked for changes"),
        (unlisted, "changes more files than GitHub lists"),
    ] {
        let shown = Desk::open()?.ready(&github, &merge(MergeMethod::Squash, false)?)?;
        assert!(
            shown.notes.iter().any(|note| note.contains(says)),
            "{says}: {shown:?}"
        );
    }
    let desk = Desk::open()?;
    desk.write_as("manager", verdict_of("manager", Decision::Changes))?;
    let shown = desk.ready(&github(), &merge(MergeMethod::Squash, false)?)?;
    let says = |note: &String| note.contains("the manager asked for changes on");
    assert!(shown.notes.iter().any(says), "{shown:?}");
    Ok(())
}

/// Break: take the method the act names on trust.
#[test]
fn a_merge_by_a_method_its_repository_does_not_take_is_stopped() -> Outcome {
    let desk = Desk::open()?;
    let no_squash = with(|_, merge, _| merge.methods.squash = false)?;
    let why = desk.stopped(&no_squash, &merge(MergeMethod::Squash, false)?)?;
    assert!(
        why.contains("doesn't allow this kind of merge (squash)"),
        "{why}"
    );
    let no_rebase = with(|_, merge, _| merge.rebaseable = false)?;
    let why = desk.stopped(&no_rebase, &merge(MergeMethod::Rebase, false)?)?;
    assert!(why.contains("Its author has to update it"), "{why}");
    desk.ready(&no_rebase, &merge(MergeMethod::Merge, false)?)?;
    Ok(())
}

/// Breaks: refuse the owner's merge of a request that joins another where the repository allows no merge commit; or keep from
/// them that the other does not count as merged.
#[test]
fn a_merge_that_joins_another_takes_the_method_of_its_repository() -> Outcome {
    let desk = Desk::open()?;
    let mut github = joining(&[pr!(10)])?;
    let how = |github: &FakeGitHub| -> Outcome<MergeMethod> {
        match desk.co("manager").merge_of(github, &URL.parse()?, true)? {
            Act::Merge { how, .. } => Ok(how),
            other => Err(format!("no merge: {other:?}").into()),
        }
    };
    assert_eq!(how(&github)?, MergeMethod::Merge);
    let state = github.merge_state.get_mut(URL).ok_or("the merge state")?;
    state.methods = allowed(false);
    let own = how(&github)?;
    assert_ne!(own, MergeMethod::Merge);
    let look = desk.ready(&github, &merge(own, false)?)?;
    let said = format!("{look:?}");
    assert!(said.contains("counts as merged with it"), "{said}");
    Ok(())
}

/// Break: read the base at the first step alone, and the merge after an approval goes into another branch.
#[test]
fn a_merge_after_its_approval_is_stopped_where_its_base_has_moved() -> Outcome {
    let desk = Desk::open()?;
    let elsewhere = with(|ci, _, _| ci.base = "release".to_owned())?;
    let why = desk.stopped(&elsewhere, &merge(MergeMethod::Squash, false)?)?;
    assert!(why.contains("now merges into release"), "{why}");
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
    let own = with(|ci, _, _| ci.opener = Login::from(OWNER_LOGIN))?;
    assert!(matches!(
        co.merge_of(&own, &pr, true)?,
        Act::Merge {
            approves: false,
            ..
        }
    ));
    Ok(())
}

/// Break: read the approval alone, and the owner merges with a button that says "Approve".
#[test]
fn an_approval_that_merges_says_so() -> Outcome {
    let desk = Desk::open()?;
    let set = with(|_, merge, _| merge.by_itself = true)?;
    let merges = |github: &FakeGitHub| -> Outcome<bool> {
        let notes = desk.ready(github, &approval()?)?.notes;
        Ok(notes
            .iter()
            .any(|note| note.starts_with("If you approve, GitHub merges it by itself")))
    };
    assert!(merges(&set)?);
    assert!(!merges(&github())?);

    let why = desk.stopped(&set, &merge(MergeMethod::Squash, true)?)?;
    assert_eq!(
        why,
        format!(
            "This button is the wrong one: your approval alone would merge {URL}. It needs an approval's button."
        )
    );
    desk.ready(&set, &merge(MergeMethod::Squash, false)?)?;
    Ok(())
}

/// Breaks, each in turn: leave out the ruling, and nobody reads why the owner is asked at all; read the request alone, and
/// he does not learn that one it joins waits for him.
#[test]
fn a_merge_says_what_it_needs_the_owner_for() -> Outcome {
    let desk = Desk::open()?;
    let act = merge(MergeMethod::Squash, false)?;
    assert_eq!(desk.ready(&github(), &act)?.fact("It needs you for"), None);

    let mut guarded = github();
    let workflow = ".github/workflows/ci.yml".to_owned();
    guarded.files.insert(URL.to_owned(), vec![workflow.clone()]);
    let shown = desk.ready(&guarded, &act)?;
    let why = shown.fact("It needs you for").unwrap_or_default();
    assert!(
        why.starts_with(&format!("It changes {workflow}")),
        "{shown:?}"
    );

    let part = pr!(10);
    let another = desk.open_task("Another")?;
    let linked = PrLinked {
        url: pull(part).into(),
        author: String::new(),
    };
    desk.write_to(&another, "manager", linked)?;
    let mut joint = joining(&[part])?;
    assert_eq!(desk.ready(&joint, &act)?.fact("It needs you for"), None);
    let asks = MergesWithoutOwner {
        on: false,
        decision: None,
        word: None,
    };
    desk.write_to(&another, "manager", asks)?;
    let waits =
        format!("{part}, which it joins: {another} asks you about every pull request.");
    assert_eq!(
        desk.ready(&joint, &act)?.fact("It needs you for"),
        Some(waits.as_str())
    );

    joint.files = guarded.files;
    let shown = desk.ready(&joint, &act)?;
    let checks =
        "That decides which checks run or who has to review, and only you may allow it.";
    assert_eq!(
        shown.fact("It needs you for"),
        Some(format!("It changes {workflow}. {checks} {waits}").as_str())
    );
    Ok(())
}

/// Break: leave the held parts out of the look, and the owner learns only after his press that the merge stops at one.
#[test]
fn a_merge_that_joins_a_held_request_is_on_hold() -> Outcome {
    let desk = Desk::open()?;
    let act = merge(MergeMethod::Squash, false)?;
    let part = pr!(10);
    let joint = joining(&[part])?;
    let hold = Told::hold_on(part)?;
    desk.holds.0.replace(Some(vec![hold.clone()]));
    let by = vec![hold];
    let held = |why| Look::Held {
        by: by.clone(),
        why,
    };
    assert_eq!(desk.before(&joint, &act)?, held(Vec::new()));

    let shown = desk.ready(&joint, &approval()?)?;
    let says = |note: &String| note.contains("dev-1 holds") && note.contains(part);
    assert!(shown.notes.iter().any(says), "{shown:?}");

    desk.holds.0.replace(Some(Vec::new()));
    desk.ready(&joint, &act)?;
    Ok(())
}

/// Break: leave the stopped parts out of the notes, and the owner merges work he stopped without a word of it.
#[test]
fn a_press_says_that_a_merge_brings_in_work_the_owner_stopped() -> Outcome {
    let desk = Desk::open()?;
    let (act, part) = (merge(MergeMethod::Squash, false)?, pr!(10));
    let joint = joining(&[part])?;
    let note = format!("It also brings in {part}, which belongs to work you stopped.");
    assert!(!desk.ready(&joint, &act)?.notes.contains(&note));
    desk.staff(Change::Held {
        at: "2026-12-17T10:00:00+00:00".parse()?,
        entry: "p1".to_owned(),
        words: "stop".to_owned(),
        except: [].into(),
    })?;
    assert!(desk.ready(&joint, &act)?.notes.contains(&note));
    Ok(())
}

/// The owner reads the names of those whose approve the merge counts. Breaks, each in turn: name the author, whose own
/// approve stands for no review here; leave the author out where the table lets it stand; or name a member whose role
/// asks for changes since.
#[test]
fn a_merge_names_those_whose_approve_counts() -> Outcome {
    let act = merge(MergeMethod::Squash, false)?;
    let by = |desk: &Desk| -> Outcome<Option<String>> {
        let shown = desk.ready(&github(), &act)?;
        Ok(shown.fact("Approved by").map(str::to_owned))
    };
    let approves = |desk: &Desk, key: &str, role: &str| {
        desk.write_as(key, approve(URL, role, &["developer"]))
    };

    let desk = Desk::open()?;
    approves(&desk, "developer", "developer")?;
    assert_eq!(by(&desk)?, None);
    approves(&desk, "peer", "developer")?;
    assert_eq!(by(&desk)?.as_deref(), Some("dry-peer"));
    desk.write_as(
        "other",
        Verdict {
            decision: Decision::Changes,
            ..approve(URL, "developer", &["developer"])
        },
    )?;
    assert_eq!(by(&desk)?, None);
    let notes = desk.ready(&github(), &act)?.notes;
    assert_eq!(notes[0], "No approval counts for this version yet.");

    let own = Desk::open()?.on_own_checks(vec![&desk.task])?;
    approves(&own, "developer", "developer")?;
    assert_eq!(by(&own)?.as_deref(), Some("dry-developer"));
    Ok(())
}
