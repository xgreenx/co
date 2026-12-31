//! A review that ends the `changes` of another member of its role.

use std::fs;

use co_core::{
    At,
    Decision,
    PrRow,
    RoleKey,
    Verdict,
};
use co_fixtures::{
    staff::fired,
    tasks::{
        HEAD,
        commit_id,
        linked,
        numbered,
        pull,
        verdict_of,
    },
};
use co_review::{
    handed::Others,
    live::Live,
    round::HasSeat,
    verdict::Judgment,
};
use co_store::task::Voice;

use super::{
    Bench,
    CLAUDE,
    Clone,
    FOLDER,
    FOUND,
    OLD,
    StoreError,
    Typed,
    URL,
    live_at,
    pr,
};
use crate::{
    findings::{
        Doc,
        FIXED,
        Found,
        Judged,
        KEPT,
        OPEN,
        SMALL,
    },
    fixture::{
        Outcome,
        Refused as _,
        member,
    },
};

/// A commit after [`OLD`] and before [`HEAD`].
const BETWEEN: &str = "b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7";
/// A moment after the first `changes`.
const NEWER: &str = "2026-12-17T10:40:00+00:00";
const TWICE: [Found; 2] = [
    KEPT,
    Found {
        place: "build/co/task.py:9",
        text: "keeps a stale row.",
        ..KEPT
    },
];
const SECOND_FIXED: Judged = Judged {
    finding: 2,
    ..FIXED
};

impl Bench {
    /// The member `name` leaves the staff.
    fn fire(&self, name: &str) -> Outcome {
        let line = fired("2026-12-17T10:01:00+00:00", name);
        let store = self.folder.store();
        store.log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))?;
        Ok(())
    }

    /// The member `peer` asked for two changes of PR 9 at [`OLD`], and `dev-8` and `dev-9` are developers beside it.
    fn asked() -> Outcome<Bench> {
        let mut bench = Bench::seated(&["developer"])?;
        bench.github.add(URL, HEAD, &["build/co/task.py"]);
        for name in ["dev-8", "dev-9"] {
            bench.hire(&format!("local_{name}"), name, "developer", CLAUDE)?;
        }
        bench.gave("peer", &Doc::of("approve", &[]))?;
        bench.gave("peer", &Doc::of("changes", &TWICE))?;
        Ok(bench)
    }

    /// `who`'s typed review of PR 9.
    fn gives(&self, who: &str, doc: &Doc<'_>) -> Outcome {
        let typed = self.typed(doc)?;
        let asked = Judgment {
            typed: Some(&typed),
            ..self.ask()
        };
        self.verdict(who, asked)?;
        Ok(())
    }

    /// `who`'s typed review of PR 9 while [`OLD`] was its head.
    fn gave(&self, who: &str, doc: &Doc<'_>) -> Outcome {
        self.gave_at(OLD, who, doc)
    }

    /// `who`'s typed review of PR 9 while `head` was its head.
    fn gave_at(&self, head: &str, who: &str, doc: &Doc<'_>) -> Outcome {
        let typed = self.typed(doc)?;
        let (old, live) = (commit_id(head), live_at(&["build/co/task.py"], None));
        self.co(who).verdict(&Judgment {
            sha: Some(&old),
            live: Some(&Live {
                head: old.clone(),
                ..live
            }),
            typed: Some(&typed),
            ..self.ask()
        })?;
        Ok(())
    }

    /// What `who` is refused that review with.
    fn refused(&self, who: &str, doc: &Doc<'_>) -> Outcome<String> {
        let typed = self.typed(doc)?;
        let asked = Judgment {
            typed: Some(&typed),
            ..self.ask()
        };
        Ok(self.verdict(who, asked).refused())
    }

    /// What `who`'s approve is answered while `reads` has the developer's seat of PR 9.
    fn approves_beside(&self, who: &str, reads: &str) -> Outcome<Option<String>> {
        let typed = self.typed(&Doc::of("approve", &[]))?;
        let reading = [HasSeat {
            group: vec!["developer".to_owned()],
            name: reads.to_owned(),
        }];
        let asked = Judgment {
            typed: Some(&typed),
            reading: &reading,
            tasks: None,
            ..self.ask()
        };
        Ok(self.verdict(who, asked).err().map(|why| why.to_string()))
    }

    /// What `who` says of PR 9 now: a `changes` stands until it ends, any other verdict at [`HEAD`] alone.
    fn stands(&self, who: &str) -> Outcome<Option<Decision>> {
        let who = format!("local_{who}");
        if self
            .load()?
            .asking(&pr(), &"developer".into())
            .iter()
            .any(|one| one.member == who)
        {
            return Ok(Some(Decision::Changes));
        }
        self.ballot(HEAD, &who, "developer")
    }
}

/// Breaks: leave the lifted verdict standing; or ask its giver to judge its findings again.
#[test]
fn a_changes_ends_with_another_s_review_that_judges_each_finding() -> Outcome {
    let bench = Bench::asked()?;
    assert_eq!(bench.stands("peer")?, Some(Decision::Changes));
    let lifting = Doc::of("approve", &[]).lifting("dry-peer", &[FIXED, SECOND_FIXED]);
    bench.gives("dev-8", &lifting)?;
    assert_eq!(
        (bench.stands("peer")?, bench.stands("dev-8")?),
        (None, Some(Decision::Approve))
    );
    assert!(
        bench
            .thread()
            .contains("Judges the findings of dry-peer:\n- 1: fixed\n- 2: fixed")
    );
    // Its own next review, of another commit, has no findings left to judge.
    bench.gave("peer", &Doc::of("changes", &[KEPT]))?;
    assert_eq!(bench.stands("peer")?, Some(Decision::Changes));
    Ok(())
}

/// Breaks: drop the open finding with the verdict that raised it; or let a second one end it at its own commit.
#[test]
fn a_review_that_still_asks_for_changes_stands_in_the_place_of_the_lifted_one() -> Outcome
{
    let bench = Bench::asked()?;
    let open = Judged { finding: 2, ..OPEN };
    let lifted = [FIXED, open];
    let refused = bench.refused(
        "dev-8",
        &Doc::of("approve", &[]).lifting("dry-peer", &lifted),
    )?;
    assert!(
        refused.contains(
            "open finding(s) of a medium or high severity: medium 2 of dry-peer"
        ),
        "{refused}"
    );
    bench.gives(
        "dev-8",
        &Doc::of("changes", &[]).lifting("dry-peer", &lifted),
    )?;
    assert_eq!(
        (bench.stands("peer")?, bench.stands("dev-8")?),
        (None, Some(Decision::Changes))
    );
    let refused =
        bench.refused("dev-9", &Doc::of("approve", &[]).lifting("dev-8", &[FIXED]))?;
    assert!(refused.contains("and dev-8 judged it at"), "{refused}");
    assert_eq!(bench.stands("dev-8")?, Some(Decision::Changes));
    Ok(())
}

/// Breaks: take a finding that nobody judged for a fixed one; let one member be named twice; let a changes without typed
/// findings be lifted; or lift one's own by another name.
#[test]
fn a_finding_that_the_review_does_not_judge_keeps_the_changes_standing() -> Outcome {
    let bench = Bench::asked()?;
    let approve = || Doc::of("approve", &[]);
    let whole = [FIXED, SECOND_FIXED];
    for (who, doc, why) in [
        (
            "dev-8",
            approve().lifting("dry-peer", &[FIXED]),
            "finding(s) 2 of dry-peer's verdicts",
        ),
        (
            "dev-8",
            approve()
                .lifting("dry-peer", &whole)
                .lifting("dry-peer", &whole),
            "lifts judges the verdict of dry-peer of 2026-12-17T10:00:00+00:00 more than once",
        ),
        (
            "dev-8",
            approve().lifting("nobody", &whole),
            "nobody has no open finding",
        ),
        (
            "peer",
            approve().after(&whole).lifting("dry-peer", &whole),
            "nobody else does",
        ),
    ] {
        let refused = bench.refused(who, &doc)?;
        assert!(refused.contains(why), "{who}: {refused}");
        assert_eq!(bench.stands("peer")?, Some(Decision::Changes), "{who}");
    }
    Ok(())
}

/// Breaks: record a second review of a role at one commit; take one of another role, or the first's own second one, for
/// such; or keep a word of the refused one.
#[test]
fn one_of_a_role_judges_a_commit_and_a_second_is_told_who() -> Outcome {
    let mut bench = Bench::seated(&["developer", "security-auditor"])?;
    bench.github.add(URL, HEAD, &["build/co/task.py"]);
    bench.hire("local_dev-8", "dev-8", "developer", CLAUDE)?;
    let approve = Doc::of("approve", &[]);
    bench.gives("peer", &approve)?;
    let before = bench.thread();
    for doc in [&approve, &Doc::of("changes", &[KEPT])] {
        let refused = bench.refused("dev-8", doc)?;
        assert!(
            refused.contains("no verdict is recorded: one developer reads")
                && refused.contains("dry-peer judged it at"),
            "{refused}"
        );
    }
    assert_eq!(bench.thread(), before);
    assert_eq!(bench.stands("dev-8")?, None);
    bench.gives("security-auditor", &approve)?;
    bench.gives("peer", &Doc::of("changes", &[KEPT]))?;
    assert_eq!(bench.stands("peer")?, Some(Decision::Changes));
    Ok(())
}

/// Breaks: record the review of one whose seat another has by now; or refuse one of another role, the author's own, or that
/// of who has the seat.
#[test]
fn who_lost_the_seat_is_told_who_reads_now() -> Outcome {
    let mut bench = Bench::seated(&["developer", "security-auditor"])?;
    bench.github.add(URL, HEAD, &["build/co/task.py"]);
    let refused = bench.approves_beside("peer", "dev-8")?.unwrap_or_default();
    assert!(refused.contains("and dev-8 reads it now"), "{refused}");
    assert_eq!(bench.stands("peer")?, None);
    for who in ["security-auditor", "developer"] {
        assert_eq!(bench.approves_beside(who, "dev-8")?, None, "{who}");
    }
    bench.hire("local_dev-8", "dev-8", "developer", CLAUDE)?;
    assert_eq!(bench.approves_beside("dev-8", "dev-8")?, None);
    Ok(())
}

/// Breaks: let an approve, or a `changes`, take the place of an earlier one whose findings it does not judge; or ask it of an
/// approve that follows an approve.
#[test]
fn whoever_takes_a_place_judges_what_was_asked_there() -> Outcome {
    let bench = Bench::asked()?;
    for (doc, open) in [
        (Doc::of("approve", &[]), "medium 1 of dry-peer"),
        (
            Doc::of("changes", &[KEPT]),
            "the changes that dry-peer asked for",
        ),
    ] {
        let refused = bench.refused("dev-8", &doc)?;
        assert!(
            refused.contains(open) && refused.contains("under `lifts`"),
            "{refused}"
        );
    }
    assert_eq!(bench.stands("peer")?, Some(Decision::Changes));
    let whole = [FIXED, SECOND_FIXED];
    bench.gave("peer", &Doc::of("approve", &[]).after(&whole))?;
    bench.gives("dev-8", &Doc::of("approve", &[]))?;
    assert_eq!(bench.stands("dev-8")?, Some(Decision::Approve));
    Ok(())
}

/// Break: let a plain `changes` of an older commit take the place of who approved the newest one.
#[test]
fn a_review_of_an_older_commit_takes_nobody_s_place() -> Outcome {
    let mut bench = Bench::seated(&["developer"])?;
    bench.github.add(URL, HEAD, &["build/co/task.py"]);
    bench.github.older.insert(URL.into(), vec![commit_id(OLD)]);
    bench.hire("local_dev-8", "dev-8", "developer", "codex")?;
    let older = commit_id(OLD);
    let plain = || Judgment {
        decision: Some(Decision::Changes),
        sha: Some(&older),
        note: "a race",
        ..bench.ask()
    };
    bench.gives("peer", &Doc::of("approve", &[]))?;
    let before = bench.thread();
    let refused = bench.verdict("dev-8", plain()).refused();
    assert!(
        refused.contains("dry-peer judged") && refused.contains("its newest commit"),
        "{refused}"
    );
    assert_eq!(bench.thread(), before);
    assert_eq!(bench.stands("peer")?, Some(Decision::Approve));
    Ok(())
}

/// Break: show the next one who gives a verdict what a replaced reader asked to change.
#[test]
fn what_a_replaced_reader_asked_is_shown_to_nobody() -> Outcome {
    let bench = Bench::asked()?;
    let auditor = RoleKey::from("security-auditor");
    let shown = || -> Outcome<String> {
        let task = bench.load()?;
        let others = Others::on(
            &task,
            &pull(URL),
            Voice::review("local_security-auditor"),
            &auditor,
        );
        Ok(others.to_string())
    };
    assert!(shown()?.contains("keeps a stale row."));
    let whole = [FIXED, SECOND_FIXED];
    bench.gives(
        "dev-8",
        &Doc::of("approve", &[]).lifting("dry-peer", &whole),
    )?;
    assert_eq!(shown()?, "");
    Ok(())
}

/// Breaks: let who left the staff keep their approve's round for ever; or judge at one commit what one who left asked to
/// change there.
#[test]
fn an_approve_of_one_who_left_the_staff_holds_no_round() -> Outcome {
    for (asked, holds) in [
        (Doc::of("approve", &[]), false),
        (Doc::of("changes", &[KEPT]), true),
    ] {
        let mut bench = Bench::seated(&["developer"])?;
        bench.github.add(URL, HEAD, &["build/co/task.py"]);
        for name in ["dev-8", "dev-9"] {
            bench.hire(&format!("local_{name}"), name, "developer", CLAUDE)?;
        }
        bench.gives("dev-9", &asked)?;
        bench.fire("dev-9")?;
        let approve = Doc::of("approve", &[]);
        if holds {
            let refused = bench.refused("dev-8", &approve)?;
            assert!(refused.contains("dev-9 judged it at"), "{refused}");
        } else {
            bench.gives("dev-8", &approve)?;
        }
        assert_eq!(bench.stands("dev-8")?.is_none(), holds);
    }
    Ok(())
}

/// Breaks: end a `changes` that holds nothing to judge without a word of its giver; or keep one that left from being
/// replaced.
#[test]
fn a_changes_without_findings_is_ended_by_its_giver_while_they_are_here() -> Outcome {
    for ends in [false, true] {
        let mut bench = Bench::seated(&["developer"])?;
        bench.github.add(URL, HEAD, &["build/co/task.py"]);
        bench.hire("local_dev-8", "dev-8", "developer", CLAUDE)?;
        bench.hire("local_dev-9", "dev-9", "developer", CLAUDE)?;
        let bare = Verdict {
            sha: Some(commit_id(OLD)),
            ..verdict_of("developer", Decision::Changes)
        };
        let by = member("dev-9");
        bench.folder.append(&bench.task, &by, bare.into(), None)?;
        let approve = Doc::of("approve", &[]);
        if ends {
            bench.fire("dev-9")?;
            bench.gives("dev-8", &approve)?;
        } else {
            let refused = bench.refused("dev-8", &approve)?;
            assert!(refused.contains("alone ends it"), "{refused}");
        }
        assert_eq!(bench.stands("dev-9")?.is_none(), ends);
    }
    Ok(())
}

/// Break: judge by number whatever stands when the review is written.
#[test]
fn a_changes_that_came_while_another_read_the_one_before_stands() -> Outcome {
    let bench = Bench::asked()?;
    let whole = [FIXED, SECOND_FIXED];
    bench.folder.clock().set(NEWER.parse::<At>()?.into());
    bench.gave("peer", &Doc::of("changes", &TWICE).after(&whole))?;
    let refused = bench.refused(
        "dev-8",
        &Doc::of("approve", &[]).lifting("dry-peer", &whole),
    )?;
    assert!(
        refused.contains(&format!("that stands was given at {NEWER}")),
        "{refused}"
    );
    assert_eq!(bench.stands("peer")?, Some(Decision::Changes));
    bench.gives(
        "dev-8",
        &Doc::of("approve", &[]).lifting_of(NEWER, "dry-peer", &whole),
    )?;
    assert_eq!(bench.stands("peer")?, None);
    Ok(())
}

/// Breaks: ask the last link alone; ask no plan row; or let a review beside the seats or one of another role lift.
#[test]
fn who_has_a_part_in_the_change_or_another_role_lifts_nothing() -> Outcome {
    let bench = Bench::asked()?;
    let lifting = Doc::of("approve", &[]).lifting("dry-peer", &[FIXED, SECOND_FIXED]);
    let refused = bench.refused("developer", &lifting)?;
    assert!(
        refused.contains("you have a part in the change"),
        "{refused}"
    );
    let refused = bench.refused("security-auditor", &lifting)?;
    assert!(
        refused.contains("dry-peer has no open finding"),
        "{refused}"
    );
    let folder = bench.folder.root().join(&bench.task);
    fs::write(
        folder.join("plan.md"),
        "| task | owner | files | state |\n|---|---|---|---|\n| Lock: the lock | dev-8 | company: build/co | open |\n",
    )?;
    let row = PrRow {
        url: pr().into(),
        row: "Lock".to_owned(),
        beside: Vec::new(),
    };
    bench
        .folder
        .append(&bench.task, &member("developer"), row.into(), None)?;
    let refused = bench.refused("dev-8", &lifting)?;
    assert!(
        refused.contains("you have a part in the change"),
        "{refused}"
    );
    bench.limits(
        "[[limit]]\nmember = \"dev-9\"\nnever = \"reviews\"\nreason = \"a word\"\n",
    )?;
    let refused = bench.refused("dev-9", &lifting)?;
    assert!(
        refused.contains("it is given beside the seats"),
        "{refused}"
    );
    assert_eq!(bench.stands("peer")?, Some(Decision::Changes));
    Ok(())
}

/// Break: ask who linked the request alone, and whoever opened its change before it lifts what stands on it.
#[test]
fn who_opened_the_change_lifts_nothing_after_another_linked_it() -> Outcome {
    let bench = Bench::asked()?;
    let writes = |who: &str, body| {
        let by = member(who);
        bench.folder.append(&bench.task, &by, body, None)
    };
    for body in numbered(URL) {
        writes("dev-8", body)?;
    }
    writes("developer", linked(URL))?;
    let lifting = Doc::of("approve", &[]).lifting("dry-peer", &[FIXED, SECOND_FIXED]);
    let refused = bench.refused("dev-8", &lifting)?;
    assert!(
        refused.contains("you have a part in the change"),
        "{refused}"
    );
    assert_eq!(bench.stands("peer")?, Some(Decision::Changes));
    Ok(())
}

/// Breaks: show no other's findings; show them to the author, or beside a read of the change since; or show those of a
/// lifted one.
#[test]
fn whoever_reads_the_change_sees_the_findings_it_may_judge() -> Outcome {
    let clone = Clone::open(100)?;
    clone
        .bench
        .hire("local_dev-8", "dev-8", "developer", CLAUDE)?;
    clone.typed("dev-8", &clone.heads[3], Typed::whole())?;
    let asked = Typed {
        doc: Doc::of("changes", &[FOUND]),
        ..Typed::whole()
    };
    clone.typed("peer", &clone.heads[4], asked)?;
    let listed = "dry-peer asks for changes as developer; a review that judges each of these ends that: \
                  \"lifts\": [{\"by\": \"dry-peer\", \"given\": \"2026-12-17T10:00:00+00:00\", \"prior\": […]}]\n1. medium, a.txt:3: drops the row.\n";
    let shown = clone.diff("dev-8", false, None)?;
    assert!(shown.contains(listed), "{shown}");
    for other in ["peer", "developer", "security-auditor"] {
        assert!(
            !clone
                .diff(other, false, None)?
                .contains("asks for changes as"),
            "{other}"
        );
    }
    let since = clone.diff("dev-8", true, None)?;
    assert!(
        since.contains("since: ") && !since.contains("asks for changes as"),
        "{since}"
    );
    let lifting = Typed {
        doc: Doc::of("approve", &[]).lifting("dry-peer", &[FIXED]),
        ..Typed::whole()
    };
    clone.typed("dev-8", &clone.heads[5], lifting)?;
    assert!(
        !clone
            .diff("dev-8", false, None)?
            .contains("asks for changes as")
    );
    Ok(())
}

/// Break: show the findings of a standing `changes` alone, and nobody ends what an approve left open.
#[test]
fn whoever_reads_the_change_sees_what_another_approve_left_open() -> Outcome {
    let clone = Clone::open(100)?;
    clone
        .bench
        .hire("local_dev-8", "dev-8", "developer", CLAUDE)?;
    let small = Found {
        place: FOUND.place,
        ..SMALL
    };
    let approves = Typed {
        doc: Doc::of("approve", &[small]),
        ..Typed::whole()
    };
    clone.typed("peer", &clone.heads[4], approves)?;
    let shown = clone.diff("dev-8", false, None)?;
    assert!(
        shown.contains("dry-peer left small findings open as developer"),
        "{shown}"
    );
    Ok(())
}

/// Break: show them to whoever has not looked yet.
#[test]
fn the_findings_of_this_very_commit_lead_nobody_s_look() -> Outcome {
    let clone = Clone::open(100)?;
    clone
        .bench
        .hire("local_dev-8", "dev-8", "developer", CLAUDE)?;
    let asked = Typed {
        doc: Doc::of("changes", &[FOUND]),
        ..Typed::whole()
    };
    clone.typed("peer", &clone.heads[5], asked)?;
    let shown = clone.diff("dev-8", false, None)?;
    assert!(
        !shown.contains("asks for changes as") && !shown.contains("drops the row"),
        "{shown}"
    );
    Ok(())
}

/// Breaks: ask a reviewer for another's small findings nowhere, and a mended one is a task at the merge; let another withdraw a finding; or take an approve that was judged
/// for one that asks for changes.
#[test]
fn a_review_of_the_whole_change_judges_what_another_approve_left_open() -> Outcome {
    let mut bench = Bench::seated(&["developer"])?;
    bench.github.add(URL, HEAD, &["build/co/task.py"]);
    bench.hire("local_dev-8", "dev-8", "developer", CLAUDE)?;
    bench.gave("peer", &Doc::of("approve", &[SMALL]))?;
    let approve = || Doc::of("approve", &[]);
    let refused = bench.refused("dev-8", &approve())?;
    assert!(
        refused.contains("the verdict that dry-peer gave at 2026-12-17T10:00:00+00:00 left findings open"),
        "{refused}"
    );
    let withdrawn = Judged {
        withdrawn: Some("a slip"),
        ..OPEN
    };
    let refused = bench.refused("dev-8", &approve().lifting("dry-peer", &[withdrawn]))?;
    assert!(refused.contains("dry-peer alone withdraws it"), "{refused}");
    bench.gives("dev-8", &approve().lifting("dry-peer", &[FIXED]))?;
    let task = bench.load()?;
    assert!(task.open_findings(&pr()).is_empty());
    let last = task.verdicts_of(&pr(), Voice::review("local_dev-8"), &"developer".into());
    assert!(
        last.iter().all(|verdict| verdict.lifts.is_empty()),
        "{last:?}"
    );
    Ok(())
}

/// Break: let who read only what changed since their last verdict judge what another found after it.
#[test]
fn a_review_of_what_changed_since_judges_nothing_that_came_after_the_last_one() -> Outcome
{
    let bench = Bench::seated(&["developer"])?;
    bench.hire("local_dev-8", "dev-8", "developer", CLAUDE)?;
    bench.gave("dev-8", &Doc::of("approve", &[]))?;
    bench.folder.clock().set(NEWER.parse::<At>()?.into());
    bench.gave_at(BETWEEN, "peer", &Doc::of("approve", &[SMALL]))?;
    let since = Doc {
        read: "since",
        ..Doc::of("approve", &[])
    };
    let refused =
        bench.refused("dev-8", &since.lifting_of(NEWER, "dry-peer", &[FIXED]))?;
    assert!(
        refused.contains("reads the change since your last verdict alone"),
        "{refused}"
    );
    Ok(())
}
