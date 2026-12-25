//! What a merge line gives the owner to press: a merge that waits for nothing but the owner's word, and nothing else.

use std::collections::BTreeMap;

use co_core::company::OWNER_LOGIN;
use co_core::details::His;
use co_core::{MergesWithoutOwner, PrState, PullRequestRef};
use co_fixtures::github::FakeGitHub;
use co_fixtures::tasks::{HEAD, URL, commit_id};
use co_github::{Act, IssueText, Login, MergeMethod, MergeStatus, ReviewDecision, RollupState, Settlement, Title};
use co_messages::button::Buttons;
use co_messages::messages::record::{ByItself, MergeLine, What};
use co_messages::msg::merge::{Offer, Whose};
use co_store::roster::Change;

use crate::fixture::{Desk, Outcome, Told};
use crate::merge::{github, with};

/// A line of the request's author, for the commit it ends at.
fn line() -> Outcome<MergeLine> {
    Ok(MergeLine {
        id: "M-200000".parse()?,
        by: "local_developer".to_owned(),
        pr: URL.parse()?,
        sha: HEAD.to_owned(),
        tested_on: None,
        joint: false,
        unnamed: None,
        by_itself: None,
        what: None,
    })
}

/// `github`, whose request 9 needs the check `tests` and has a title that a stranger wrote or not, and no text.
fn titled(mut github: FakeGitHub, outside: bool) -> Outcome<FakeGitHub> {
    github.ci.get_mut(URL).ok_or("PR 9's checks")?.required = vec!["tests".to_owned()];
    let settled = Settlement {
        state: PrState::Open,
        title: Title {
            text: "Deliver on Sundays".to_owned(),
            outside,
        },
        at: None,
        by: String::new(),
        branch: "feature".to_owned(),
        fork: false,
        head: commit_id(""),
        commit: None,
    };
    github.settled = BTreeMap::from([(URL.to_owned(), settled)]);
    let text = IssueText {
        opened: "2026-12-17T08:00:00+00:00".parse()?,
        body: None,
    };
    github.issue_texts.insert(URL.to_owned(), text);
    Ok(github)
}

impl Desk {
    /// The desk where request 9 has its approves, and the owner merges each request of its task.
    pub(crate) fn asking() -> Outcome<Desk> {
        let desk = Desk::open()?.approved(URL)?;
        let asks = MergesWithoutOwner {
            on: false,
            decision: None,
            word: None,
        };
        desk.write_as("manager", asks)?;
        Ok(desk)
    }

    fn whose(&self, github: &FakeGitHub, line: &MergeLine) -> Outcome<Whose> {
        let mut co = self.co("manager");
        let buttons = Buttons::of(co.build)?;
        Ok(co.whose(github, &buttons, line)?)
    }

    /// What the owner gets for the line.
    fn offer(&self, github: &FakeGitHub) -> Outcome<Offer> {
        match self.whose(github, &line()?)? {
            Whose::Owner(offer) => Ok(*offer),
            other => Err(format!("{other:?}").into()),
        }
    }
}

/// Breaks: leave out why it is the owner's; or give a stranger's title as the item's text.
#[test]
fn a_merge_that_waits_for_the_owners_word_alone_is_the_owners_to_press() -> Outcome {
    let desk = Desk::asking()?;
    let offer = desk.offer(&titled(github(), false)?)?;
    let merge = Act::Merge {
        pr: URL.parse()?,
        head: HEAD.parse()?,
        base: "main".to_owned(),
        how: MergeMethod::Squash,
        approves: false,
    };
    assert_eq!(offer.act, merge);
    assert_eq!(offer.what, format!("Merge {URL}: \u{201c}Deliver on Sundays\u{201d}"));
    assert!(matches!(offer.details.his, Some(His::Act(_))), "{:?}", offer.details);

    let offer = desk.offer(&titled(github(), true)?)?;
    assert_eq!(offer.what, format!("Merge {URL}"));
    Ok(())
}

/// Breaks: leave the author's sentence out; or tell the owner that nobody named an order.
#[test]
fn the_owner_reads_what_the_merge_is_good_for_in_its_authors_words() -> Outcome {
    let desk = Desk::asking()?;
    let github = titled(github(), false)?;
    let cases = [
        (
            What::said("What: Parcels arrive on Sundays too."),
            "Parcels arrive on Sundays too.",
        ),
        (
            None,
            "Its author asks for this merge, and does not say what it is good for.",
        ),
    ];
    for (what, why) in cases {
        let Whose::Owner(offer) = desk.whose(&github, &MergeLine { what, ..line()? })? else {
            return Err("not the owner's".into());
        };
        assert_eq!(offer.details.why, why);
    }
    Ok(())
}

/// Breaks: merge without the approval that GitHub waits for; or merge what GitHub merges by itself after it.
#[test]
fn a_merge_that_github_wants_approved_is_approved_by_the_same_press() -> Outcome {
    let desk = Desk::asking()?;
    for by_itself in [false, true] {
        let github = with(|_, merge, _| {
            merge.status = MergeStatus::Blocked;
            merge.decision = Some(ReviewDecision::ReviewRequired);
            merge.by_itself = by_itself;
        })?;
        let act = desk.offer(&titled(github, false)?)?.act;
        match by_itself {
            true => assert!(matches!(act, Act::Approve { .. }), "{act:?}"),
            false => assert!(matches!(act, Act::Merge { approves: true, .. }), "{act:?}"),
        }
    }
    Ok(())
}

/// GitHub lets nobody approve their own. Break: give the approval first, and the owner is never asked for a merge that
/// only their press lets past the rule.
#[test]
fn a_request_that_the_owner_opened_is_offered_without_an_approval() -> Outcome {
    let desk = Desk::asking()?;
    let own = with(|ci, merge, _| {
        ci.opener = Login::from(&*OWNER_LOGIN);
        merge.status = MergeStatus::Blocked;
        merge.decision = Some(ReviewDecision::ReviewRequired);
    })?;
    let act = desk.offer(&titled(own, false)?)?.act;
    assert!(matches!(act, Act::Merge { approves: false, .. }), "{act:?}");
    Ok(())
}

/// Break: leave the merge table out, and the owner is asked for each merge of the company's.
#[test]
fn a_merge_of_the_companys_is_not_the_owners_to_press() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    assert_eq!(desk.whose(&titled(github(), false)?, &line()?)?, Whose::Company);
    Ok(())
}

/// Each reason alone keeps it back. Breaks: take one of them out, and the owner is asked for a merge that would be
/// refused, or for a commit that nobody read.
#[test]
fn a_merge_that_waits_for_something_else_is_not_offered() -> Outcome {
    let desk = Desk::asking()?;
    let red = |state| with(|ci, _, _| ci.state = Some(state));
    let cases = [
        ("a check runs", red(RollupState::Pending)?),
        ("a check failed", red(RollupState::Failure)?),
        ("no check ran that must", with(|ci, _, _| ci.state = None)?),
        ("a draft", with(|ci, _, _| ci.draft = true)?),
        ("a conflict", with(|_, merge, _| merge.status = MergeStatus::Dirty)?),
        ("merged", with(|_, merge, _| merge.state = PrState::Merged)?),
        ("a new head", with(|ci, _, _| ci.head = commit_id(&"b".repeat(40)))?),
    ];
    for (why, github) in cases {
        assert_eq!(desk.whose(&titled(github, false)?, &line()?)?, Whose::NotYet, "{why}");
    }
    let unknown = with(|_, merge, _| merge.status = MergeStatus::Unknown)?;
    assert_eq!(desk.whose(&titled(unknown, false)?, &line()?)?, Whose::Untold);

    let github = titled(github(), false)?;
    let lines = [
        ("a joint one", MergeLine { joint: true, ..line()? }),
        (
            "a run not named",
            MergeLine {
                unnamed: Some(vec!["cargo test".into()]),
                ..line()?
            },
        ),
        (
            "another member's",
            MergeLine {
                by: "local_peer".to_owned(),
                ..line()?
            },
        ),
        (
            "an older commit's",
            MergeLine {
                sha: "b".repeat(40),
                ..line()?
            },
        ),
        (
            "a short name's",
            MergeLine {
                sha: "aaaaaaa".to_owned(),
                ..line()?
            },
        ),
    ];
    for (why, line) in lines {
        assert_eq!(desk.whose(&github, &line)?, Whose::NotYet, "{why}");
    }
    Ok(())
}

/// Breaks: leave the order of the line out, and the owner merges a request before the one it needs; or take a closed one
/// for merged.
#[test]
fn a_merge_after_another_is_offered_once_that_one_is_merged() -> Outcome {
    let desk = Desk::asking()?;
    let first = PullRequestRef {
        number: 8,
        ..URL.parse()?
    };
    let line = MergeLine {
        by_itself: Some(ByItself {
            after: vec![first.clone()],
        }),
        ..line()?
    };
    for (state, offered) in [
        (PrState::Open, false),
        (PrState::Closed, false),
        (PrState::Merged, true),
    ] {
        let mut github = titled(github(), false)?;
        github.states.insert(first.to_string(), state);
        let whose = desk.whose(&github, &line)?;
        assert_eq!(matches!(whose, Whose::Owner(_)), offered, "{state:?}");
    }
    Ok(())
}

/// Break: leave the stop out.
#[test]
fn no_merge_is_offered_while_the_owner_stops_all_work() -> Outcome {
    let desk = Desk::asking()?;
    desk.staff(Change::Held {
        at: "2026-12-17T10:00:00+00:00".parse()?,
        entry: "P-1".to_owned(),
        words: "stop".to_owned(),
    })?;
    assert_eq!(desk.whose(&titled(github(), false)?, &line()?)?, Whose::Untold);
    Ok(())
}

/// Breaks: keep each head without a check back, and no request of a repository without checks is ever offered; offer
/// what nothing tested, where no run is asked for either; or say that its checks passed.
#[test]
fn where_github_runs_no_check_the_runs_that_the_line_names_stand_for_them() -> Outcome {
    let desk = Desk::asking()?;
    let mut github = titled(with(|ci, _, _| ci.state = None)?, false)?;
    github.ci.get_mut(URL).ok_or("PR 9's checks")?.required.clear();
    let offer = desk.offer(&github)?;
    assert!(
        offer.details.step.ends_with("Its checks: none at this head."),
        "{}",
        offer.details.step
    );
    let unnamed = MergeLine {
        unnamed: Some(vec!["cargo test".to_owned()]),
        ..line()?
    };
    assert_eq!(desk.whose(&github, &unnamed)?, Whose::NotYet);
    assert_eq!(desk.asking_no_run()?.whose(&github, &line()?)?, Whose::NotYet);
    Ok(())
}

/// Breaks: leave the reviews out; or leave a member's hold out.
#[test]
fn a_merge_without_its_reviews_or_with_a_hold_is_not_offered() -> Outcome {
    let github = titled(github(), false)?;
    let unread = Desk::open()?;
    unread.write_as(
        "manager",
        MergesWithoutOwner {
            on: false,
            decision: None,
            word: None,
        },
    )?;
    assert_eq!(unread.whose(&github, &line()?)?, Whose::NotYet);

    let desk = Desk::asking()?;
    *desk.holds.0.borrow_mut() = Some(vec![Told::hold()?]);
    assert_eq!(desk.whose(&github, &line()?)?, Whose::NotYet);
    Ok(())
}
