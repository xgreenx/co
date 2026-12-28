//! `co pr merge --decision`: a merge that is the owner's, by their recorded yes.

use std::slice;

use co_core::{
    At,
    Decision,
    DecisionId,
    MergesWithoutOwner,
    PrDecided,
    PrLinked,
    PullRequestRef,
    Refusal,
    Verdict,
    company::OWNER,
};
use co_fixtures::{
    github::FakeGitHub,
    pr,
    tasks::{
        HEAD,
        URL,
        commit_id,
        pull,
        subject,
        verdict_of,
    },
};
use co_github::{
    Login,
    MergeStatus,
    RollupState,
};
use co_ledger::{
    Signature,
    decisions::{
        Ends,
        Ledger,
        Level,
    },
};
use co_review::merge::{
    Files,
    HeadFiles,
    MergeRequest,
    Merging,
    Reading,
};
use co_store::task::Tasks as _;

use crate::{
    decided::Decided as _,
    fixture::{
        Desk,
        LATER,
        Outcome,
        SECOND_REPO,
        Told,
        approve,
    },
    merge::{
        Merges as _,
        OLD,
        github,
        joining,
        with,
    },
    merges::DAY,
};

const TODAY: &str = "2026-12-17";

/// A merge of PR 9 at [`HEAD`], read by the manager together with the decision it names.
fn request(decision: Option<DecisionId>) -> Outcome<MergeRequest> {
    Ok(MergeRequest {
        pr: URL.parse()?,
        sha: HEAD.parse()?,
        joint: false,
        unnamed: None,
        read: Some(Reading {
            at: LATER.parse()?,
            decision,
        }),
        decision,
        reverts: None,
    })
}

/// A task's word that its merges are the owner's.
fn asks() -> MergesWithoutOwner {
    MergesWithoutOwner {
        on: false,
        decision: None,
        word: None,
    }
}

/// An approve of the PR `url` at [`HEAD`] in `role` that names `ids`.
fn naming(url: &str, role: &str, ids: &[DecisionId]) -> Verdict {
    Verdict {
        checks: ids
            .iter()
            .map(|id| format!("{}{id}", Verdict::COVERS))
            .collect(),
        ..approve(url, role, &["developer", "team-lead"])
    }
}

impl Desk {
    /// The id of a yes for the whole of its task.
    pub(crate) fn say_yes(&self) -> Outcome<DecisionId> {
        let task = self.id().clone();
        self.decision(
            TODAY,
            Level::Task {
                task,
                rows: Vec::new(),
            },
            Ends::Task,
        )
    }

    /// `id`, which the architect and the security auditor each name in an approve of the PR `url` at [`HEAD`].
    fn both_name(&self, url: &str, id: DecisionId) -> Outcome<DecisionId> {
        for role in ["architect", "security-auditor"] {
            self.write_as(role, naming(url, role, &[id]))?;
        }
        Ok(id)
    }

    /// The decision `key` merged `request` by, or why it did not merge.
    fn merge_with(
        &self,
        key: &str,
        github: &FakeGitHub,
        request: &MergeRequest,
    ) -> Outcome<Result<Option<DecisionId>, String>> {
        let mut co = self.co(key);
        let attempt = co
            .merge(github.merging(), slice::from_ref(request), |_, _| ())
            .next()
            .ok_or("the attempt")?;
        let merged = attempt
            .merged
            .map(|merged| merged.yes.map(|yes| yes.decision));
        Ok(merged.map_err(|why| why.to_string()))
    }

    /// The desk, GitHub and an approved PR of the second repository on a path the merge table leaves to the owner.
    fn path_of_the_owners() -> Outcome<(Desk, FakeGitHub, PullRequestRef)> {
        let url = format!("https://github.com/{SECOND_REPO}/pull/4");
        let desk = Desk::open()?.with_second_repo()?;
        let linked = PrLinked {
            url: pull(&url).into(),
            author: String::new(),
        };
        desk.write_as("developer", linked)?;
        let desk = desk.approved(&url)?;
        let mut github = github();
        let ci = github.ci.remove(URL).ok_or("PR 9's checks")?;
        let merge = github.merge_state.remove(URL).ok_or("PR 9's merge state")?;
        let activity = github.activities.remove(URL).ok_or("PR 9's activity")?;
        github.ci.insert(url.clone(), ci);
        github.merge_state.insert(url.clone(), merge);
        github.activities.insert(url.clone(), activity);
        github
            .files
            .insert(url.clone(), vec!["alerts/a.yaml".to_owned()]);
        Ok((desk, github, url.parse()?))
    }

    /// Why the second of two merges of `pr` by `yes` is refused, once the yes is taken back after the first.
    fn taken_back(
        &self,
        github: &FakeGitHub,
        pr: &PullRequestRef,
        yes: DecisionId,
    ) -> Outcome<String> {
        let asked = MergeRequest {
            pr: pr.clone(),
            ..request(Some(yes))?
        };
        let requests = [asked.clone(), asked];
        let mut co = self.co("manager");
        let mut attempts = co.merge(github.merging(), &requests, |_, _| ());
        assert!(attempts.next().ok_or("the first")?.merged.is_ok());
        let by = Signature {
            by: "manager",
            at: LATER.parse()?,
        };
        let line = Ledger::of(self.store())?.end(
            yes,
            "taken back",
            by,
            &self.config().approvals,
        )?;
        self.store()
            .write(|write| write.add_rows(slice::from_ref(&line), "ended"))?;
        let second = attempts.next().ok_or("the second")?.merged;
        Ok(second.expect_err("a yes taken back").to_string())
    }
}

/// Breaks: leave out the ask for a manager, and a team lead merges by it; leave the decision's name out of the refusal,
/// and nobody learns how to give it.
#[test]
fn a_manager_merges_what_the_owner_merges_by_their_recorded_yes() -> Outcome {
    let desk = Desk::asking()?;
    let refused = desk
        .merge_with("manager", &github(), &request(None)?)?
        .unwrap_err();
    assert!(
        refused.starts_with(&format!("{OWNER} merges {URL}: ")),
        "{refused}"
    );
    assert!(refused.contains("--decision P-…"), "{refused}");
    let yes = desk.both_name(URL, desk.say_yes()?)?;
    let refused = desk
        .merge_with("team-lead", &github(), &request(Some(yes))?)?
        .unwrap_err();
    assert!(refused.starts_with("this belongs to manager"), "{refused}");
    assert_eq!(
        desk.merge_with("manager", &github(), &request(Some(yes))?)?,
        Ok(Some(yes))
    );
    Ok(())
}

/// Break: ask the yes only over a task's setting, and a path the merge table leaves to the owner stays refused.
#[test]
fn it_passes_a_path_of_the_owners_too() -> Outcome {
    let (desk, github, pr) = Desk::path_of_the_owners()?;
    let asked = |decision| -> Outcome<MergeRequest> {
        Ok(MergeRequest {
            pr: pr.clone(),
            ..request(decision)?
        })
    };
    assert!(desk.merge_with("manager", &github, &asked(None)?)?.is_err());
    let yes = desk.both_name(&pr.to_string(), desk.say_yes()?)?;
    assert_eq!(
        desk.merge_with("manager", &github, &asked(Some(yes))?)?,
        Ok(Some(yes))
    );
    Ok(())
}

/// Breaks, each in turn: ask one of the two alone; take an approve of another commit, one that names another decision, a
/// review beside the seats, or one that asks for changes; or count none of the decisions that one approve names together.
#[test]
fn the_architect_and_the_security_auditor_both_name_the_decision_at_the_commit() -> Outcome
{
    let desk = Desk::asking()?;
    let (yes, another) = (desk.say_yes()?, desk.say_yes()?);
    let refused = || -> Outcome<String> {
        let merged = desk.merge_with("manager", &github(), &request(Some(yes))?)?;
        Ok(merged.expect_err("not both name it"))
    };
    let says = refused()?;
    assert!(says.contains(&format!("`--checks covers:{yes}`")), "{says}");
    assert!(says.contains(": architect: nobody reviewed it; "), "{says}");

    let auditor = |ids: &[DecisionId]| naming(URL, "security-auditor", ids);
    desk.write_as("architect", naming(URL, "architect", &[yes]))?;
    let beside = Verdict {
        beside: Some("over its limit".to_owned()),
        ..auditor(&[yes])
    };
    let old = Verdict {
        sha: Some(commit_id(OLD)),
        ..auditor(&[yes])
    };
    let changes = Verdict {
        decision: Decision::Changes,
        ..auditor(&[yes])
    };
    for (given, why) in [
        (beside, "nobody reviewed it".to_owned()),
        (changes, "dry-security-auditor asks for changes".to_owned()),
        (
            old,
            "dry-security-auditor approves another commit".to_owned(),
        ),
        (
            auditor(&[]),
            "dry-security-auditor names no decision".to_owned(),
        ),
        (
            auditor(&[another]),
            format!("dry-security-auditor names {another}"),
        ),
    ] {
        desk.write_as("security-auditor", given)?;
        let says = refused()?;
        assert!(
            says.ends_with(&format!("security-auditor: {why}.")),
            "{says}"
        );
    }

    desk.write_as("security-auditor", auditor(&[another, yes]))?;
    assert_eq!(
        desk.merge_with("manager", &github(), &request(Some(yes))?)?,
        Ok(Some(yes))
    );
    Ok(())
}

/// Break: count each approve in the position, and an architect's word on their own request stands for another's.
#[test]
fn the_author_names_the_decision_in_nobody_s_place() -> Outcome {
    let desk = Desk::asking()?;
    let yes = desk.say_yes()?;
    let linked = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    desk.write_as("architect", linked)?;
    desk.both_name(URL, yes)?;
    let refused = desk
        .merge_with("manager", &github(), &request(Some(yes))?)?
        .unwrap_err();
    assert!(
        refused.ends_with(": architect: dry-architect is its author."),
        "{refused}"
    );
    Ok(())
}

/// Break: judge the names only as the request is read, and one taken back while the first of several merges still merges
/// the next.
#[test]
fn the_names_are_read_again_right_before_the_merge() -> Outcome {
    let (desk, github, pr) = Desk::path_of_the_owners()?;
    let url = pr.to_string();
    let (yes, another) = (desk.say_yes()?, desk.say_yes()?);
    desk.both_name(&url, yes)?;
    let asked = MergeRequest {
        pr,
        ..request(Some(yes))?
    };
    let requests = [asked.clone(), asked];
    let mut co = desk.co("manager");
    let mut attempts = co.merge(github.merging(), &requests, |_, _| ());
    assert!(attempts.next().ok_or("the first")?.merged.is_ok());
    desk.write_as("architect", naming(&url, "architect", &[another]))?;
    let second = attempts.next().ok_or("the second")?.merged;
    let says = second.expect_err("the architect names another").to_string();
    assert!(
        says.contains(&format!("dry-architect names {another}")),
        "{says}"
    );
    Ok(())
}

/// Break: ask for a role that the company lacks, and it merges nothing by such a decision.
#[test]
fn a_company_without_an_architect_asks_the_security_auditor_alone() -> Outcome {
    let desk = Desk::asking()?.without_a_lead();
    let yes = desk.say_yes()?;
    let refused = desk
        .merge_with("manager", &github(), &request(Some(yes))?)?
        .unwrap_err();
    assert!(
        refused.ends_with(": security-auditor: nobody reviewed it."),
        "{refused}"
    );
    desk.write_as("security-auditor", naming(URL, "security-auditor", &[yes]))?;
    assert_eq!(
        desk.merge_with("manager", &github(), &request(Some(yes))?)?,
        Ok(Some(yes))
    );
    Ok(())
}

/// Breaks, each in turn: take a decision nobody recorded, one that is over, one for another task or another repository, or
/// one nobody sorted.
#[test]
fn only_a_decision_that_holds_for_the_request_says_yes() -> Outcome {
    let desk = Desk::asking()?;
    let tried = |id| desk.merge_with("manager", &github(), &request(Some(id))?);
    let whole = |task: &str| -> Outcome<Level> {
        Ok(Level::Task {
            task: task.parse()?,
            rows: Vec::new(),
        })
    };
    let refused = tried("P-0009".parse()?)?.unwrap_err();
    assert!(refused.contains("nobody recorded it"), "{refused}");

    let ended = desk.say_yes()?;
    let store = desk.store();
    let by = Signature {
        by: "manager",
        at: LATER.parse()?,
    };
    let line =
        Ledger::of(store)?.end(ended, "taken back", by, &desk.config().approvals)?;
    store.write(|write| write.add_rows(slice::from_ref(&line), "ended"))?;
    let past = desk.decision(TODAY, Level::Company, Ends::On("2020-01-01".parse()?))?;
    for id in [ended, past] {
        let refused = tried(id)?.unwrap_err();
        assert!(refused.contains("it is over"), "{refused}");
    }

    let another = desk.open_task("Another")?;
    for level in [whole(&another)?, Level::Repository(SECOND_REPO.parse()?)] {
        let ends = match level {
            Level::Task { .. } => Ends::Task,
            _ => Ends::Replaced,
        };
        let refused = tried(desk.decision(TODAY, level, ends)?)?.unwrap_err();
        assert!(refused.contains("it holds for something else"), "{refused}");
    }
    store.root().decide(&desk.task, &[("P-0009", URL, None)])?;
    let refused = tried("P-0009".parse()?)?.unwrap_err();
    assert!(
        refused.contains("nobody has said for whom it holds"),
        "{refused}"
    );
    Ok(())
}

/// Breaks: let a yes that links no request merge unread, and a wrong number merges by a decision on something else; take
/// the link of another request for this one's; let a moment alone, or one that showed another decision, count as read.
#[test]
fn a_yes_that_does_not_link_the_request_is_read_first() -> Outcome {
    let desk = Desk::asking()?;
    let unread = |id| -> Outcome<MergeRequest> {
        Ok(MergeRequest {
            read: None,
            ..request(Some(id))?
        })
    };
    let pr: PullRequestRef = URL.parse()?;
    for level in [Level::Repository(pr.repo), Level::Company] {
        for settles in ["how a text is written", &format!("{URL}0 may merge")] {
            let id = desk.both_name(
                URL,
                desk.decision_on(TODAY, level.clone(), Ends::Replaced, settles)?,
            )?;
            let refused = desk
                .merge_with("manager", &github(), &unread(id)?)?
                .unwrap_err();
            assert!(
                refused.contains(&format!("It settles: {settles}")),
                "{refused}"
            );
            let read: Reading = refused
                .trim_end_matches('.')
                .rsplit_once("then add --read ")
                .ok_or("the moment")?
                .1
                .parse()?;
            assert_eq!(read.decision, Some(id));
            let another = desk.decision_on(
                TODAY,
                Level::Company,
                Ends::Replaced,
                "what is tested",
            )?;
            for (named, read) in [(another, read), (id, Reading::from(read.at))] {
                desk.both_name(URL, named)?;
                let asked = MergeRequest {
                    read: Some(read),
                    ..request(Some(named))?
                };
                let refused = desk.merge_with("manager", &github(), &asked)?.unwrap_err();
                assert!(
                    refused.contains(&format!("{named} does not link")),
                    "{refused}"
                );
            }
            let asked = MergeRequest {
                read: Some(read),
                ..request(Some(id))?
            };
            assert_eq!(desk.merge_with("manager", &github(), &asked)?, Ok(Some(id)));
        }
        let id = desk.decision_on(
            TODAY,
            level,
            Ends::Replaced,
            &format!("the manager may merge {URL}"),
        )?;
        assert_eq!(
            desk.merge_with("manager", &github(), &unread(id)?)?,
            Ok(Some(id))
        );
    }
    Ok(())
}

/// Break: take a yes for one act for any request it reaches, and it merges a second one.
#[test]
fn a_yes_for_one_act_merges_only_the_request_it_links() -> Outcome {
    let desk = Desk::asking()?;
    let tried = |settles: &str| -> Outcome<_> {
        let task = desk.id().clone();
        let level = Level::Task {
            task,
            rows: Vec::new(),
        };
        let id = desk.decision_on(TODAY, level, Ends::Used, settles)?;
        Ok((
            id,
            desk.merge_with("manager", &github(), &request(Some(id))?)?,
        ))
    };
    let refused = tried(&format!("{URL}0 may merge"))?.1.unwrap_err();
    assert!(
        refused.contains("for one act and does not link"),
        "{refused}"
    );
    let (id, merged) = tried(&format!("{URL} may merge"))?;
    assert_eq!(merged, Ok(Some(id)));
    Ok(())
}

/// Breaks, each in turn: pass the check without the owner's word, or by a word on something else; take the yes to the
/// merge itself for one to its revert, unread or recorded before that merge; or ask git nothing of what the request changes.
#[test]
fn a_revert_passes_a_red_check_by_the_owners_word_alone() -> Outcome {
    let undone = format!("{URL}0");
    let desk = Desk::open()?.approved(URL)?.later();
    let since = |merged: &str| {
        let mut github = with(|ci, merge, _| {
            ci.state = Some(RollupState::Failure);
            ci.required = vec!["ci".to_owned()];
            ci.failing = vec!["ci".to_owned()];
            merge.status = MergeStatus::Blocked;
        })?;
        github.reverts = [(URL.to_owned(), (undone.clone(), merged.parse()?))].into();
        Outcome::Ok(github)
    };
    let red = |reverts: bool| {
        let mut github = since(DAY)?;
        github.reverts.retain(|_, _| reverts);
        Outcome::Ok(github)
    };
    let level = || Level::Task {
        task: desk.id().clone(),
        rows: Vec::new(),
    };
    let takes_back = desk.decision_on(
        TODAY,
        level(),
        Ends::Used,
        &format!("{undone} is taken back"),
    )?;
    let other = desk.decision_on(TODAY, level(), Ends::Task, "how a text is written")?;
    let asked = |decision| -> Outcome<MergeRequest> {
        Ok(MergeRequest {
            reverts: Some(undone.parse()?),
            ..request(decision)?
        })
    };
    let refused = |github: &FakeGitHub, asked: &MergeRequest| -> Outcome<String> {
        Ok(desk.merge_with("manager", github, asked)?.unwrap_err())
    };

    let plain = MergeRequest {
        reverts: None,
        ..asked(Some(takes_back))?
    };
    assert!(refused(&red(true)?, &plain)?.contains("does not merge"));
    assert!(refused(&red(true)?, &asked(None)?)?.contains("--decision P-…"));
    let why = refused(&red(true)?, &asked(Some(other))?)?;
    assert!(why.contains("links neither"), "{why}");
    let unread = MergeRequest {
        read: Some(Reading::from(LATER.parse::<At>()?)),
        ..asked(Some(takes_back))?
    };
    let why = refused(&red(true)?, &unread)?;
    assert!(
        why.contains(&format!("It settles: {undone} is taken back")),
        "{why}"
    );
    let why = refused(&red(false)?, &asked(Some(takes_back))?)?;
    assert!(why.contains("more than a revert"), "{why}");
    let why = refused(&since(LATER)?, &asked(Some(takes_back))?)?;
    assert!(why.contains("more than a revert"), "{why}");
    let lead = desk.merge_with("team-lead", &red(true)?, &asked(Some(takes_back))?)?;
    assert!(lead.unwrap_err().starts_with("this belongs to manager"));

    let mut another_rule = red(true)?;
    let ci = another_rule.ci.get_mut(URL).ok_or("PR 9's checks")?;
    (ci.failing, ci.passed) = (Vec::new(), vec!["ci".to_owned()]);
    assert!(
        refused(&another_rule, &asked(Some(takes_back))?)?.contains("does not merge")
    );

    let merged = desk.merge_with("manager", &red(true)?, &asked(Some(takes_back))?)?;
    assert_eq!(merged, Ok(Some(takes_back)));
    Ok(())
}

/// Break: return the yes before the request's own stops are read, and each of these merges.
#[test]
fn a_yes_lifts_no_other_stop() -> Outcome {
    let desk = Desk::asking()?;
    let asked = MergeRequest {
        read: None,
        ..request(Some(desk.both_name(URL, desk.say_yes()?)?))?
    };
    for (github, says) in [
        (with(|ci, _, _| ci.draft = true)?, "is a draft"),
        (
            with(|ci, _, _| ci.head = commit_id(OLD))?,
            "read what changed first",
        ),
        (
            with(|ci, _, _| ci.failing = vec!["lint".to_owned()])?,
            "these checks failed: lint",
        ),
    ] {
        let refused = desk.merge_with("manager", &github, &asked)?.unwrap_err();
        assert!(refused.contains(says), "{refused}");
    }
    desk.holds.0.replace(Some(vec![Told::hold()?]));
    let refused = desk.merge_with("manager", &github(), &asked)?.unwrap_err();
    assert!(refused.contains("holds"), "{refused}");
    desk.holds.0.replace(Some(Vec::new()));
    let changes = Verdict {
        subject: subject(URL).into(),
        sha: Some(commit_id(HEAD)),
        ..verdict_of("manager", Decision::Changes)
    };
    desk.write_as("manager", changes)?;
    let refused = desk.merge_with("manager", &github(), &asked)?.unwrap_err();
    assert!(refused.contains("asked for changes on"), "{refused}");
    Ok(())
}

/// Breaks: judge the yes only as the request is read, and one taken back while the first of several merges still merges
/// the next on a path of the owner's; refuse a task that asks the owner by then, though the yes is named.
#[test]
fn a_yes_is_read_again_right_before_the_merge() -> Outcome {
    let (desk, there, path) = Desk::path_of_the_owners()?;
    let refused = desk.taken_back(
        &there,
        &path,
        desk.both_name(&path.to_string(), desk.say_yes()?)?,
    )?;
    assert!(refused.contains("it is over"), "{refused}");
    let github = github();
    let desk = Desk::asking()?;
    let refused = desk.taken_back(
        &github,
        &URL.parse()?,
        desk.both_name(URL, desk.say_yes()?)?,
    )?;
    assert!(refused.contains("it is over"), "{refused}");

    let desk = Desk::open()?.approved(URL)?;
    let yes = desk.both_name(URL, desk.say_yes()?)?;
    let requests = [request(Some(yes))?, request(Some(yes))?];
    let mut co = desk.co("manager");
    let mut attempts = co.merge(github.merging(), &requests, |_, _| ());
    let first = attempts.next().ok_or("the first")?.merged?;
    assert_eq!(first.yes, None);
    desk.write_as("manager", asks())?;
    let second = attempts.next().ok_or("the second")?.merged?;
    assert_eq!(second.yes.map(|yes| yes.decision), Some(yes));
    Ok(())
}

/// Breaks: leave the parts' owner out of what a yes passes, and a joint request stays refused; let it pass a part's hold.
#[test]
fn a_joint_request_merges_by_a_yes_that_holds_for_the_part_of_the_owners() -> Outcome {
    let part = pr!(10);
    let desk = Desk::open()?.approved(URL)?;
    let github = joining(&[part])?;
    let another = desk.open_task("Another")?;
    let linked = PrLinked {
        url: pull(part).into(),
        author: String::new(),
    };
    desk.write_to(&another, "manager", linked)?;
    desk.write_to(&another, "manager", asks())?;
    let level = Level::Task {
        task: another.parse()?,
        rows: Vec::new(),
    };
    let yes = desk.both_name(URL, desk.decision(TODAY, level, Ends::Task)?)?;
    let asked = |decision| -> Outcome<MergeRequest> {
        Ok(MergeRequest {
            joint: true,
            ..request(decision)?
        })
    };
    let refused = desk
        .merge_with("manager", &github, &asked(None)?)?
        .unwrap_err();
    assert!(refused.contains("--decision P-…"), "{refused}");
    desk.holds.0.replace(Some(vec![Told::hold_on(part)?]));
    let refused = desk
        .merge_with("manager", &github, &asked(Some(yes))?)?
        .unwrap_err();
    assert!(refused.contains("joins a held request"), "{refused}");
    desk.holds.0.replace(Some(Vec::new()));
    assert_eq!(
        desk.merge_with("manager", &github, &asked(Some(yes))?)?,
        Ok(Some(yes))
    );
    Ok(())
}

/// A check of a merge's files that finds them faulty.
struct Faulty;

/// What a merge tells of its files, and the decision it merged by.
type FilesMerged = (Option<String>, Option<DecisionId>);

impl HeadFiles for Faulty {
    fn lets(&self, _: &MergeRequest) -> Result<Files, Refusal> {
        Ok(Files::Faulty("a brief names a stale command.".to_owned()))
    }
}

/// Faulty files stop a merge but for the owner's recorded yes, and the merge then tells them and the yes. Breaks: ask
/// no yes over them; or drop the yes they merged by.
#[test]
fn faulty_files_merge_by_the_owners_recorded_yes_alone() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let github = github();
    let tried = |decision| -> Outcome<Result<FilesMerged, String>> {
        let mut co = desk.co("manager");
        let by = Merging {
            files: Some(&Faulty),
            ..github.merging()
        };
        let requests = [request(decision)?];
        let attempt = co
            .merge(by, &requests, |_, _| ())
            .next()
            .ok_or("the attempt")?;
        let merged = attempt
            .merged
            .map(|merged| (merged.files, merged.yes.map(|yes| yes.decision)));
        Ok(merged.map_err(|why| why.to_string()))
    };
    let refused = tried(None)?.unwrap_err();
    assert!(
        refused.starts_with("a brief names a stale command."),
        "{refused}"
    );
    assert!(refused.contains("--decision P-…"), "{refused}");
    let yes = desk.both_name(URL, desk.say_yes()?)?;
    let told = Some("a brief names a stale command.".to_owned());
    assert_eq!(tried(Some(yes))?, Ok((told, Some(yes))));
    Ok(())
}

/// Breaks, each in turn: leave the missing names out of the state; write a decision that is named already once more; take
/// the first decision named in place of the newest.
#[test]
fn the_state_says_who_has_yet_to_name_the_decision_that_a_request_names() -> Outcome {
    let desk = Desk::asking()?;
    let (first, yes) = (desk.say_yes()?, desk.say_yes()?);
    let (task, pr) = (desk.id().clone(), URL.parse()?);
    let state = || -> Outcome<String> {
        Ok(desk.co("manager").state(&github(), &pr)?.to_string())
    };
    assert!(!state()?.contains("covers:"), "{}", state()?);
    assert!(desk.co("developer").decides(&task, &pr, first)?);
    assert!(desk.co("team-lead").decides(&task, &pr, yes)?);
    assert!(!desk.co("developer").decides(&task, &pr, yes)?);
    desk.write_as("architect", naming(URL, "architect", &[yes]))?;
    let says = state()?;
    assert!(
        says.contains(&format!(
            "with `--checks covers:{yes}`: security-auditor: nobody reviewed it"
        )),
        "{says}"
    );
    desk.both_name(URL, yes)?;
    assert!(!state()?.contains("each of these approves"), "{}", state()?);
    Ok(())
}

/// Breaks, each in turn: say that the two are missing where the merge is the company's; say it while an auditor's check may
/// still give it to the company; say it of a request from outside, which its author merges; or say of a no that nobody
/// reviewed it.
#[test]
fn the_state_misses_the_two_only_where_the_merge_is_the_owners() -> Outcome {
    let (desk, mut github, pr) = Desk::path_of_the_owners()?;
    let yes = desk.say_yes()?;
    assert!(desk.co("developer").decides(desk.id(), &pr, yes)?);
    let says = desk.co("manager").stands(&github, &pr)?.to_string();
    assert!(says.contains(&format!("covers:{yes}")), "{says}");

    let no = Verdict {
        checks: vec![format!("{}{yes}", Verdict::NOT_COVERED)],
        ..naming(&pr.to_string(), "architect", &[])
    };
    desk.write_as("architect", no)?;
    let says = desk.co("manager").stands(&github, &pr)?.to_string();
    assert!(
        says.contains("says that it does not cover the change"),
        "{says}"
    );

    let names = |github: &mut FakeGitHub, file: &str| -> Outcome<bool> {
        github.files.insert(pr.to_string(), vec![file.to_owned()]);
        let says = desk.co("manager").stands(github, &pr)?.to_string();
        Ok(says.contains(&format!("covers:{yes}")))
    };
    assert!(!names(&mut github, "docs/a.md")?, "the company's");
    assert!(
        names(&mut github, "live/a.yaml")?,
        "a lead approved without the check"
    );
    let changes = Verdict {
        decision: Decision::Changes,
        ..naming(&pr.to_string(), "team-lead", &[])
    };
    desk.write_as("team-lead", changes)?;
    assert!(
        !names(&mut github, "live/a.yaml")?,
        "the lead's check may still come"
    );

    assert!(names(&mut github, "alerts/a.yaml")?, "the owner's");
    let activity = github.activities.get_mut(&pr.to_string());
    activity.ok_or("its activity")?.opener = Login::from("bo");
    assert!(
        !names(&mut github, "alerts/a.yaml")?,
        "its author merges it"
    );
    Ok(())
}

/// Breaks, each in turn: leave out the look at who names it; leave out the look at the decision.
#[test]
fn a_decision_is_named_by_who_linked_the_request_a_lead_or_a_manager_and_has_to_hold()
-> Outcome {
    let desk = Desk::asking()?;
    let yes = desk.say_yes()?;
    let (task, pr) = (desk.id().clone(), URL.parse()?);
    let refused = desk.co("architect").decides(&task, &pr, yes);
    let says = refused.expect_err("an architect names none").to_string();
    assert!(
        says.starts_with("this belongs to team-lead or manager"),
        "{says}"
    );
    let unknown = desk.co("developer").decides(&task, &pr, "P-9999".parse()?);
    let says = unknown.expect_err("nobody recorded it").to_string();
    assert!(says.contains("nobody recorded it"), "{says}");
    Ok(())
}

/// Breaks, each in turn: ask the two for a decision that links the request, which merges it without them; fail the whole
/// state, or say nothing, where the merge would refuse the decision that is named.
#[test]
fn the_state_asks_nobody_to_name_a_decision_that_links_the_request_or_holds_no_more()
-> Outcome {
    let desk = Desk::asking()?;
    let (task, pr) = (desk.id().clone(), URL.parse::<PullRequestRef>()?);
    let state = || -> Outcome<String> {
        Ok(desk.co("manager").state(&github(), &pr)?.to_string())
    };
    let settles = format!("{URL} may merge");
    let links = desk.decision_on(TODAY, Level::Company, Ends::Replaced, &settles)?;
    assert!(desk.co("developer").decides(&task, &pr, links)?);
    assert!(!state()?.contains("covers:"), "{}", state()?);
    let unknown = PrDecided {
        url: pr.clone().into(),
        decision: "P-9999".parse()?,
    };
    desk.write_as("developer", unknown)?;
    let says = state()?;
    assert!(
        says.contains(&format!("{pr} is not merged by P-9999: nobody recorded it")),
        "{says}"
    );
    assert!(!says.contains("covers:"), "{says}");
    Ok(())
}

/// Breaks, each in turn: tell the author nothing of a merge that is the owner's; tell a reviewer; tell it of a merge that
/// a check may give to the company; tell nothing where the task asks the owner about each merge; or tell it once more after
/// the decision is named.
#[test]
fn the_author_of_a_merge_that_is_the_owners_is_asked_for_the_decision() -> Outcome {
    let (desk, _, pr) = Desk::path_of_the_owners()?;
    let owners = "alerts/a.yaml";
    let asked = |member: &str, file: &str| -> Outcome<Option<String>> {
        let task = desk.store().load(desk.id().as_str())?;
        let files = [file.to_owned()];
        Ok(desk
            .co("developer")
            .decision_to_name(&task, (&pr, member), &files))
    };
    let author = "local_developer";
    let says = asked(author, owners)?.ok_or("nothing asked")?;
    let names = format!("`co pr link {} {pr} --decision P-…`", desk.id());
    assert!(says.contains(&names), "{says}");
    assert_eq!(asked("local_peer", owners)?, None);
    assert_eq!(asked(author, "live/a.yaml")?, None);
    let asks = |on| MergesWithoutOwner {
        on,
        decision: None,
        word: None,
    };
    desk.write_as("manager", asks(false))?;
    let says = asked(author, "live/a.yaml")?.ok_or("nothing asked")?;
    assert!(says.contains(&names), "{says}");
    desk.write_as("manager", asks(true))?;
    assert_eq!(asked(author, "live/a.yaml")?, None);
    assert!(
        desk.co("developer")
            .decides(desk.id(), &pr, desk.say_yes()?)?
    );
    assert_eq!(asked(author, owners)?, None);
    Ok(())
}

/// Breaks, each in turn: tell the writer of an approve that names no decision nothing where the merge is the owner's; or
/// tell it where that hangs on the lines, which the paths do not show.
#[test]
fn an_approver_hears_of_the_word_only_where_the_paths_make_the_merge_the_owners()
-> Outcome {
    let (desk, _, pr) = Desk::path_of_the_owners()?;
    desk.co("developer")
        .decides(desk.id(), &pr, desk.say_yes()?)?;
    let task = desk.store().load(desk.id().as_str())?;
    let approve = naming(&pr.to_string(), "architect", &[]);
    for (file, hears) in [("alerts/a.yaml", true), ("images/a.yaml", false)] {
        let files = [file.to_owned()];
        let word = desk
            .co("architect")
            .word_unsaid(&task, (&pr, &files), &approve)?;
        assert_eq!(word.is_some(), hears, "{file}");
    }
    Ok(())
}

/// Breaks, each in turn: let the yes of one auditor stand where another of the role says no after it at the same commit; or
/// let a no stand after a later yes; or read a no that stands beside another decision's as none.
#[test]
fn a_later_no_of_the_same_role_ends_the_yes_before_it() -> Outcome {
    let desk = Desk::asking()?;
    let yes = desk.say_yes()?;
    desk.both_name(URL, yes)?;
    let covers = format!("{}{yes}", Verdict::COVERS);
    let denies = format!("{}{yes}", Verdict::NOT_COVERED);
    let other = format!("{}P-9998", Verdict::NOT_COVERED);
    for checks in [
        vec![denies.clone()],
        vec![denies.clone(), other.clone()],
        vec![covers, denies, other],
    ] {
        let no = Verdict {
            checks,
            ..naming(URL, "security-auditor", &[])
        };
        desk.write_as("second-auditor", no)?;
        let merged = desk.merge_with("manager", &github(), &request(Some(yes))?)?;
        let why = merged.expect_err("the last auditor says that it does not cover it");
        assert!(why.contains("does not cover the change"), "{why}");

        desk.both_name(URL, yes)?;
        let merged = desk.merge_with("manager", &github(), &request(Some(yes))?)?;
        assert!(merged.is_ok(), "{merged:?}");
    }
    Ok(())
}

/// Break: read the no of a review that asks for changes as none, and the yes of another of its role before it stands.
#[test]
fn a_no_beside_asked_changes_ends_the_yes_before_it() -> Outcome {
    let desk = Desk::asking()?;
    let yes = desk.say_yes()?;
    desk.both_name(URL, yes)?;
    let no = Verdict {
        decision: Decision::Changes,
        checks: vec![format!("{}{yes}", Verdict::NOT_COVERED)],
        ..naming(URL, "security-auditor", &[])
    };
    desk.write_as("second-auditor", no)?;
    // The manager read the objection.
    let desk = desk.later();
    let merged = desk.merge_with("manager", &github(), &request(Some(yes))?)?;
    let why = merged.expect_err("the last auditor says that it does not cover it");
    assert!(why.contains("does not cover the change"), "{why}");
    Ok(())
}
