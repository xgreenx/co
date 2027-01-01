//! What a merge line gives the owner to press: a merge that waits for nothing but the owner's word, and nothing else.

use std::collections::BTreeMap;

use co_core::{
    Decision,
    DecisionId,
    MergesWithoutOwner,
    PrDecided,
    PrRow,
    PrState,
    PullRequestRef,
    Verdict,
    details::{
        Details,
        His,
    },
};
use co_fixtures::{
    github::{
        FakeGitHub,
        OWNER_LOGIN,
    },
    pr,
    tasks::{
        HEAD,
        REPO,
        URL,
        commit_id,
        verdict_of,
    },
};
use co_github::{
    Act,
    IssueText,
    Login,
    MergeMethod,
    MergeStatus,
    ReviewDecision,
    RollupState,
    Settlement,
    Size,
    Title,
};
use co_ledger::decisions::{
    Ends,
    Level,
};
use co_lints::Gap;
use co_messages::{
    button::Buttons,
    messages::record::{
        ByItself,
        MergeLine,
        What,
    },
    msg::merge::{
        Offer,
        Whose,
    },
};
use co_review::{
    look::OneLine,
    merge::{
        Files,
        HeadFiles,
        MergeRequest,
    },
    tested::Tested,
};
use co_store::roster::Change;

use crate::{
    fixture::{
        Checks,
        Desk,
        Outcome,
        Told,
    },
    merge::{
        Joining as _,
        github,
        with,
    },
};

/// A line of the request's author, for the commit it ends at.
fn line() -> Outcome<MergeLine> {
    Ok(MergeLine {
        id: "M-200000".parse()?,
        by: "local_developer".to_owned(),
        pr: URL.parse()?,
        sha: HEAD.to_owned(),
        tested_on: None,
        unnamed: None,
        by_itself: None,
        what: What::said("What: Parcels arrive on Sundays too."),
    })
}

/// `github`, whose request 9 needs the check `tests` and has a title and no text.
fn titled(mut github: FakeGitHub) -> Outcome<FakeGitHub> {
    github.ci.get_mut(URL).ok_or("PR 9's checks")?.required = vec!["tests".to_owned()];
    let settled = Settlement {
        state: PrState::Open,
        title: Title {
            text: "Deliver on Sundays".to_owned(),
            outside: false,
        },
        at: None,
        by: String::new(),
        base: "main".to_owned(),
        branch: "feature".to_owned(),
        fork: false,
        head: commit_id(""),
        size: Some(Size {
            files: 1,
            added: 1,
            removed: 0,
        }),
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

/// The decision that carries the merge, and whether it links the request.
fn decided(whose: Whose) -> Outcome<(DecisionId, bool)> {
    match whose {
        Whose::Decided(by) => Ok((by.decision, by.links)),
        other => Err(format!("{other:?}").into()),
    }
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

    /// The author names `id` as the decision that request 9 is to merge by.
    pub(crate) fn names(&self, id: DecisionId) -> Outcome {
        let named = PrDecided {
            url: URL.parse::<PullRequestRef>()?.into(),
            decision: id,
        };
        self.write_as("developer", named)
    }

    /// `role` approves request 9 and says `word` of `id`.
    fn says(&self, role: &str, word: &str, id: DecisionId) -> Outcome {
        let said = Verdict {
            checks: vec![format!("{word}{id}")],
            ..verdict_of(role, Decision::Approve)
        };
        self.write_as(role, said)
    }

    fn whose(&self, github: &FakeGitHub, line: &MergeLine) -> Outcome<Whose> {
        self.whose_checked(
            github,
            &Checks::telling(Ok(Files::Clean("passes".to_owned()))),
            line,
        )
    }

    /// [`Desk::whose`], with the files of its merge checked by `files`.
    fn whose_checked(
        &self,
        github: &FakeGitHub,
        files: &dyn HeadFiles,
        line: &MergeLine,
    ) -> Outcome<Whose> {
        let mut co = self.co("manager");
        let buttons = Buttons::of(co.build)?;
        Ok(co.whose(github, (&buttons, &[]), files, line)?)
    }

    /// What the owner gets for the line.
    fn offer(&self, github: &FakeGitHub) -> Outcome<Offer> {
        match self.whose(github, &line()?)? {
            Whose::Owner(offer) => Ok(*offer),
            other => Err(format!("{other:?}").into()),
        }
    }
}

/// Breaks: leave out why it is the owner's; give the request's title as the item's text; leave the link out; or say no
/// more of the press than that it merges.
#[test]
fn a_merge_that_waits_for_the_owners_word_alone_is_the_owners_to_press() -> Outcome {
    let desk = Desk::asking()?;
    let offer = desk.offer(&titled(github())?)?;
    let merge = Act::Merge {
        pr: URL.parse()?,
        head: HEAD.parse()?,
        base: "main".to_owned(),
        how: MergeMethod::Squash,
        approves: false,
    };
    assert_eq!(offer.act, merge);
    assert_eq!(offer.what, "Parcels arrive on Sundays too.");
    let Details {
        why, choices, his, ..
    } = &offer.details;
    assert!(
        why.ends_with(&format!("Its checks: passed. {URL}")),
        "{why}"
    );
    let follows = choices.first().map(|choice| &*choice.then);
    assert_eq!(
        follows,
        Some("We have no description of what this does. Ask before you press.")
    );
    assert!(matches!(his, Some(His::Act(_))), "{his:?}");
    Ok(())
}

/// Break: offer it all the same, and the owner has to guess what the merge is good for.
#[test]
fn a_line_that_does_not_say_what_gets_better_offers_nothing() -> Outcome {
    let unsaid = MergeLine {
        what: None,
        ..line()?
    };
    assert_eq!(
        Desk::asking()?.whose(&titled(github())?, &unsaid)?,
        Whose::Unsaid
    );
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
        let act = desk.offer(&titled(github)?)?.act;
        match by_itself {
            true => assert!(matches!(act, Act::Approve { .. }), "{act:?}"),
            false => assert!(matches!(act, Act::Merge { approves: true, .. }), "{act:?}"),
        }
    }
    Ok(())
}

/// GitHub lets nobody approve their own. Breaks, each in turn: give the approval first, or give it alone where GitHub then
/// merges by itself, and the owner is never asked for a merge that only their press lets past the rule.
#[test]
fn a_request_that_the_owner_opened_is_offered_without_an_approval() -> Outcome {
    let desk = Desk::asking()?;
    for by_itself in [false, true] {
        let own = with(|ci, merge, _| {
            ci.opener = Login::from(OWNER_LOGIN);
            merge.status = MergeStatus::Blocked;
            merge.decision = Some(ReviewDecision::ReviewRequired);
            merge.by_itself = by_itself;
        })?;
        let act = desk.offer(&titled(own)?)?.act;
        assert!(
            matches!(
                act,
                Act::Merge {
                    approves: false,
                    ..
                }
            ),
            "{by_itself}: {act:?}"
        );
    }
    Ok(())
}

/// Break: leave the merge table out, and the owner is asked for each merge of the company's.
#[test]
fn a_merge_of_the_companys_is_not_the_owners_to_press() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    assert_eq!(desk.whose(&titled(github())?, &line()?)?, Whose::Company);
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
        (
            "a conflict",
            with(|_, merge, _| merge.status = MergeStatus::Dirty)?,
        ),
        ("merged", with(|_, merge, _| merge.state = PrState::Merged)?),
        (
            "a new head",
            with(|ci, _, _| ci.head = commit_id(&"b".repeat(40)))?,
        ),
    ];
    for (why, github) in cases {
        assert_eq!(
            desk.whose(&titled(github)?, &line()?)?,
            Whose::NotYet,
            "{why}"
        );
    }
    let unknown = with(|_, merge, _| merge.status = MergeStatus::Unknown)?;
    assert_eq!(desk.whose(&titled(unknown)?, &line()?)?, Whose::Untold);

    let github = titled(github())?;
    let lines = [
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
    let mut joint = titled(self::github())?;
    joint.joins(URL, &[pr!(10)])?;
    assert_eq!(desk.whose(&joint, &line()?)?, Whose::NotYet, "a joint one");
    Ok(())
}

/// Breaks, each in turn: tell of the company's merge as if its lints had looked; pass over a joint one; take one that lacks a
/// review, a check or the owner's go for one that its lints alone keep; or keep it back for a check that no rule requires.
#[test]
fn a_merge_that_the_lints_alone_keep_is_told_whoever_merges_it() -> Outcome {
    let company = Desk::open()?.approved(URL)?;
    let owner = Desk::asking()?;
    let unread = || Some(Gap::NotYet("its build waits".to_owned()));
    let github = titled(github())?;
    let mut joint = titled(self::github())?;
    joint.joins(URL, &[pr!(10)])?;
    // The check `tests`, which is required, passed or not; another one still runs.
    let runs = |passed: bool| -> Outcome<FakeGitHub> {
        let mut github = titled(with(|ci, _, _| ci.state = Some(RollupState::Pending))?)?;
        let ci = github.ci.get_mut(URL).ok_or("PR 9's checks")?;
        ci.running.push("Index".to_owned());
        match passed {
            true => ci.passed = ci.required.clone(),
            false => {
                ci.passed.clear();
                ci.running.push("tests".to_owned());
            }
        }
        Ok(github)
    };
    let approval = titled(with(|_, merge, _| {
        merge.status = MergeStatus::Blocked;
        merge.decision = Some(ReviewDecision::ReviewRequired);
    })?)?;
    for desk in [&company, &owner] {
        desk.lints.0.replace(unread());
        for github in [&github, &joint] {
            assert_eq!(desk.whose(github, &line()?)?, Whose::Unread);
        }
        assert_eq!(desk.whose(&approval, &line()?)?, Whose::Unread);
        assert_eq!(desk.whose(&runs(true)?, &line()?)?, Whose::Unread);
        assert_eq!(desk.whose(&runs(false)?, &line()?)?, Whose::NotYet);
        let unknown = titled(with(|_, merge, _| merge.status = MergeStatus::Unknown)?)?;
        assert_eq!(desk.whose(&unknown, &line()?)?, Whose::Untold);
    }
    let unreviewed = Desk::open()?;
    unreviewed.lints.0.replace(unread());
    assert_eq!(unreviewed.whose(&github, &line()?)?, Whose::NotYet);

    company
        .lints
        .0
        .replace(Some(Gap::Author("it does not compile".to_owned())));
    assert_eq!(company.whose(&github, &line()?)?, Whose::Company);
    company.lints.0.replace(None);
    assert_eq!(company.whose(&github, &line()?)?, Whose::Company);
    assert_eq!(company.whose(&joint, &line()?)?, Whose::NotYet);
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
        let mut github = titled(github())?;
        github.states.insert(first.to_string(), state);
        let whose = desk.whose(&github, &line)?;
        assert_eq!(matches!(whose, Whose::Owner(_)), offered, "{state:?}");
    }
    Ok(())
}

/// Breaks: leave the stop out; or let it hold a row that it leaves out.
#[test]
fn no_merge_is_offered_while_the_owner_stops_the_work_on_its_row() -> Outcome {
    for (except, held) in [(None, true), (Some("Docs"), true), (Some("Fee"), false)] {
        let desk = Desk::asking()?;
        let fee = PrRow {
            url: URL.parse::<PullRequestRef>()?.into(),
            row: "Fee".to_owned(),
            beside: Vec::new(),
        };
        desk.write_as("developer", fee)?;
        desk.staff(Change::Held {
            at: "2026-12-17T10:00:00+00:00".parse()?,
            entry: "P-1".to_owned(),
            words: "stop".to_owned(),
            except: except
                .iter()
                .map(|row| format!("{}/{row}", desk.id()))
                .collect(),
        })?;
        let whose = desk.whose(&titled(github())?, &line()?)?;
        assert_eq!(whose == Whose::Untold, held, "{except:?}: {whose:?}");
    }
    Ok(())
}

/// Breaks: keep each head without a check back, and no request of a repository without checks is ever offered; offer
/// what nothing tested, where no run is asked for either; or say that its checks passed.
#[test]
fn where_github_runs_no_check_the_runs_that_the_line_names_stand_for_them() -> Outcome {
    let desk = Desk::asking()?;
    let mut github = titled(with(|ci, _, _| ci.state = None)?)?;
    github
        .ci
        .get_mut(URL)
        .ok_or("PR 9's checks")?
        .required
        .clear();
    let owed = Tested::Owed("no run ended on its files.".to_owned());
    let passed = desk.tests.0.replace(owed);
    assert_eq!(desk.whose(&github, &line()?)?, Whose::NotYet);
    desk.tests.0.replace(passed);
    let offer = desk.offer(&github)?;
    assert!(
        offer.details.why.contains("Its checks: none at this head."),
        "{}",
        offer.details.why
    );
    let unnamed = MergeLine {
        unnamed: Some(vec!["cargo test".to_owned()]),
        ..line()?
    };
    assert_eq!(desk.whose(&github, &unnamed)?, Whose::NotYet);
    assert_eq!(
        desk.asking_no_run()?.whose(&github, &line()?)?,
        Whose::NotYet
    );
    let every = Desk::asking()?.asking_every_test("")?;
    every.offer(&github)?;
    Ok(())
}

/// Breaks: ask for a run or a check on GitHub all the same; count the settings check where it is made for another
/// repository alone, or beside a check that GitHub requires; or tell the owner of no check at all.
#[test]
fn the_settings_check_stands_for_the_runs_where_none_is_asked_for() -> Outcome {
    let desk = Desk::asking()?.asking_the_settings_check()?;
    let mut github = titled(with(|ci, _, _| ci.state = None)?)?;
    github
        .ci
        .get_mut(URL)
        .ok_or("PR 9's checks")?
        .required
        .clear();
    let why = desk.offer(&github)?.details.why;
    let passed = "Its checks: none on GitHub, and the check of the settings passed.";
    assert!(why.contains(passed), "{why}");
    let elsewhere = Checks::telling(Ok(Files::Elsewhere));
    assert_eq!(
        desk.whose_checked(&github, &elsewhere, &line()?)?,
        Whose::NotYet
    );
    github.ci.get_mut(URL).ok_or("PR 9's checks")?.required = vec!["tests".to_owned()];
    assert_eq!(desk.whose(&github, &line()?)?, Whose::NotYet);
    Ok(())
}

/// Breaks: leave the reviews out; or leave a member's hold out.
#[test]
fn a_merge_without_its_reviews_or_with_a_hold_is_not_offered() -> Outcome {
    let github = titled(github())?;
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

/// The owner's list gets no merge whose files have a fault that main lacks, and one with main's own faults tells them
/// beside the press, below the link; a check that can't be made is tried again. Breaks: offer a faulty merge; leave
/// main's faults out of what the owner reads; or count a check not made as passed.
#[test]
fn the_files_of_a_merge_are_checked_before_it_is_offered() -> Outcome {
    let desk = Desk::asking()?;
    let github = titled(github())?;
    let fault = "`co settings check` finds at the merge: a brief names a stale command.";
    let faulty = Checks::telling(Ok(Files::Faulty(fault.to_owned())));
    assert_eq!(
        desk.whose_checked(&github, &faulty, &line()?)?,
        Whose::Faulty(fault.to_owned())
    );
    let mains = "`co settings check` finds at main 0123abc, and nothing more at the merge:\n- a stale command";
    let passes = Checks::telling(Ok(Files::Pass(mains.to_owned())));
    let Whose::Owner(offer) = desk.whose_checked(&github, &passes, &line()?)? else {
        return Err("a merge with main's faults alone is not offered".into());
    };
    let why = &offer.details.why;
    assert!(
        why.ends_with(&format!("Its checks: passed. {URL}\n\n{mains}")),
        "{why}"
    );
    let unchecked = Checks::telling(Err("the fetch failed".to_owned()));
    assert_eq!(
        desk.whose_checked(&github, &unchecked, &line()?)?,
        Whose::Untold
    );
    Ok(())
}

/// The files are checked last, as the check fetches and lays a tree. Break: check them before the stops.
#[test]
fn a_merge_kept_off_the_list_for_another_reason_lays_no_tree() -> Outcome {
    let desk = Desk::asking()?;
    let github = titled(github())?;
    let checks = Checks::telling(Ok(Files::Clean("passes".to_owned())));
    let unnamed = MergeLine {
        unnamed: Some(vec!["cargo test".to_owned()]),
        ..line()?
    };
    assert_eq!(
        desk.whose_checked(&github, &checks, &unnamed)?,
        Whose::NotYet
    );
    let unsaid = MergeLine {
        what: None,
        ..line()?
    };
    assert_eq!(
        desk.whose_checked(&github, &checks, &unsaid)?,
        Whose::Unsaid
    );
    assert_eq!(checks.asked.get(), 0);
    Ok(())
}

/// Breaks: ask the owner again for a merge that they decided; let one of the two speak for both; or keep the merge from the
/// owner though a reviewer says that the decision does not cover it.
#[test]
fn a_merge_that_the_owner_decided_is_a_managers_once_both_say_it_covers() -> Outcome {
    let desk = Desk::asking()?;
    let github = titled(github())?;
    let id = desk.decides("alerts may change")?;
    desk.names(id)?;
    let whose = || desk.whose(&github, &line()?);
    assert_eq!(whose()?, Whose::NotYet);
    desk.says("architect", Verdict::COVERS, id)?;
    assert_eq!(whose()?, Whose::NotYet);
    desk.says("security-auditor", Verdict::COVERS, id)?;
    assert_eq!(decided(whose()?)?, (id, false));
    desk.says("security-auditor", Verdict::NOT_COVERED, id)?;
    let why = desk.offer(&github)?.details.why;
    assert!(
        why.contains("security-auditor: ")
            && why.contains("says that it does not cover the change"),
        "{why}"
    );
    Ok(())
}

/// Breaks: wait for a word on a decision that links the request; or take one that is for something else.
#[test]
fn a_decision_that_links_the_request_waits_for_no_word_and_a_foreign_one_carries_nothing()
-> Outcome {
    let github = titled(github())?;
    let desk = Desk::asking()?;
    let links = desk.decides(&format!("{URL} may merge"))?;
    desk.names(links)?;
    assert_eq!(decided(desk.whose(&github, &line()?)?)?, (links, true));

    let desk = Desk::asking()?;
    let elsewhere = Level::Repository("example/elsewhere".parse()?);
    let foreign =
        desk.decision_on("2026-12-17", elsewhere, Ends::Replaced, "all may merge")?;
    desk.names(foreign)?;
    let why = desk.offer(&github)?.details.why;
    assert!(
        why.contains("it has ended or is for something else"),
        "{why}"
    );
    Ok(())
}

/// Breaks: hand a manager a merge that waits for checks or has faulty files; or one that GitHub wants the owner to approve
/// where the company's merge gives no approve of theirs.
#[test]
fn a_decided_merge_waits_for_all_that_the_owners_waits_for() -> Outcome {
    let desk = Desk::asking()?;
    let id = desk.decides(&format!("{URL} may merge"))?;
    desk.names(id)?;
    let red = with(|ci, _, _| ci.state = Some(RollupState::Failure))?;
    assert_eq!(desk.whose(&titled(red)?, &line()?)?, Whose::NotYet);
    let faulty = Checks::telling(Ok(Files::Faulty("a fault".to_owned())));
    let whose = desk.whose_checked(&titled(github())?, &faulty, &line()?)?;
    assert_eq!(whose, Whose::Faulty("a fault".to_owned()));

    let wants = titled(with(|_, merge, _| {
        merge.status = MergeStatus::Blocked;
        merge.decision = Some(ReviewDecision::ReviewRequired);
    })?)?;
    assert!(matches!(desk.whose(&wants, &line()?)?, Whose::Owner(_)));
    let mut co = desk.co("manager");
    let buttons = Buttons::of(co.build)?;
    let files = Checks::telling(Ok(Files::Clean("passes".to_owned())));
    let as_owner = [URL.parse::<PullRequestRef>()?.repo];
    let whose = co.whose(&wants, (&buttons, &as_owner), &files, &line()?)?;
    assert_eq!(decided(whose)?, (id, true));
    Ok(())
}

/// The desk where a manager judges each merge.
fn judged() -> Outcome<Desk> {
    Desk::open()?.approved(URL)?.judged_by_a_manager(REPO)
}

/// Breaks: put it on the owner's list; tell nobody; wait for a word on the decision that the author named; or ask the
/// manager before its checks passed or for a line that does not say what gets better.
#[test]
fn a_merge_that_a_manager_judges_is_theirs_once_nothing_else_is_missing() -> Outcome {
    let desk = judged()?;
    desk.names(desk.decides("alerts may change")?)?;
    let github = titled(github())?;
    let Whose::Manager(asks) = desk.whose(&github, &line()?)? else {
        return Err("no manager is asked".into());
    };
    assert_eq!(asks.what, "Parcels arrive on Sundays too.");
    assert!(asks.why.contains("judges whether it needs"), "{}", asks.why);
    assert!(!asks.lacks_approval);
    let unsaid = MergeLine {
        what: None,
        ..line()?
    };
    assert_eq!(desk.whose(&github, &unsaid)?, Whose::Unsaid);
    let red = with(|ci, _, _| ci.state = Some(RollupState::Failure))?;
    assert_eq!(desk.whose(&titled(red)?, &line()?)?, Whose::NotYet);
    Ok(())
}

/// Breaks: let a team lead merge what a manager judges; or ask the manager for a decision of the owner's.
#[test]
fn a_manager_merges_what_they_judge_without_a_decision_and_a_team_lead_does_not()
-> Outcome {
    let desk = judged()?;
    let github = titled(github())?;
    let request = MergeRequest {
        pr: URL.parse()?,
        sha: HEAD.parse()?,
        unnamed: None,
        read: None,
        decision: None,
        reverts: None,
    };
    let merges = |role: &str| -> Outcome<Option<String>> {
        let mut co = desk.co(role);
        let state = co.state(&github, &request.pr)?;
        let refused = co.mergeable(&github, &request, &state).err();
        Ok(refused.map(|why| why.to_string()))
    };
    assert_eq!(merges("manager")?, None);
    let why = merges("team-lead")?.ok_or("a team lead merged it")?;
    assert!(why.contains("A manager merges"), "{why}");
    Ok(())
}

/// Break: let a manager judge a merge of a task whose every merge the owner decides.
#[test]
fn a_task_that_asks_the_owner_asks_them_where_a_manager_judges_too() -> Outcome {
    let desk = Desk::asking()?.judged_by_a_manager(REPO)?;
    let details = desk.offer(&titled(github())?)?.details;
    assert!(format!("{details:?}").contains("asks you about every pull request"));
    Ok(())
}

/// Breaks: let anybody but a manager ask the owner; leave the reason out of what the owner reads; let the manager merge
/// what the owner decides; or go on asking the owner once it is taken back.
#[test]
fn a_merge_that_the_manager_hands_up_is_the_owners_until_it_is_taken_back() -> Outcome {
    let github = titled(github())?;
    let pr: PullRequestRef = URL.parse()?;
    for desk in [judged()?, Desk::open()?.approved(URL)?] {
        let before = desk.whose(&github, &line()?)?;
        assert!(!matches!(before, Whose::Owner(_)), "{before:?}");
        let why = || "it decides how names work".parse::<OneLine>();
        assert!(desk.co("team-lead").hands_up(&pr, Some(why()?)).is_err());
        assert!(desk.co("manager").hands_up(&pr, Some(why()?))?);
        assert!(!desk.co("manager").hands_up(&pr, Some(why()?))?);
        let told = desk.offer(&github)?.details;
        assert!(format!("{told:?}").contains("it decides how names work"));
        assert!(desk.co("manager").hands_up(&pr, None)?);
        assert_eq!(desk.whose(&github, &line()?)?, before);
    }
    Ok(())
}
