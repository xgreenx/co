//! Who gives a pull request the company's approval on GitHub, and when.

use co_core::{
    Decision,
    GoesOut,
    Mend,
    OwedEnd,
    OwedEnded,
    PrCoworkers,
    PrOutside,
    PullRequestRef,
    Tags,
    Verdict,
};
use co_fixtures::{
    github::FakeGitHub,
    tasks::{
        HEAD,
        URL,
        commit_id,
        found,
        verdict_of,
    },
};
use co_github::{
    Approval,
    MergeStatus,
    ReviewDecision,
    ReviewState,
};
use co_store::task::Tasks as _;

use crate::{
    fixture::{
        Desk,
        Outcome,
        Told,
        approve,
    },
    merge::{
        review,
        with,
    },
};

/// PR 9 as GitHub shows it while it lacks an approval, its checks red and a conflict to solve: neither is the round's.
pub(crate) fn unapproved() -> Outcome<FakeGitHub> {
    with(|ci, merge, _| {
        ci.failing = vec!["lint".to_owned()];
        merge.status = MergeStatus::Blocked;
        merge.decision = Some(ReviewDecision::ReviewRequired);
    })
}

impl Desk {
    /// Why `key` may not approve PR 9; empty where they may.
    pub(crate) fn refuses_approval(
        &self,
        github: &FakeGitHub,
        key: &str,
    ) -> Outcome<String> {
        let may = self.co(key).may_approve(github, &URL.parse()?);
        Ok(may.err().map(|why| why.to_string()).unwrap_or_default())
    }
}

/// Breaks: let every member through; count the author's own approve; or count a reviewer whose last word asks for changes.
#[test]
fn a_lead_and_the_reviewers_who_approved_it_approve_a_pull_request() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    desk.write_as("developer", approve(URL, "developer", &[]))?;
    let github = unapproved()?;
    for key in ["manager", "team-lead", "peer"] {
        assert_eq!(desk.refuses_approval(&github, key)?, "", "{key}");
    }
    for key in ["developer", "architect", "stranger"] {
        let why = desk.refuses_approval(&github, key)?;
        assert!(why.contains("this session is neither"), "{key}: {why}");
    }
    desk.write_as("peer", verdict_of("developer", Decision::Changes))?;
    let why = desk.refuses_approval(&github, "peer")?;
    assert!(why.contains("this session is neither"), "{why}");
    Ok(())
}

/// Break: ask only who approves, and a single reviewer fills the rule of the branch ahead of the others.
#[test]
fn nobody_approves_ahead_of_a_review_that_is_missing() -> Outcome {
    let desk = Desk::open()?;
    desk.write_as(
        "peer",
        approve(URL, "developer", &["developer", "team-lead"]),
    )?;
    let github = unapproved()?;
    for key in ["peer", "team-lead", "manager"] {
        let why = desk.refuses_approval(&github, key)?;
        assert!(
            why.contains("its reviews are not finished") && why.contains("by team-lead"),
            "{key}: {why}"
        );
    }
    Ok(())
}

/// Breaks, one for each: take the kind of the stop out of [`StopKind::keeps_approval`], or don't ask for the last words of
/// those whom the change does not need.
///
/// [`StopKind::keeps_approval`]: co_review::merge::StopKind
#[test]
fn a_veto_a_hold_a_draft_and_changes_keep_the_approval() -> Outcome {
    let reviewed = || Desk::open()?.approved(URL);
    let says = |desk: &Desk, github: &FakeGitHub, says: &str| -> Outcome {
        let why = desk.refuses_approval(github, "team-lead")?;
        assert!(why.contains(says), "{says}: {why}");
        Ok(())
    };
    let mut vetoed = unapproved()?;
    let veto = vec![review(1, ReviewState::ChangesRequested)];
    vetoed.posted.insert(URL.to_owned(), veto);
    says(&reviewed()?, &vetoed, "bo asked for changes")?;
    let draft = with(|ci, _, _| ci.draft = true)?;
    says(&reviewed()?, &draft, "is a draft")?;
    let held = reviewed()?;
    held.holds.0.replace(Some(vec![Told::hold()?]));
    says(&held, &unapproved()?, "it drops the old column")?;
    let desk = reviewed()?;
    let changes: Verdict = verdict_of("architect", Decision::Changes);
    desk.write_as("architect", changes)?;
    says(
        &desk,
        &unapproved()?,
        "asked for changes and has not approved since",
    )
}

/// Breaks: take a missing review or an author's own word alone for a finished round; or keep the approval while a member or a
/// person asks for changes, or while a member holds the request.
#[test]
fn the_approval_is_due_once_the_round_ends_and_undue_while_somebody_stops_it() -> Outcome
{
    let comes = |desk: &Desk, github: &FakeGitHub| -> Outcome<Approval> {
        Ok(desk.co("team-lead").approval(github, &URL.parse()?)?)
    };
    let reviewed = || Desk::open()?.approved(URL);
    let head = commit_id(HEAD);
    let undue = Approval::Undue { head: head.clone() };
    let github = unapproved()?;
    assert_eq!(comes(&Desk::open()?, &github)?, Approval::Open);
    let held = reviewed()?;
    held.holds.0.replace(Some(vec![Told::hold()?]));
    assert_eq!(comes(&held, &github)?, undue);
    let task = Desk::open()?.task;
    let alone = Desk::open()?.on_own_checks(vec![&task])?;
    alone.write_as(
        "developer",
        approve(URL, "developer", &["developer", "team-lead"]),
    )?;
    assert_eq!(
        comes(&alone, &github)?,
        Approval::Open,
        "nobody reviewed it"
    );
    let due = comes(&reviewed()?, &github)?;
    assert!(
        matches!(&due, Approval::Due { head: at, .. } if *at == head),
        "{due:?}"
    );
    let asked = reviewed()?;
    asked.write_as("architect", verdict_of("architect", Decision::Changes))?;
    assert_eq!(comes(&asked, &github)?, undue);
    let mut vetoed = unapproved()?;
    let veto = vec![review(1, ReviewState::ChangesRequested)];
    vetoed.posted.insert(URL.to_owned(), veto);
    assert_eq!(comes(&reviewed()?, &vetoed)?, undue);
    Ok(())
}

/// Breaks: approve on GitHub before the coworker who opened the request read what was found; take an approval back for that; or wait on
/// once they read it.
#[test]
fn a_coworkers_request_is_approved_once_its_author_was_sent_the_findings() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let url: PullRequestRef = URL.parse()?;
    let outside = PrOutside {
        url: url.clone(),
        author: "bo".to_owned(),
    };
    desk.write_as("manager", outside)?;
    desk.write_as("manager", PrCoworkers { url: url.clone() })?;
    let github = unapproved()?;
    let comes =
        || -> Outcome<Approval> { Ok(desk.co("team-lead").approval(&github, &url)?) };
    assert!(
        matches!(comes()?, Approval::Due { .. }),
        "nothing was found"
    );
    let later = Tags {
        mend: Some(Mend::Later),
        goes_out: Some(GoesOut::Yes),
        ..found()
    };
    let approved = Verdict {
        findings: vec![later],
        ..approve(URL, "developer", &[])
    };
    desk.write_as("peer", approved)?;
    assert_eq!(comes()?, Approval::Open);
    let why = desk.refuses_approval(&github, "team-lead")?;
    assert!(why.contains("co pr reply"), "{why}");
    let owed = desk.store().load(&desk.task)?.owed(&url, &[]);
    for one in owed {
        let end = OwedEnd::Sent(format!("{URL}#issuecomment-9"));
        let sent = OwedEnded {
            url: url.clone(),
            item: one.item,
            end,
        };
        desk.write_as("manager", sent)?;
    }
    assert!(
        matches!(comes()?, Approval::Due { .. }),
        "all of it was sent"
    );
    Ok(())
}
