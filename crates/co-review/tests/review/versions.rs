//! A request that only moves the company to another version of `co`: on which facts it needs no review.

use co_core::{
    Body,
    PrLinked,
    Ruling,
    VersionMove,
    VersionTried,
};
use co_fixtures::{
    github::FakeGitHub,
    tasks::{
        HEAD,
        URL,
        commit_id,
        pull,
    },
};
use co_github::Conclusion;
use co_review::{
    company::Company,
    merge::{
        MergeRequest,
        StopKind,
    },
};
use co_store::{
    roster::Session,
    task::{
        Judge,
        NoReviews,
        Said,
        Tasks as _,
    },
};

use crate::{
    fixture::{
        Desk,
        Outcome,
        approve,
    },
    pins::{
        Case,
        MERGED,
        NEW,
        OF,
        PATH,
        WAS,
    },
};

/// The version of [`OF`] to which PR 9 moves the company, as the daemon tried it.
fn tried(back: bool) -> Outcome<VersionTried> {
    Ok(VersionTried {
        url: pull(URL).into(),
        head: commit_id(HEAD),
        moves: VersionMove {
            of: OF.parse()?,
            from: commit_id(WAS),
            to: commit_id(NEW),
            back,
        },
        fails: None,
    })
}

impl Desk {
    /// Why the daemon's word on `tried` is not taken, where GitHub answers as `case` says; none where it is.
    fn refuses(&self, case: &Case, tried: VersionTried) -> Option<String> {
        let took = self
            .co("manager")
            .takes_version(&case.github(), &pull(URL), &tried);
        took.err().map(|why| why.to_string())
    }

    /// Every review that PR 9 needs for its path.
    fn reviewed(self) -> Outcome<Desk> {
        for role in ["security-auditor", "architect"] {
            self.write_as(role, approve(URL, role, &[role]))?;
        }
        self.approved(URL)
    }

    /// What stops the merge of PR 9 for a team lead for want of a review, or as the company's rule.
    fn unmerged(&self, case: &Case) -> Outcome<Vec<String>> {
        Desk::held_up(self.co("team-lead"), case)
    }

    /// The same for the daemon.
    fn unmerged_by_itself(&self, case: &Case) -> Outcome<Vec<String>> {
        let daemon = Company {
            session: Session::watcher(),
            ..self.co("team-lead")
        };
        Desk::held_up(daemon, case)
    }

    fn held_up(mut co: Company<'_>, case: &Case) -> Outcome<Vec<String>> {
        let github = case.github();
        let request = MergeRequest {
            pr: pull(URL),
            sha: commit_id(HEAD),
            unnamed: None,
            read: None,
            decision: None,
            reverts: None,
        };
        let state = co.state(&github, &request.pr)?;
        let stops = co.stops(&github, &request, &state)?.into_iter();
        let ours = stops
            .filter(|stop| matches!(stop.kind, StopKind::Review | StopKind::Company));
        Ok(ours.map(|stop| stop.why).collect())
    }
}

/// A request merged between the two versions, by somebody of the company.
fn over_a_merge() -> Case {
    Case {
        merges: vec![(Some(MERGED), "dev")],
        ..Case::good()
    }
}

/// Breaks, each in turn: take it whatever the settings say; leave out that the new commit is ahead of the old one; or leave
/// out the reviews of what was merged between them. Each refusal writes nothing, so the reviews are asked.
#[test]
fn a_version_with_a_fact_that_fails_keeps_its_reviews_and_the_reason_is_told() -> Outcome
{
    let desk = Desk::open()?;
    let unnamed = desk.refuses(&Case::good(), tried(false)?);
    assert!(unnamed.is_some_and(|why| why.contains("unreviewed_versions")));

    let desk = desk.taking_versions()?;
    let aside = Case {
        follows: vec![],
        ..Case::good()
    };
    let pushed = Case {
        merges: vec![(None, "")],
        ..Case::good()
    };
    for (case, fact) in [
        (aside, "is not only ahead of"),
        (over_a_merge(), "merged without the reviews it needed"),
        (pushed, "came to main through no pull request"),
    ] {
        let why = desk.refuses(&case, tried(false)?).ok_or(fact)?;
        assert!(why.contains(fact), "{why}");
        let stopped = desk.unmerged(&Case::good())?;
        assert!(
            stopped.iter().any(|why| why.contains("no approval")),
            "{stopped:?}"
        );
    }
    Ok(())
}

/// Breaks: wait for an approve of a tried version; leave its merge to the owner for the check of a security auditor that nobody
/// gives; read the facts at the trial alone, and not at the merge; or write it down again with each offer.
#[test]
fn a_tried_version_merges_on_no_review_while_its_facts_hold() -> Outcome {
    let desk = Desk::open()?.taking_versions()?;
    let linked = PrLinked {
        url: pull(MERGED).into(),
        author: String::new(),
    };
    desk.write_as("developer", linked)?;
    let desk = desk.approved(MERGED)?;
    for _ in 0..2 {
        assert_eq!(desk.refuses(&over_a_merge(), tried(false)?), None);
    }
    let task = desk.store().load(desk.id().as_str())?;
    let written = task
        .events
        .iter()
        .filter(|event| matches!(event.body, Body::VersionTried(_)));
    assert_eq!(written.count(), 1);
    assert_eq!(desk.unmerged(&over_a_merge())?, [""; 0]);

    let mut state_of = desk.co("manager");
    let github = over_a_merge().github();
    let said = state_of.state(&github, &pull(URL))?.approved.said;
    drop(state_of);
    let gated = Desk::open()?.with_merge_table("")?.taking_versions()?;
    let judge = Judge {
        table: &gated.config().approvals.merge,
        github: &github,
    };
    let files = Case::good().files;
    assert_eq!(files[0].filename, PATH);
    let whose = |said: &Said| judge.over(&pull(URL), said, Some(&files), &NoReviews);
    assert!(whose(&Said::default())?.is_owners());
    assert_eq!(whose(&said)?, Ruling::Company);

    let stands = |case: Case| {
        desk.co("manager")
            .version_stands(&case.github(), &pull(URL), &commit_id(HEAD))
    };
    stands(over_a_merge())?;
    assert_eq!(desk.unmerged(&over_a_merge())?, [""; 0]);
    let aside = Case {
        follows: vec![],
        ..over_a_merge()
    };
    let refused = stands(aside)
        .expect_err("it is no later version")
        .to_string();
    assert!(refused.contains("is not only ahead of"), "{refused}");
    let stopped = desk.unmerged(&over_a_merge())?;
    assert!(
        matches!(stopped.as_slice(), [why] if why.contains("no approval")),
        "{stopped:?}"
    );
    let desk = desk.reviewed()?;
    assert_eq!(desk.unmerged(&over_a_merge())?, [""; 0]);
    desk.co("manager").version_stands(
        &over_a_merge().github(),
        &pull(URL),
        &commit_id(HEAD),
    )?;
    Ok(())
}

/// The reviews of a merge that the version brings do not read once. Breaks: write that down as a fact that fails, and every reviewer
/// is called for good; or let the version merge on it.
#[test]
fn reviews_that_were_not_read_fail_no_version() -> Outcome {
    let desk = Desk::open()?.taking_versions()?;
    let linked = PrLinked {
        url: pull(MERGED).into(),
        author: String::new(),
    };
    desk.write_as("developer", linked)?;
    let desk = desk.approved(MERGED)?;
    assert_eq!(desk.refuses(&over_a_merge(), tried(false)?), None);
    let stands = |github: &FakeGitHub| {
        desk.co("manager")
            .version_stands(github, &pull(URL), &commit_id(HEAD))
    };
    let mut unread = over_a_merge().github();
    unread.settled.remove(MERGED);
    let why = stands(&unread).expect_err("nobody can tell").to_string();
    let task = desk.store().load(desk.id().as_str())?;
    let head = commit_id(HEAD);
    assert!(
        task.version_tried(&pull(URL), Some(&head)).is_some(),
        "{why}"
    );
    stands(&over_a_merge().github())?;
    Ok(())
}

/// Break: ask a version that has served whether it is ahead, and the company waits for reviews on its way back.
#[test]
fn a_way_back_needs_no_review() -> Outcome {
    let desk = Desk::open()?.taking_versions()?;
    let older = || Case {
        follows: vec![],
        ..Case::good()
    };
    assert_eq!(desk.refuses(&older(), tried(true)?), None);
    assert_eq!(desk.unmerged(&older())?, [""; 0]);
    Ok(())
}

/// Break: let a team lead merge a version by hand, with no review, while the checks of its commit have not passed.
#[test]
fn nobody_merges_a_tried_version_by_hand_before_its_checks_passed() -> Outcome {
    let desk = Desk::open()?.taking_versions()?;
    assert_eq!(desk.refuses(&Case::good(), tried(false)?), None);
    let mut red = Case::good();
    red.run.conclusion = Some(Conclusion::Failure);
    let stopped = desk.unmerged(&red)?;
    assert!(
        matches!(stopped.as_slice(), [why] if why.contains("has no review, and ")),
        "{stopped:?}"
    );
    Ok(())
}

/// Break: let a team lead merge a version by hand where a request between the two versions lacks a review by now.
#[test]
fn nobody_merges_a_tried_version_by_hand_once_a_fact_fails() -> Outcome {
    let desk = Desk::open()?.taking_versions()?;
    desk.write_as("manager", tried(false)?)?;
    let stopped = desk.unmerged(&over_a_merge())?;
    assert!(
        matches!(stopped.as_slice(), [why] if why.contains("merged without the reviews")),
        "{stopped:?}"
    );
    Ok(())
}

/// Break: ask the settings only as the version is tried, or of a person alone, and it merges with no review after they ask for
/// its reviews again.
#[test]
fn a_tried_version_waits_for_its_reviews_once_the_settings_ask_for_them() -> Outcome {
    let desk = Desk::open()?;
    desk.write_as("manager", tried(false)?)?;
    let good = Case::good();
    for stopped in [desk.unmerged(&good)?, desk.unmerged_by_itself(&good)?] {
        assert!(
            matches!(stopped.as_slice(), [why] if why.contains("no approval")),
            "{stopped:?}"
        );
    }
    let desk = desk.reviewed()?;
    assert_eq!(desk.unmerged(&good)?, [""; 0]);
    Ok(())
}
