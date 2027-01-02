//! What keeps a merge line from merging by itself: a complete one is kept by nothing, and each reason alone keeps it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    sync::atomic::Ordering,
};

use co_core::{
    At,
    Conclusion,
    Decision,
    MergesWithoutOwner,
    PrOutside,
    PrRow,
    PrState,
    PrTagged,
    PullRequestRef,
    Refusal,
    Verdict,
    Whole as _,
    company::PROGRAM_REPOSITORY,
};
use co_fixtures::{
    cost::{
        Cost,
        FEW,
        HoldsCosts as _,
        MANY,
        line as cost_line,
    },
    github::{
        FakeGitHub,
        OWNER_LOGIN,
        TRUNK,
        app,
    },
    pr,
    settings::{
        COMPANY_TABLE,
        with,
    },
    tasks::{
        HEAD,
        REPO,
        URL,
        commit_id,
        linked,
        pull,
        verdict_of,
    },
};
use co_github::{
    Act,
    BranchChecks,
    Carry,
    CheckStands,
    Ci,
    Committed,
    Cut,
    HeadCheck,
    JobAttempt,
    LastCheck,
    Lent,
    Login,
    MainRow,
    MergeStatus,
    Note,
    Outcome as CheckOutcome,
    ReviewDecision,
    ReviewState,
    RollupState,
    RunEvent,
    RunStatus,
    Touched,
    WorkflowRun,
};
use co_lints::Gap;
use co_messages::{
    messages::record::{
        ByItself,
        MergeLine,
    },
    msg::self_merge::Standing,
};
use co_review::{
    ahead::Ahead,
    by_itself::{
        Found,
        Hand,
        Judging,
        Leaves,
        MergeLines,
    },
    merge::Files,
};
use co_store::{
    Comes,
    Does,
    Lack,
    Mover,
    raised::Answer,
    roster::Change,
};

use crate::{
    answers::{
        Case,
        Changed,
        Entry,
    },
    fixture::{
        Checks,
        Desk,
        LATER,
        Outcome,
        RUN,
        Told,
        approve,
    },
    merge::{
        Down,
        Joining as _,
        github,
        review,
    },
    pointed::AS_ASKED,
};

/// When the head was made, and a moment on each side of it.
/// The line a passed check of the merge's files tells.
const PASSES: &str = "`co settings check` passes at the merge with main 0123abc";
const MADE: &str = "2026-12-17T09:00:00+00:00";
const BEFORE: &str = "2026-12-17T08:00:00+00:00";
const SINCE: &str = "2026-12-17T09:30:00+00:00";
/// The commit under the head.
const OLDER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const SECOND: &str = pr!(10);
const THIRD: &str = pr!(11);

/// The last lines on each request, by its link.
struct Lines(BTreeMap<String, Vec<MergeLine>>);

impl MergeLines for Lines {
    fn last(&self, pr: &PullRequestRef) -> Result<Vec<MergeLine>, Refusal> {
        Ok(self.0.get(&pr.to_string()).cloned().unwrap_or_default())
    }
}

/// The developer's line on `url` that it may merge by itself after `after`.
fn line(url: &str, after: &[&str]) -> Outcome<MergeLine> {
    Ok(MergeLine {
        id: "M-200000".parse()?,
        by: "local_developer".to_owned(),
        pr: url.parse()?,
        sha: HEAD.to_owned(),
        tested_on: None,
        unnamed: None,
        by_itself: Some(ByItself {
            after: after
                .iter()
                .map(|other| other.parse())
                .collect::<Result<_, _>>()?,
        }),
        what: None,
    })
}

/// The commit of an account that the settings list keeps a merge from going by itself, and so does its comment.
/// Breaks: take either for the company's.
#[test]
fn a_listed_account_s_commit_and_its_comment_each_wait_for_a_person() {
    with(
        COMPANY_TABLE,
        "[company]\nlogins = [\"bo\"]\n",
        "by_itself::the_child_that_lists_bo",
    );
}

/// The child that the case above runs with settings that list `bo`.
#[test]
#[ignore = "the child that a company with another account runs"]
fn the_child_that_lists_bo() -> Outcome {
    let waits = |request: Complete, why: &str| -> Outcome {
        let leaves = request.leaves()?;
        assert!(leaves.iter().any(|told| told.contains(why)), "{leaves:?}");
        assert_eq!(leaves.len(), 1, "{leaves:?}");
        Ok(())
    };
    let mut committed = Complete::open()?;
    committed.touched()?.commits[0].by = Some(Login::from("bo"));
    waits(committed, "by bo")?;
    let mut noted = Complete::open()?;
    let note = comment("bo", true, BEFORE, None)?;
    noted.touched()?.notes.push(note);
    waits(noted, "bo wrote on it: ")?;
    Ok(())
}

/// A commit by `login`.
fn commit(sha: &str, at: &str, login: Option<Login>) -> Outcome<Committed> {
    Ok(Committed {
        sha: sha.parse()?,
        at: at.parse()?,
        by: login,
    })
}

/// A comment of `login`, one of the repository's people or not, written at `at` and edited at `edited`.
fn comment(login: &str, member: bool, at: &str, edited: Option<&str>) -> Outcome<Note> {
    Ok(Note {
        author: Login::from(login),
        at: at.parse()?,
        edited: edited.map(str::parse).transpose()?,
        url: format!("{URL}#issuecomment-1"),
        bot: false,
        says: true,
        agent: false,
        member,
        commit: false,
        text: "Wait for me".to_owned(),
    })
}

/// A request that merges by itself, its line and what stands against it.
struct Complete {
    pr: &'static str,
    desk: Desk,
    github: FakeGitHub,
    lines: Lines,
    mains: Vec<MainRow>,
    files: Checks,
    /// Whether the daemon opened it.
    own: bool,
    /// What was read of it before.
    ahead: Ahead,
}

impl Complete {
    /// The check that the branch's rules require still runs.
    fn runs_its_checks(&mut self) -> Outcome {
        let ci = self.github.ci.get_mut(URL).ok_or("PR 9's checks")?;
        ci.state = Some(RollupState::Pending);
        ci.passed.clear();
        ci.running = ci.required.clone();
        Ok(())
    }

    fn open() -> Outcome<Complete> {
        let mut github = github();
        github.ci.get_mut(URL).ok_or("PR 9's checks")?.required =
            vec!["tests".to_owned()];
        let touched = Touched {
            commits: vec![
                commit(OLDER, BEFORE, Some(Login::from(OWNER_LOGIN)))?,
                commit(HEAD, MADE, Some(app()))?,
            ],
            notes: Vec::new(),
        };
        github.touched.insert(URL.to_owned(), touched);
        // It forked off before the commit that the runs of the default branch tested.
        github
            .lacks
            .insert([REPO, OLDER, HEAD].map(str::to_owned).into());
        let mains = MainRow::read(&format!(
            "[[main]]\nrepo = {REPO:?}\nrepair = \"30m\"\n\
             workflows = {{ \"ci.yml\" = \"ci\", \"macos.yml\" = \"macos\" }}\n"
        ))?;
        let mut request = Complete {
            pr: URL,
            desk: Complete::on(Desk::open()?.approved(URL)?)?,
            github,
            lines: Lines(BTreeMap::from([(URL.to_owned(), vec![line(URL, &[])?])])),
            mains,
            files: Checks::telling(Ok(Files::Clean(PASSES.to_owned()))),
            own: false,
            ahead: Ahead::default(),
        };
        for workflow in ["ci.yml", "macos.yml"] {
            request.pushes(workflow, vec![pushed(1, workflow, Conclusion::Success)?]);
        }
        Ok(request)
    }

    /// `desk`, where requests of the company's repo may merge by themselves.
    fn on(desk: Desk) -> Outcome<Desk> {
        Complete::on_with(desk, "")
    }

    /// One whose repository has no check on GitHub: the settings check, which tells `tells`, is its only one.
    fn unchecked(tells: Result<Files, String>) -> Outcome<Complete> {
        let mut request = Complete::open()?;
        request.desk = Desk::open()?
            .approved(URL)?
            .with_merge_table(&Complete::table("settings_check = true", ""))?;
        let ci = request.ci()?;
        ci.required.clear();
        ci.state = None;
        request.mains.clear();
        request.files = Checks::telling(tells);
        Ok(request)
    }

    /// Has the check `name` pass at its head.
    fn passes(&mut self, name: &str) -> Outcome {
        self.ci()?.checks.push(HeadCheck {
            name: name.to_owned(),
            stands: CheckStands::Ended {
                outcome: Some(CheckOutcome::Passed),
                started: None,
                ended: None,
            },
        });
        Ok(())
    }

    /// How its checks stand.
    fn ci(&mut self) -> Outcome<&mut Ci> {
        Ok(self.github.ci.get_mut(URL).ok_or("PR 9's checks")?)
    }

    /// `desk`, where requests of the company's repo may merge by themselves, with `more` rows of the merge gate.
    fn on_with(desk: Desk, more: &str) -> Outcome<Desk> {
        desk.with_merge_table(&Complete::table("", more))
    }

    /// The table under which requests of the company's repo merge by themselves, with one `line` more, and `more` rows
    /// after it.
    fn table(line: &str, more: &str) -> String {
        format!(
            "[gate.merge.self]\nrepos = [{REPO:?}]\nby_hand = [\"security\"]\nby_hand_paths = [\"**/Cargo.lock\"]\n{line}\n\
             [[gate.merge.self.after_merge]]\nrepo = {REPO:?}\njobs = [\"The page\"]\npaths = [\"web/**\"]\n{more}"
        )
    }

    /// Has it change `path` alone.
    fn changes(&mut self, path: &str) {
        self.github
            .files
            .insert(URL.to_owned(), vec![path.to_owned()]);
    }

    /// Has `runs` be the last of `workflow` on the default branch.
    fn pushes(&mut self, workflow: &str, runs: Vec<WorkflowRun>) {
        let asked = [REPO, workflow, "push", TRUNK].map(str::to_owned);
        let kept = self.github.workflow_runs.get_mut().whole();
        kept.insert(asked, runs);
    }

    /// Has `jobs` be those of the run `run`.
    fn runs_jobs(&mut self, run: u64, jobs: Vec<JobAttempt>) {
        self.github.attempts.insert((REPO.to_owned(), run), jobs);
    }

    /// Its line.
    fn line(&mut self) -> Outcome<&mut MergeLine> {
        let lines = self.lines.0.get_mut(URL).ok_or("PR 9's lines")?;
        Ok(lines.last_mut().ok_or("PR 9's line")?)
    }

    fn touched(&mut self) -> Outcome<&mut Touched> {
        Ok(self.github.touched.get_mut(URL).ok_or("who touched PR 9")?)
    }

    /// The owner stops all work.
    fn stop_all_work(&mut self) -> Outcome {
        self.desk.staff(Change::Held {
            at: SINCE.parse()?,
            entry: "P-1".to_owned(),
            words: "stop".to_owned(),
            except: Default::default(),
        })
    }

    /// The team lead asks for changes at its head.
    fn ask_changes(&mut self) -> Outcome {
        let changes = Verdict {
            sha: Some(commit_id(HEAD)),
            ..verdict_of("team-lead", Decision::Changes)
        };
        self.desk.write_as("team-lead", changes)
    }

    /// A member holds it.
    fn hold(&mut self) -> Outcome {
        self.desk.holds.0.replace(Some(vec![Told::hold()?]));
        Ok(())
    }

    /// What tells of it besides GitHub and the store.
    fn judging(&self) -> Judging<'_, Lines, Checks> {
        Judging {
            lines: &self.lines,
            mains: &self.mains,
            files: &self.files,
            ahead: &self.ahead,
            own: self.own,
        }
    }

    /// What keeps it from merging by itself, each in words.
    fn found(&self) -> Outcome<Found> {
        let mut co = self.desk.co("manager");
        Ok(co.by_itself(&self.github, &self.judging(), &self.pr.parse()?)?)
    }

    fn leaves(&self) -> Outcome<Vec<String>> {
        Ok(Complete::told(&self.found()?))
    }

    /// What `co self-merge try` finds.
    fn tried(&self) -> Outcome<Found> {
        let mut co = self.desk.co("manager");
        Ok(co.tried(&self.github, &self.judging(), &self.pr.parse()?)?)
    }

    fn told(found: &Found) -> Vec<String> {
        found.leaves.iter().map(Leaves::to_string).collect()
    }
}

/// The judgement of `size` lines at once, as a turn of the duty makes it, and what it asks for. Each is found as it is
/// where it is read alone.
fn judged_at_once(size: usize) -> Outcome<Cost> {
    let mut request = Complete::open()?;
    let mut prs = Vec::new();
    for number in 100..100 + size {
        let url = format!("https://github.com/{REPO}/pull/{number}");
        request.desk.write_as("developer", linked(&url))?;
        request.lines.0.insert(url.clone(), vec![line(&url, &[])?]);
        request.github.stands_as(URL, &url);
        prs.push(pull(&url));
    }
    let mut co = request.desk.co("manager");
    let (found, cost) = Cost::of(&request.github, || -> Outcome<Vec<Found>> {
        let ahead = co.ahead(&request.github, &prs);
        let by = Judging {
            ahead: &ahead,
            ..request.judging()
        };
        let found = prs.iter().map(|pr| co.by_itself(&request.github, &by, pr));
        Ok(found.collect::<Result<_, _>>()?)
    });
    let first = pr!(100);
    let alone = Complete::told(&co.by_itself(
        &request.github,
        &request.judging(),
        &pull(first),
    )?);
    for (found, pr) in found?.iter().zip(&prs) {
        let own: Vec<String> = alone
            .iter()
            .map(|why| why.replace(first, &pr.to_string()))
            .collect();
        assert_eq!(Complete::told(found), own);
    }
    Ok(cost)
}

/// The duty judges a line once and then none again until something tells of it: `co_watch`'s tests hold that.
///
/// Break: ask how each request stands by a call of its own, or how the default branch does.
#[test]
fn the_lines_of_a_turn_are_judged_by_one_question_for_all() -> Outcome {
    let (few, many) = (judged_at_once(FEW)?, judged_at_once(MANY)?);
    cost_line("selfmerge").holds_first_costs(&few, &many);
    Ok(())
}

/// A push falls between the two answers. Break: judge by the checks of one head and the rest of another.
#[test]
fn a_request_that_moved_while_it_was_read_ahead_is_read_again() -> Outcome {
    let mut request = Complete::open()?;
    request.github.looked_heads = vec![OLDER.parse()?, HEAD.parse()?];
    request.ahead = request
        .desk
        .co("manager")
        .ahead(&request.github, &[URL.parse()?]);
    assert_eq!(request.leaves()?, Vec::<String>::new());
    Ok(())
}

/// The limit of another account is used up. Break: let what one account leaves unread throw away the other's answers.
#[test]
fn a_request_read_ahead_beside_a_paused_accounts_one_is_not_read_again() -> Outcome {
    let mut request = Complete::open()?;
    request.github.paused.insert("elsewhere".to_owned());
    let paused = "https://github.com/elsewhere/tools/pull/3";
    request.github.stands_as(URL, paused);
    request.ahead = request
        .desk
        .co("manager")
        .ahead(&request.github, &[pull(paused), pull(URL)]);
    let asked = request.github.looks_asked.load(Ordering::Relaxed);
    assert_eq!(request.leaves()?, Vec::<String>::new());
    assert_eq!(request.github.looks_asked.load(Ordering::Relaxed), asked);
    Ok(())
}

/// A change to a complete request.
type Edit = fn(&mut Complete) -> Outcome;

/// Breaks: leave the moment out, or tell the first verdict's.
#[test]
fn a_complete_request_tells_when_its_last_verdict_was_given() -> Outcome {
    let mut request = Complete::open()?;
    let judged = |request: &Complete| -> Outcome<Option<At>> {
        Ok(request.found()?.merge.ok_or("it is not complete")?.judged)
    };
    let later: At = LATER.parse()?;
    assert!(judged(&request)?.is_some_and(|at| at < later));
    request.desk = request.desk.later();
    let again = Verdict {
        sha: Some(commit_id(HEAD)),
        ..verdict_of("team-lead", Decision::Approve)
    };
    request.desk.write_as("team-lead", again)?;
    assert_eq!(judged(&request)?, Some(later));
    Ok(())
}

/// Break: count no earlier approval in place of the refusal, and the request waits for reviews that were given.
#[test]
fn a_merge_by_itself_without_the_daemon_is_refused_with_what_is_not_known() -> Outcome {
    let request = Complete::open()?;
    let mut co = request.desk.co("manager");
    co.carry = Box::new(Lent::new(&Down, Carry::monotonic()).anew());
    let tried = co.tried(&request.github, &request.judging(), &request.pr.parse()?);
    let why = tried.expect_err("no answer came").to_string();
    assert!(why.contains(&Down::unknown()), "{why}");
    Ok(())
}

/// Breaks: tell the managers of a line whose review is missing or asks for changes, or whose head moved on; or keep quiet
/// of what a person has to clear once the reviews are in.
#[test]
fn a_line_sent_before_its_reviews_waits_in_silence() -> Outcome {
    let missing: Edit = |request| {
        request.desk = Complete::on(Desk::open()?)?;
        request.changes("Cargo.lock");
        Ok(())
    };
    let moved: Edit = |request| {
        request.line()?.sha = OLDER.to_owned();
        Ok(())
    };
    for early in [missing, |request| request.ask_changes(), moved] {
        let mut request = Complete::open()?;
        early(&mut request)?;
        assert_eq!(
            request.found()?.standing(),
            Standing::Waits,
            "{:?}",
            request.leaves()?
        );
    }
    let mut by_hand = Complete::open()?;
    by_hand.changes("Cargo.lock");
    assert!(matches!(by_hand.found()?.standing(), Standing::Left { .. }));
    Ok(())
}

/// Breaks: count a line that merges by itself as one for a person; put a line whose checks still run among the ready;
/// leave out of a ready line why a person merges it; keep a line from the ready ones for a branch nobody watches or for a
/// red one whose row lets a merge by hand through; count red as a person's where its row stops merges; or count a
/// missing review or an unnamed test run as a person's.
#[test]
fn a_line_left_to_a_person_is_ready_or_names_what_is_missing_first() -> Outcome {
    let by_hand =
        |request: &Complete| request.found().map(|found| found.by_hand(&request.mains));
    assert_eq!(by_hand(&Complete::open()?)?, None, "it merges by itself");
    let mut unworded = Complete::open()?;
    unworded.line()?.by_itself = None;
    let unsaid = "its author's last merge line does not carry `--by-itself`".to_owned();
    assert_eq!(by_hand(&unworded)?, Some(Hand::Ready(vec![unsaid])));
    let mut locked = Complete::open()?;
    locked.changes("Cargo.lock");
    let Some(Hand::Ready(why)) = by_hand(&locked)? else {
        return Err("a change of Cargo.lock is not left to a person".into());
    };
    assert!(
        matches!(&why[..], [one] if one.contains("Cargo.lock")),
        "{why:?}"
    );
    let mut unwatched = Complete::open()?;
    unwatched.mains.clear();
    unwatched.ci()?.base = TRUNK.to_owned();
    let unwatched_why =
        format!("no check that is required on {TRUNK} has a result on its last commits");
    assert_eq!(by_hand(&unwatched)?, Some(Hand::Ready(vec![unwatched_why])));
    let mut red_trunk = Complete::open()?;
    red_trunk.pushes(
        "macos.yml",
        vec![pushed(7, "macos.yml", Conclusion::Failure)?],
    );
    red_trunk.runs_jobs(7, vec![job("Tests on macOS", true, Conclusion::Failure)]);
    assert_eq!(
        by_hand(&red_trunk)?,
        Some(Hand::Ready(red("Tests on macOS", 7).to_vec()))
    );
    red_trunk.mains[0].stops_merges = true;
    assert_eq!(by_hand(&red_trunk)?, None, "a run clears it, no person");
    red_trunk.line()?.by_itself = None;
    let [red_why] = red("Tests on macOS", 7);
    let missing = Some(Hand::Missing(format!(
        "{red_why} (a commit there that passes it clears it; a request that holds that commit and passes the same check merges, \
         but where runs.toml sets `stops_merges`)"
    )));
    assert_eq!(by_hand(&red_trunk)?, missing);
    let mut unreviewed = Complete::open()?;
    unreviewed.desk = Complete::on(Desk::open()?)?;
    unreviewed.line()?.by_itself = None;
    let hand = by_hand(&unreviewed)?;
    assert!(matches!(hand, Some(Hand::Missing(_))), "{hand:?}");
    let mut unnamed = Complete::open()?;
    let tested = format!(
        "[[gate.merge.tested]]\nrepo = {REPO:?}\nglobs = [\"web/**\"]\nrun = \"cargo test -p page\"\n"
    );
    unnamed.desk = Complete::on_with(Desk::open()?.approved(URL)?, &tested)?;
    unnamed.changes("web/page.rs");
    unnamed.line()?.by_itself = None;
    let hand = by_hand(&unnamed)?;
    assert!(matches!(hand, Some(Hand::Missing(_))), "{hand:?}");
    unworded.runs_its_checks()?;
    assert_eq!(
        by_hand(&unworded)?,
        Some(Hand::Missing("its checks still run (it passes)".to_owned()))
    );
    Ok(())
}

/// Breaks, each in turn: have the owner merge what the auditor may still leave to the company; or ask the auditor again who
/// approved without the word.
#[test]
fn a_merge_waits_for_the_auditors_word_before_it_is_the_owners() -> Outcome {
    let waits_for = |audited: bool| -> Outcome<(bool, bool)> {
        let mut request = Complete::open()?;
        request.changes(".github/workflows/ci.yaml");
        if audited {
            let audit = approve(URL, "security-auditor", &["security-auditor"]);
            request.desk.write_as("security-auditor", audit)?;
        }
        let lacks = request.tried()?.lacks;
        let of = |mover: &Mover| lacks.iter().any(|lack| lack.mover == *mover);
        let auditor = Mover::Reviewers(vec![vec!["security-auditor".to_owned()]]);
        let approve = |lack: &&Lack| lack.approve;
        assert_eq!(
            lacks.iter().filter(approve).count(),
            usize::from(!audited),
            "{lacks:?}"
        );
        Ok((of(&auditor), of(&Mover::Owner)))
    };
    assert_eq!(waits_for(false)?, (true, false));
    assert_eq!(waits_for(true)?, (false, true));
    Ok(())
}

/// Break: say of the approve that a request from outside lacks, while nobody judged it, no more than of an answer that waits.
#[test]
fn a_request_from_outside_without_a_verdict_lacks_an_approve_of_any_reviewer() -> Outcome
{
    let mut request = Complete::open()?;
    request.desk = Complete::on(Desk::open()?)?;
    let outside = PrOutside {
        url: pull(URL),
        author: "grace".to_owned(),
    };
    request.desk.write_as("developer", outside)?;
    let lacks = request.tried()?.lacks;
    let approves: Vec<&Mover> = lacks
        .iter()
        .filter(|lack| lack.approve)
        .map(|lack| &lack.mover)
        .collect();
    assert_eq!(approves, [&Mover::Reviewers(Vec::new())], "{lacks:?}");
    Ok(())
}

/// Break: count a merge that the owner decided as one that waits for them, and the managers' list of merges lacks it.
#[test]
fn a_merge_that_the_owner_decided_is_handed_to_a_manager_with_the_decision() -> Outcome {
    let mut request = Complete::open()?;
    request.desk = Complete::on(Desk::asking()?)?;
    let hand = |request: &Complete| -> Outcome<Option<Hand>> {
        Ok(request.found()?.by_hand(&request.mains))
    };
    assert_eq!(hand(&request)?, None, "the owner merges it");
    let id = request.desk.decides(&format!("{URL} may merge"))?;
    request.desk.names(id)?;
    let why = vec![format!("it merges by the owner's decision {id}")];
    assert_eq!(hand(&request)?, Some(Hand::Decided(id, why)));
    Ok(())
}

/// A block that GitHub tells though each required check passed keeps no request, and one with a check that runs
/// waits. Break: count the block beside the checks that deny it.
#[test]
fn a_block_that_the_checks_deny_keeps_no_request_from_merging_by_itself() -> Outcome {
    let mut request = Complete::open()?;
    let merge = request
        .github
        .merge_state
        .get_mut(URL)
        .ok_or("PR 9's merge state")?;
    merge.status = MergeStatus::Blocked;
    merge.decision = Some(ReviewDecision::Approved);
    assert_eq!(request.leaves()?, Vec::<String>::new());
    request.runs_its_checks()?;
    let leaves = request.leaves()?.join("\n");
    assert!(
        leaves.contains("does not merge: a required check"),
        "{leaves}"
    );
    Ok(())
}

/// Without a line each reason that is not of the line is told too, and nothing merges. Break: leave out any one reason,
/// and its request merges by itself; or end `Company::tried` at the missing line.
#[test]
fn each_reason_alone_keeps_a_complete_request_from_merging_by_itself() -> Outcome {
    assert_eq!(Complete::open()?.leaves()?, Vec::<String>::new());
    let cases: &[(&str, Mover, Edit)] = &[
        ("does not carry `--by-itself`", Mover::Merger, |request| {
            request.line()?.by_itself = None;
            Ok(())
        }),
        (
            "has no merge line open",
            Mover::Author(Does::HandIn),
            |request| {
                request.line()?.by = "local_manager".to_owned();
                Ok(())
            },
        ),
        (
            "names no full commit: aaaa",
            Mover::Author(Does::HandIn),
            |request| {
                request.line()?.sha = "aaaa".to_owned();
                Ok(())
            },
        ),
        (
            "read what changed first",
            Mover::Author(Does::HandIn),
            |request| {
                request.line()?.sha = OLDER.to_owned();
                Ok(())
            },
        ),
    ];
    let others: &[(&str, Mover, Edit)] = &[
        (
            "build/runs.toml: unknown field `later`",
            Mover::Author(Does::Mend),
            |request| {
                let fault = "build/runs.toml: unknown field `later`".to_owned();
                request.files = Checks::telling(Ok(Files::Faulty(fault)));
                Ok(())
            },
        ),
        (
            "all work is held by",
            Mover::Nobody(Comes::Lift),
            Complete::stop_all_work,
        ),
        ("a joint request", Mover::Merger, |request| {
            request.github.joins(URL, &[SECOND])
        }),
        ("is a draft", Mover::Author(Does::Finish), |request| {
            request.github.ci.get_mut(URL).ok_or("PR 9's checks")?.draft = true;
            Ok(())
        }),
        (
            "working out whether it merges",
            Mover::Nobody(Comes::GitHub),
            |request| {
                let merge = request
                    .github
                    .merge_state
                    .get_mut(URL)
                    .ok_or("PR 9's merge state")?;
                merge.status = MergeStatus::Unknown;
                Ok(())
            },
        ),
        (
            "not the repo's default branch",
            Mover::Author(Does::Clear),
            |request| {
                let merge = request
                    .github
                    .merge_state
                    .get_mut(URL)
                    .ok_or("PR 9's merge state")?;
                merge.base = "next".to_owned();
                Ok(())
            },
        ),
        (
            "its base",
            Mover::Nobody(Comes::Other(SECOND.parse()?)),
            |request| {
                let merge = request
                    .github
                    .merge_state
                    .get_mut(URL)
                    .ok_or("PR 9's merge state")?;
                merge.stacked_on = Some(SECOND.parse()?);
                Ok(())
            },
        ),
        ("allows no squash", Mover::Merger, |request| {
            let merge = request
                .github
                .merge_state
                .get_mut(URL)
                .ok_or("PR 9's merge state")?;
            merge.methods.squash = false;
            Ok(())
        }),
        (
            "checks still running",
            Mover::Nobody(Comes::Checks),
            |request| request.runs_its_checks(),
        ),
        (
            "these checks failed: tests",
            Mover::Author(Does::Mend),
            |request| {
                let ci = request.github.ci.get_mut(URL).ok_or("PR 9's checks")?;
                ci.state = Some(RollupState::Failure);
                ci.passed.clear();
                ci.failing = ci.required.clone();
                Ok(())
            },
        ),
        ("no check is required", Mover::Merger, |request| {
            request
                .github
                .ci
                .get_mut(URL)
                .ok_or("PR 9's checks")?
                .required
                .clear();
            Ok(())
        }),
        ("none ran at its head", Mover::Merger, |request| {
            request.github.ci.get_mut(URL).ok_or("PR 9's checks")?.state = None;
            Ok(())
        }),
        (
            "asking for changes",
            Mover::Author(Does::Answer),
            Complete::ask_changes,
        ),
        ("drops the old column", Mover::Holder, Complete::hold),
        ("a fork", Mover::Merger, |request| {
            request.github.ci.get_mut(URL).ok_or("PR 9's checks")?.cross = true;
            Ok(())
        }),
        ("is by bo", Mover::Merger, |request| {
            request.touched()?.commits[0].by = Some(Login::from("bo"));
            Ok(())
        }),
        ("is by no account GitHub knows", Mover::Merger, |request| {
            request.touched()?.commits[0].by = None;
            Ok(())
        }),
        (
            "does not list aaaa",
            Mover::Author(Does::Clear),
            |request| {
                request.touched()?.commits.pop();
                Ok(())
            },
        ),
        ("bo wrote on it: ", Mover::Merger, |request| {
            let note = comment("bo", true, BEFORE, None)?;
            request.touched()?.notes.push(note);
            Ok(())
        }),
        ("eve wrote on it since its head", Mover::Merger, |request| {
            let note = comment("eve", false, SINCE, None)?;
            request.touched()?.notes.push(note);
            Ok(())
        }),
        ("eve wrote on it since its head", Mover::Merger, |request| {
            let note = comment("eve", false, BEFORE, Some(SINCE))?;
            request.touched()?.notes.push(note);
            Ok(())
        }),
        ("is one of by_hand_paths", Mover::Manager, |request| {
            request.changes("Cargo.lock");
            Ok(())
        }),
        ("(build/approvals.toml): ", Mover::Owner, |request| {
            request.changes(".github/workflows/ci.yaml");
            let audit = approve(URL, "security-auditor", &["security-auditor"]);
            request.desk.write_as("security-auditor", audit)
        }),
        (RUN, Mover::Author(Does::HandIn), |request| {
            request.changes("build/checks.toml");
            Ok(())
        }),
        ("has no approval", Mover::Author(Does::Review), |request| {
            request.desk = Complete::on(Desk::open()?)?;
            Ok(())
        }),
        (
            "about each merge (co task merges)",
            Mover::Owner,
            |request| {
                let asks = MergesWithoutOwner {
                    on: false,
                    decision: None,
                    word: None,
                };
                request.desk.write_as("manager", asks)
            },
        ),
        ("tagged security", Mover::Merger, |request| {
            let tag = PrTagged {
                url: pull(URL).into(),
                importance: "security".to_owned(),
                groups: Vec::new(),
                holds: co_core::ScopePlaces::default(),
                without: Vec::new(),
            };
            request.desk.write_as("team-lead", tag)
        }),
    ];
    assert_eq!(
        Complete::open()?.found()?.mover(),
        Mover::Nobody(Comes::Merge)
    );
    for (why, mover, change) in cases.iter().chain(others) {
        let mut request = Complete::open()?;
        change(&mut request)?;
        let leaves = request.leaves()?;
        let tried = request.tried()?;
        assert!(
            leaves.iter().any(|told| told.contains(why)),
            "{why}: {leaves:?}"
        );
        assert_eq!(&tried.mover(), mover, "{why}: {leaves:?}");
        assert_eq!(Complete::told(&tried), leaves);
    }
    let missing = "its author has no merge line open on it";
    for (why, _, change) in others {
        let mut request = Complete::open()?;
        change(&mut request)?;
        request.lines = Lines(BTreeMap::new());
        assert_eq!(request.leaves()?.len(), 1, "{why}");
        let tried = request.tried()?;
        assert!(tried.merge.is_none(), "{why}");
        let told = Complete::told(&tried);
        assert!(
            told.iter().any(|told| told.contains(why)),
            "{why}: {told:?}"
        );
        assert_eq!(told[0], missing, "{why}");
    }
    let mut bare = Complete::open()?;
    bare.lines = Lines(BTreeMap::new());
    assert_eq!(Complete::told(&bare.tried()?), [missing]);
    let mut unlinked = Complete::open()?;
    unlinked.pr = SECOND;
    assert_eq!(unlinked.leaves()?, ["no task links it"]);
    let mut old = Complete::open()?;
    let note = comment("eve", false, BEFORE, None)?;
    old.touched()?.notes.push(note);
    assert_eq!(
        old.leaves()?,
        Vec::<String>::new(),
        "a stranger's word from before the head"
    );
    Ok(())
}

/// The run `id` of `workflow` that a push to the default branch started, which ended as `conclusion`.
pub(crate) fn pushed(
    id: u64,
    workflow: &str,
    conclusion: Conclusion,
) -> Outcome<WorkflowRun> {
    Ok(WorkflowRun {
        id,
        workflow: workflow.to_owned(),
        event: RunEvent::Other,
        head: OLDER.parse()?,
        head_repo: REPO.to_owned(),
        url: format!("https://github.com/{REPO}/actions/runs/{id}"),
        started: BEFORE.parse()?,
        changed: MADE.parse()?,
        conclusion: Some(conclusion),
        attempt: 1,
    })
}

/// How the job `name` of a run ended, on a `machine` or without one.
pub(crate) fn job(name: &str, machine: bool, conclusion: Conclusion) -> JobAttempt {
    JobAttempt {
        id: 1,
        name: name.to_owned(),
        attempt: 1,
        machine,
        status: RunStatus::Completed,
        conclusion: Some(conclusion),
        started: None,
        ended: None,
    }
}

/// That the job `job` keeps a request, as it failed in the run `run`.
fn red(job: &str, run: u32) -> [String; 1] {
    [format!(
        "{TRUNK} is red: the job \"{job}\" failed at {OLDER}, https://github.com/{REPO}/actions/runs/{run}"
    )]
}

/// Whose merge a request is and what keeps it from merging by itself come from one list of its files, read anew at the
/// next look. Break: let the ruling ask GitHub for a list of its own.
#[test]
fn a_look_reads_the_files_of_a_request_once() -> Outcome {
    let request = Complete::open()?;
    for looks in 1..=2 {
        assert_eq!(request.leaves()?, Vec::<String>::new());
        assert_eq!(request.github.file_reads.load(Ordering::Relaxed), looks);
    }
    Ok(())
}

/// Breaks: read the newest run alone, and one that was dropped hides the red one under it; read past a pass, and a
/// repaired branch stays red; count a run no machine took, and GitHub's trouble stops every merge.
#[test]
fn a_red_default_branch_keeps_every_request_until_the_same_workflow_passes() -> Outcome {
    let failed = || vec![job("Tests on macOS", true, Conclusion::Failure)];
    let given_up = || {
        vec![
            job("Tests on macOS", false, Conclusion::Cancelled),
            job("macos", true, Conclusion::Failure),
        ]
    };
    let told = |runs: Vec<WorkflowRun>,
                jobs: Vec<(u64, Vec<JobAttempt>)>|
     -> Outcome<Vec<String>> {
        let mut request = Complete::open()?;
        request.pushes("macos.yml", runs);
        for (run, jobs) in jobs {
            request.runs_jobs(run, jobs);
        }
        request.leaves()
    };
    let run = |id, conclusion| pushed(id, "macos.yml", conclusion);

    let newest = vec![run(7, Conclusion::Failure)?];
    assert_eq!(told(newest, vec![(7, failed())])?, red("Tests on macOS", 7));
    let dropped = vec![run(9, Conclusion::Cancelled)?, run(7, Conclusion::Failure)?];
    assert_eq!(
        told(dropped, vec![(7, failed())])?,
        red("Tests on macOS", 7)
    );
    let repaired = vec![run(8, Conclusion::Success)?, run(7, Conclusion::Failure)?];
    assert_eq!(told(repaired, vec![(7, failed())])?, Vec::<String>::new());
    let unserved = vec![run(8, Conclusion::Failure)?, run(7, Conclusion::Success)?];
    assert_eq!(told(unserved, vec![(8, given_up())])?, Vec::<String>::new());
    Ok(())
}

/// A request that mends the default branch holds its red commit, and the check that is red there passed on top of it. Breaks:
/// let one through that forked off before; take a check that runs after a merge alone for one that passed; let it through
/// while that check runs; let a mend of one workflow through while another is red; let it through where the commits don't read;
/// or let it through where nothing merges onto a red branch but a named mend.
#[test]
fn a_request_that_passed_on_top_of_the_red_commit_does_not_wait_for_the_branch() -> Outcome
{
    let request = |workflow: &str, holds: bool| -> Outcome<Complete> {
        let mut request = Complete::open()?;
        request.passes("ci")?;
        // GitHub counts a skipped check as passed.
        request.ci()?.passed.push("macos".to_owned());
        request.pushes(workflow, vec![pushed(7, workflow, Conclusion::Failure)?]);
        request.runs_jobs(7, vec![job("Lints", true, Conclusion::Failure)]);
        if holds {
            let github = &mut request.github;
            github.holds.append(&mut github.lacks);
        }
        Ok(request)
    };
    assert_eq!(request("ci.yml", true)?.leaves()?, Vec::<String>::new());
    assert_eq!(request("ci.yml", false)?.leaves()?, red("Lints", 7));
    assert_eq!(request("macos.yml", true)?.leaves()?, red("Lints", 7));

    let mut running = request("ci.yml", true)?;
    running.runs_its_checks()?;
    running.ci()?.checks.clear();
    let [waits] = red("Lints", 7);
    assert!(running.leaves()?.contains(&waits));

    let mut beside = request("ci.yml", true)?;
    beside.pushes(
        "macos.yml",
        vec![pushed(8, "macos.yml", Conclusion::Failure)?],
    );
    beside.runs_jobs(8, vec![job("Tests on macOS", true, Conclusion::Failure)]);
    assert_eq!(beside.leaves()?, red("Tests on macOS", 8));

    let mut unread = request("ci.yml", false)?;
    unread.github.lacks.clear();
    assert!(unread.leaves().is_err());

    let mut strict = request("ci.yml", true)?;
    strict.mains[0].stops_merges = true;
    assert_eq!(strict.leaves()?, red("Lints", 7));
    Ok(())
}

/// A branch without a row goes by the checks that it requires, and a request gets past a red one in the same way. Break: ask
/// for the commit in the one way alone.
#[test]
fn a_request_that_passed_the_red_required_check_does_not_wait_for_the_branch() -> Outcome
{
    let leaves = |holds: bool| -> Outcome<Vec<String>> {
        let mut request = Complete::open()?;
        request.mains.clear();
        request.ci()?.base = TRUNK.to_owned();
        request.passes("tests")?;
        let failed = LastCheck {
            name: "tests".to_owned(),
            outcome: CheckOutcome::Failed,
            commit: commit_id(OLDER),
        };
        let ended = BranchChecks {
            last: vec![failed],
            cut: None,
        };
        let asked = [REPO, TRUNK].map(str::to_owned);
        request.github.branch_checks.insert(asked, ended);
        if holds {
            let github = &mut request.github;
            github.holds.append(&mut github.lacks);
        }
        request.leaves()
    };
    assert_eq!(leaves(true)?, Vec::<String>::new());
    let red = format!("{TRUNK} is red: the check \"tests\" failed at {OLDER}");
    assert_eq!(leaves(false)?, [red]);
    Ok(())
}

/// Break: read the first row of the branch alone.
#[test]
fn a_red_workflow_in_a_second_row_of_the_branch_keeps_the_request() -> Outcome {
    let mut request = Complete::open()?;
    let mut second = request.mains[0].clone();
    request.mains[0].workflows.remove("macos.yml");
    second.workflows.remove("ci.yml");
    request.mains.push(second);
    request.pushes(
        "macos.yml",
        vec![pushed(7, "macos.yml", Conclusion::Failure)?],
    );
    request.runs_jobs(7, vec![job("Tests on macOS", true, Conclusion::Failure)]);
    assert_eq!(request.leaves()?, red("Tests on macOS", 7));
    Ok(())
}

/// Break: take a list without an answer for a pass.
#[test]
fn a_workflow_whose_last_runs_all_say_nothing_leaves_the_request_to_a_person() -> Outcome
{
    let mut request = Complete::open()?;
    let unsaid = [format!(
        "none of the last runs of macos.yml on {TRUNK} tells whether it passes"
    )];
    let dropped = pushed(9, "macos.yml", Conclusion::Cancelled)?;
    request.pushes("macos.yml", vec![dropped]);
    assert_eq!(request.leaves()?, unsaid);
    request.pushes("macos.yml", Vec::new());
    assert_eq!(request.leaves()?, unsaid);
    Ok(())
}

/// A repository that no row names goes by the checks that its branch requires at GitHub, as each last ended there. Breaks:
/// take one without a result there for one that passed, though not all was read; ask them of a repository
/// that a row names; or let a red check that nobody requires keep the request, or a commit that was cut behind the results of
/// all that are required.
#[test]
fn a_branch_without_a_row_is_red_by_the_checks_that_it_requires() -> Outcome {
    let mut request = Complete::open()?;
    request.ci()?.base = TRUNK.to_owned();
    let last = |request: &mut Complete, ended: &[(&str, CheckOutcome)]| -> Outcome {
        let check = |(name, outcome): &(&str, CheckOutcome)| LastCheck {
            name: (*name).to_owned(),
            outcome: *outcome,
            commit: commit_id(OLDER),
        };
        let asked = [REPO, TRUNK].map(str::to_owned);
        let last = ended.iter().map(check).collect();
        let ended = BranchChecks { last, cut: None };
        request.github.branch_checks.insert(asked, ended);
        request.ahead = Ahead::default();
        Ok(())
    };
    let (passed, failed) = (CheckOutcome::Passed, CheckOutcome::Failed);
    last(&mut request, &[("tests", failed)])?;
    assert_eq!(
        request.leaves()?,
        Vec::<String>::new(),
        "a row names others"
    );

    request.mains.clear();
    let red = format!("{TRUNK} is red: the check \"tests\" failed at {OLDER}");
    assert_eq!(request.leaves()?, [red]);
    last(&mut request, &[("tests", passed), ("nightly", failed)])?;
    assert_eq!(request.leaves()?, Vec::<String>::new());
    request.ci()?.required.push("sign-off".to_owned());
    request.ci()?.passed.push("sign-off".to_owned());
    assert_eq!(
        request.leaves()?,
        Vec::<String>::new(),
        "it runs on requests alone"
    );
    let cut = |request: &mut Complete, how: Cut| {
        for checks in request.github.branch_checks.values_mut() {
            checks.cut = Some(how.clone());
        }
        request.ahead = Ahead::default();
    };
    cut(&mut request, Cut::Commits(commit_id(OLDER)));
    let hidden = format!(
        "the commits of merged requests hide those of {TRUNK} before {OLDER}, and not each required check has a newer result"
    );
    assert_eq!(request.leaves()?, [hidden]);
    cut(&mut request, Cut::Checks(commit_id(OLDER)));
    let unread = format!(
        "{OLDER} on {TRUNK} has more checks than co reads, and not each required one has a newer result"
    );
    assert_eq!(request.leaves()?, [unread]);
    last(&mut request, &[("tests", passed), ("sign-off", passed)])?;
    cut(&mut request, Cut::Checks(commit_id(OLDER)));
    assert_eq!(request.leaves()?, Vec::<String>::new());
    last(&mut request, &[("nightly", passed)])?;
    let unsaid =
        format!("no check that is required on {TRUNK} has a result on its last commits");
    assert_eq!(request.leaves()?, [unsaid]);
    Ok(())
}

/// The word on a branch of which nothing says how it stands: it names the rule that would.
fn unwatched() -> String {
    format!(
        "nothing says whether {TRUNK} is red: have GitHub require its checks, by a ruleset of that branch with \"Require \
         status checks to pass\", or name them in a [[main]] row of runs.toml"
    )
}

/// Break: take a repository without a row and without a rule for one whose checks pass.
#[test]
fn a_branch_whose_checks_nobody_named_leaves_the_request_to_a_person() -> Outcome {
    let mut request = Complete::open()?;
    request.mains.clear();
    request.ci()?.required.clear();
    let unwatched = unwatched();
    let unchecked = "no check is required of it, or none ran at its head";
    assert_eq!(request.leaves()?, [unchecked, &unwatched]);
    Ok(())
}

/// Breaks: let a red job of the page keep every request; let it keep none; count the check that fails with it; look at
/// the first failed job alone; let a run whose lints got no machine hide the red one before it.
#[test]
fn a_job_that_runs_after_a_merge_keeps_the_requests_whose_files_it_tests() -> Outcome {
    let told = |changes: &str, failed: &[&str]| -> Outcome<Vec<String>> {
        let mut request = Complete::open()?;
        request.changes(changes);
        // The page failed in the newer run, whose lints got no machine.
        let page = job("The page", true, Conclusion::Failure);
        request.runs_jobs(8, vec![page, job("Lints", false, Conclusion::Cancelled)]);
        let runs = vec![
            pushed(8, "ci.yml", Conclusion::Failure)?,
            pushed(7, "ci.yml", Conclusion::Failure)?,
        ];
        request.pushes("ci.yml", runs);
        // `ci` passes when the others did, so it fails with any other.
        let failed = failed.iter().chain(&["ci"]);
        let jobs = failed
            .map(|name| job(name, true, Conclusion::Failure))
            .collect();
        request.runs_jobs(7, jobs);
        request.leaves()
    };
    assert_eq!(told("web/main.js", &["The page"])?, red("The page", 8));
    assert_eq!(told("src/lib.rs", &["The page"])?, Vec::<String>::new());
    assert_eq!(told("src/lib.rs", &["The page", "Lints"])?, red("Lints", 7));
    assert_eq!(told("src/lib.rs", &[])?, red("ci", 7));
    Ok(())
}

/// Break: judge a run by its own conclusion, which stays failed over a second try, or count the jobs of each attempt.
#[test]
fn a_run_that_passed_when_tried_again_ends_what_was_red_before() -> Outcome {
    let told = |last: JobAttempt| -> Outcome<Vec<String>> {
        let mut request = Complete::open()?;
        request.changes("src/lib.rs");
        let again = WorkflowRun {
            attempt: 2,
            ..pushed(8, "ci.yml", Conclusion::Failure)?
        };
        request.pushes(
            "ci.yml",
            vec![again, pushed(7, "ci.yml", Conclusion::Failure)?],
        );
        let lints = |conclusion| job("Lints", true, conclusion);
        let second = |job: JobAttempt| JobAttempt { attempt: 2, ..job };
        let jobs = vec![
            lints(Conclusion::Failure),
            second(lints(Conclusion::Success)),
            second(last),
        ];
        request.runs_jobs(8, jobs);
        request.runs_jobs(7, vec![lints(Conclusion::Failure)]);
        request.leaves()
    };
    assert_eq!(
        told(job("ci", true, Conclusion::Success))?,
        Vec::<String>::new()
    );
    // The page alone is red, and tests no file of the request.
    assert_eq!(
        told(job("The page", true, Conclusion::Failure))?,
        Vec::<String>::new()
    );
    Ok(())
}

/// Breaks: take a closed request for a merged one; look one step far, and the circle over the third is not seen.
#[test]
fn a_line_waits_until_each_request_it_names_is_merged() -> Outcome {
    let told = |state: PrState, others: &[(&str, &[&str])]| -> Outcome<Vec<String>> {
        let mut request = Complete::open()?;
        request.line()?.by_itself = line(URL, &[SECOND])?.by_itself;
        for (url, after) in others {
            request
                .lines
                .0
                .insert((*url).to_owned(), vec![line(url, after)?]);
        }
        request.github.states.insert(SECOND.to_owned(), state);
        request.leaves()
    };
    assert_eq!(told(PrState::Merged, &[])?, Vec::<String>::new());
    assert_eq!(
        told(PrState::Open, &[])?,
        [format!("it merges after {SECOND}, which is open")]
    );
    assert_eq!(
        told(PrState::Closed, &[])?,
        [format!(
            "it merges after {SECOND}, which was closed unmerged"
        )]
    );
    let circle = [format!("it merges after {SECOND}, which waits for it")];
    assert_eq!(told(PrState::Open, &[(SECOND, &[URL])])?, circle);
    assert_eq!(
        told(PrState::Open, &[(SECOND, &[THIRD]), (THIRD, &[URL])])?,
        circle
    );
    let beside = told(PrState::Open, &[(SECOND, &[THIRD]), (THIRD, &[SECOND])])?;
    assert_eq!(beside, [format!("it merges after {SECOND}, which is open")]);
    Ok(())
}

/// Breaks: name another head or base than were judged; tell a member of what only takes time; let what takes time hide
/// for good behind what somebody clears; or take a repository that merges none by itself for one with something to clear.
#[test]
fn a_line_merges_waits_for_time_or_for_somebody_or_is_merged_by_hand() -> Outcome {
    let Standing::Merges(complete) = Complete::open()?.found()?.standing() else {
        return Err("a complete one merges".into());
    };
    assert_eq!(complete.line, line(URL, &[])?);
    assert!(
        matches!(&complete.act, Act::Merge { pr, head, base, approves: false, .. }
            if pr.to_string() == URL && head.as_str() == HEAD && base == "main"),
        "{:?}",
        complete.act
    );
    assert!(!complete.approved.is_empty());

    let waits: [(Edit, Standing); 3] = [
        (
            |request| {
                request.line()?.by_itself = line(URL, &[SECOND])?.by_itself;
                request
                    .github
                    .states
                    .insert(SECOND.to_owned(), PrState::Open);
                Ok(())
            },
            Standing::Waits,
        ),
        (|request| request.runs_its_checks(), Standing::Runs),
        (
            |request| {
                let merge = request
                    .github
                    .merge_state
                    .get_mut(URL)
                    .ok_or("PR 9's merge state")?;
                merge.status = MergeStatus::Unknown;
                Ok(())
            },
            Standing::Untold,
        ),
    ];
    for (change, standing) in waits {
        let mut request = Complete::open()?;
        change(&mut request)?;
        assert_eq!(request.found()?.standing(), standing);
    }

    let mut closed = Complete::open()?;
    closed.line()?.by_itself = line(URL, &[SECOND])?.by_itself;
    closed
        .github
        .states
        .insert(SECOND.to_owned(), PrState::Closed);
    let why = format!(
        "it merges after {SECOND}, which was closed unmerged (its author clears it)"
    );
    let left = Standing::Left {
        why: vec![why],
        base: false,
        bond: false,
        readers: BTreeMap::new(),
    };
    assert_eq!(closed.found()?.standing(), left);

    let mut red = Complete::open()?;
    red.pushes("ci.yml", vec![pushed(2, "ci.yml", Conclusion::Failure)?]);
    red.runs_jobs(2, vec![job("ci", true, Conclusion::Failure)]);
    let standing = red.found()?.standing();
    assert!(
        matches!(&standing, Standing::Left { base: true, .. }),
        "{standing:?}"
    );

    let mut conflict = Complete::open()?;
    conflict.runs_its_checks()?;
    let merge = conflict
        .github
        .merge_state
        .get_mut(URL)
        .ok_or("PR 9's merge state")?;
    merge.status = MergeStatus::Dirty;
    let left = Standing::Left {
        why: vec![
            format!("{URL} does not merge: conflicts. (its author clears it)"),
            "checks still running (read it, then merge by hand or have it cleared)"
                .to_owned(),
        ],
        base: false,
        bond: false,
        readers: BTreeMap::new(),
    };
    assert_eq!(
        conflict.found()?.standing(),
        left,
        "it does not wait for those checks"
    );

    let mut unlisted = Complete::open()?;
    unlisted.desk = Desk::open()?.approved(URL)?;
    assert_eq!(unlisted.found()?.standing(), Standing::ByHand);
    Ok(())
}

/// Breaks: ask the reviewers while a check failed, or its author to mend one finding while a seat may still name another;
/// or judge the reviews of a line that was sent at an earlier head by that head.
#[test]
fn of_all_that_keeps_a_request_the_first_who_can_act_has_the_move() -> Outcome {
    let mut asked = Complete::open()?;
    asked.ask_changes()?;
    asked.runs_its_checks()?;
    let mover = |request: &Complete| Outcome::Ok(request.found()?.mover());
    assert_eq!(mover(&asked)?, Mover::Author(Does::Answer));
    asked.line()?.sha = OLDER.to_owned();
    assert_eq!(mover(&asked)?, Mover::Author(Does::Answer));
    let ci = asked.github.ci.get_mut(URL).ok_or("PR 9's checks")?;
    ci.state = Some(RollupState::Failure);
    ci.failing = ci.required.clone();
    assert_eq!(mover(&asked)?, Mover::Author(Does::Mend));
    asked.github.ci.get_mut(URL).ok_or("PR 9's checks")?.draft = true;
    assert_eq!(mover(&asked)?, Mover::Author(Does::Finish));
    let mut held = Complete::open()?;
    held.hold()?;
    held.runs_its_checks()?;
    assert_eq!(mover(&held)?, Mover::Holder);
    Ok(())
}

/// Break: count the checks that still run into the fault of those that failed, which is another one then at the end of each.
#[test]
fn a_failed_check_is_the_same_fault_whatever_else_runs() -> Outcome {
    let mut request = Complete::open()?;
    let ci = request.github.ci.get_mut(URL).ok_or("PR 9's checks")?;
    ci.state = Some(RollupState::Failure);
    ci.passed.clear();
    ci.failing = ci.required.clone();
    for (running, why) in [
        (
            vec!["lint", "web"],
            "these checks failed: tests; still running: lint, web",
        ),
        (
            vec!["web"],
            "these checks failed: tests; still running: web",
        ),
        (Vec::new(), "these checks failed: tests"),
    ] {
        let ci = request.github.ci.get_mut(URL).ok_or("PR 9's checks")?;
        ci.running = running.into_iter().map(ToOwned::to_owned).collect();
        let found = request.found()?;
        let lack = found.lacks.iter().find(|lack| lack.why == why);
        let lack = lack.ok_or_else(|| format!("{why}: {:?}", found.lacks))?;
        assert_eq!(lack.fault, "these checks failed: tests");
    }
    Ok(())
}

/// Breaks: tell what holds at the head of the line and at the newest one twice; or leave out that the line is at an
/// earlier head.
#[test]
fn a_line_at_an_earlier_head_tells_once_what_holds_at_both() -> Outcome {
    let mut moved = Complete::open()?;
    moved.ask_changes()?;
    moved.line()?.sha = OLDER.to_owned();
    let found = moved.found()?;
    let whys: Vec<&str> = found.lacks.iter().map(|lack| lack.why.as_str()).collect();
    let each: BTreeSet<&str> = whys.iter().copied().collect();
    assert_eq!(whys.len(), each.len(), "{whys:#?}");
    let has = |mover: Mover| found.lacks.iter().any(|lack| lack.mover == mover);
    assert!(has(Mover::Author(Does::Answer)), "{whys:#?}");
    assert!(has(Mover::Author(Does::HandIn)), "{whys:#?}");
    Ok(())
}

/// Breaks: count what a person asked for as settled by a person's merge; or tell the author to mend what only that person
/// lifts, and the other way round where a rule of the branch counts it.
#[test]
fn a_line_on_which_a_person_asked_for_changes_names_who_clears_it() -> Outcome {
    let by_a_rule = "its author clears it";
    let by_a_word = "read it, then merge by hand or have it cleared";
    for (decision, clears) in [
        (None, by_a_word),
        (Some(ReviewDecision::ChangesRequested), by_a_rule),
    ] {
        let mut vetoed = Complete::open()?;
        let veto = vec![review(1, ReviewState::ChangesRequested)];
        vetoed.github.posted.insert(URL.to_owned(), veto);
        if decision.is_some() {
            let states = &mut vetoed.github.merge_state;
            let merge = states.get_mut(URL).ok_or("PR 9's merge state")?;
            merge.status = MergeStatus::Blocked;
            merge.decision = decision;
        }
        let told = format!(
            "bo asked for changes on {URL}; each lifts it on GitHub first. ({clears})"
        );
        let standing = vetoed.found()?.standing();
        assert!(
            matches!(&standing, Standing::Left { why, .. } if *why == [told.as_str()]),
            "{standing:?}"
        );
        vetoed.line()?.by_itself = None;
        let hand = vetoed.found()?.by_hand(&vetoed.mains);
        assert_eq!(hand, Some(Hand::Missing(told)));
    }
    Ok(())
}

/// Breaks: take a note of another repository, or one that is removed, for one that asks; leave out a moved one; leave it to a
/// manager.
#[test]
fn a_note_that_asks_something_leaves_a_request_of_cos_repository_to_whoever_merges()
-> Outcome {
    let of_co = format!("https://github.com/{}/pull/9", &*PROGRAM_REPOSITORY);
    let kept_by = |url: &str, path: &str, how: &str| -> Outcome<Found> {
        let mut request = Complete::open()?;
        request.changes(path);
        match how {
            "removed" => drop(request.github.removed.insert(path.to_owned())),
            "renamed" => {
                let old = "changes/a-door.may.md".to_owned();
                request.github.renamed.insert(path.to_owned(), old);
            }
            _ => {}
        }
        if url != URL {
            request.desk.write_as("developer", linked(url))?;
            request
                .lines
                .0
                .insert(url.to_owned(), vec![line(url, &[])?]);
            request.github.stands_as(URL, url);
        }
        let mut co = request.desk.co("manager");
        Ok(co.by_itself(&request.github, &request.judging(), &pull(url))?)
    };
    let note = "changes/a-key.do.md";
    let asks = |found: &Found| {
        let asks = |why: &&Leaves| **why == Leaves::Asks(note.to_owned());
        found.leaves.iter().filter(asks).count()
    };
    for how in ["modified", "renamed"] {
        let found = kept_by(&of_co, note, how)?;
        assert_eq!(asks(&found), 1, "{how}: {:?}", found.leaves);
        let lack = found.lacks.iter().find(|lack| lack.why.starts_with(note));
        let lack = lack.ok_or("the note is no lack")?;
        assert_eq!(lack.mover, Mover::Merger, "{how}");
        assert!(lack.why.contains("--done"), "{}", lack.why);
    }
    for (url, path, how) in [
        (of_co.as_str(), note, "removed"),
        (&of_co, "changes/a-key.may.md", "modified"),
        (&of_co, "docs/a-key.do.md", "modified"),
        (URL, note, "modified"),
    ] {
        let found = kept_by(url, path, how)?;
        let any = |why: &Leaves| matches!(why, Leaves::Asks(_));
        assert!(!found.leaves.iter().any(any), "{url} {path} {how}");
    }
    Ok(())
}

/// Breaks: keep the daemon's request for its repository or a path of it; leave out the check of its files; let it past anything else, such as a `changes`.
#[test]
fn the_settings_do_not_keep_a_request_of_the_daemon_and_all_else_does() -> Outcome {
    let mut unlisted = Complete::open()?;
    unlisted.desk = Desk::open()?.approved(URL)?;
    let mut locked = Complete::open()?;
    locked.changes("Cargo.lock");
    for mut request in [unlisted, locked] {
        request.own = true;
        assert!(matches!(request.found()?.standing(), Standing::Merges(_)));
        assert_eq!(request.files.asked.get(), 1, "its files are checked");
        request.files = Checks::telling(Ok(Files::Faulty("a.toml: unread".to_owned())));
        let standing = request.found()?.standing();
        assert!(matches!(&standing, Standing::Left { .. }), "{standing:?}");
    }

    let mut refused = Complete::open()?;
    refused.ask_changes()?;
    let mut held = Complete::open()?;
    held.hold()?;
    let mut stopped = Complete::open()?;
    stopped.stop_all_work()?;
    for mut request in [refused, held, stopped] {
        request.own = true;
        let standing = request.found()?.standing();
        assert!(!matches!(&standing, Standing::Merges(_)), "{standing:?}");
    }
    Ok(())
}

/// Breaks: leave out any one of these reads at the last look.
#[test]
fn what_the_store_takes_in_while_github_is_read_stops_a_complete_one() -> Outcome {
    let words: [(&str, Edit); 3] = [
        ("all work is held by", Complete::stop_all_work),
        ("Held while the merges ran", Complete::hold),
        ("team-lead", Complete::ask_changes),
    ];
    for (word, comes) in words {
        let mut request = Complete::open()?;
        let Standing::Merges(complete) = request.found()?.standing() else {
            return Err("a complete one merges".into());
        };
        request
            .desk
            .co("manager")
            .unstopped_by_itself(&request.github, &complete)?;
        comes(&mut request)?;
        let stopped = request
            .desk
            .co("manager")
            .unstopped_by_itself(&request.github, &complete);
        let why = stopped.err().ok_or(word)?.to_string();
        assert!(why.contains(word), "{word}: {why}");
    }
    Ok(())
}

/// Breaks: merge what the lints refuse; tell of a build that nobody has to do anything for; or miss what they say between the
/// look and the merge.
#[test]
fn a_merge_by_itself_waits_for_the_lints_and_tells_only_what_somebody_mends() -> Outcome {
    let request = Complete::open()?;
    let standing = request.found()?.standing();
    let Standing::Merges(complete) = &standing else {
        return Err("a complete one merges".into());
    };
    let last = || {
        let co = request.desk.co("manager");
        co.unstopped_by_itself(&request.github, complete)
    };
    last()?;

    let lints = &request.desk.lints.0;
    lints.replace(Some(Gap::NotYet("its build waits".to_owned())));
    assert_eq!(request.found()?.standing(), Standing::Unread);
    assert!(last().is_err());
    let mut runs = Complete::open()?;
    runs.runs_its_checks()?;
    let unread = Gap::NotYet("its build waits".to_owned());
    runs.desk.lints.0.replace(Some(unread));
    assert_eq!(runs.found()?.standing(), Standing::Untold, "its checks too");
    let mut draft = Complete::open()?;
    draft.github.ci.get_mut(URL).ok_or("PR 9's checks")?.draft = true;
    let not_yet = Gap::NotYet("they look at no draft".to_owned());
    draft.desk.lints.0.replace(Some(not_yet));
    let standing_draft = draft.found()?.standing();
    let Standing::Left { why, .. } = &standing_draft else {
        panic!("its author marks it ready: {standing_draft:?}")
    };
    assert!(why.iter().any(|why| why.contains("is a draft")), "{why:?}");

    lints.replace(Some(Gap::Author("`a.rs` does not compile".to_owned())));
    let told = Complete::told(&request.tried()?);
    assert!(
        told.iter().any(|why| why.contains("does not compile")),
        "{told:?}"
    );
    assert!(last().is_err());

    lints.replace(None);
    assert_eq!(request.found()?.standing(), standing);
    Ok(())
}

/// Breaks: stop at any hold, at the look or at the last one before the merge; or ask nothing of the request's row.
#[test]
fn a_hold_stops_a_merge_by_itself_unless_it_leaves_the_requests_row_out() -> Outcome {
    for (row, merges) in [("Fee", true), ("Docs", false)] {
        let mut request = Complete::open()?;
        let url = URL.parse::<PullRequestRef>()?.into();
        let beside = Vec::new();
        let row = row.to_owned();
        request
            .desk
            .write_as("developer", PrRow { url, row, beside })?;
        let Standing::Merges(complete) = request.found()?.standing() else {
            return Err("a complete one merges".into());
        };
        request.desk.staff(Change::Held {
            at: SINCE.parse()?,
            entry: "P-1".to_owned(),
            words: "stop all but the fee".to_owned(),
            except: [format!("{}/Fee", request.desk.id())].into(),
        })?;
        assert_eq!(
            request.found()?.standing() == Standing::Merges(complete.clone()),
            merges
        );
        let last = request
            .desk
            .co("manager")
            .unstopped_by_itself(&request.github, &complete);
        assert_eq!(last.is_ok(), merges, "{last:?}");
        request.lines.0.clear();
        let held = Complete::told(&request.tried()?)
            .iter()
            .any(|why| why.contains("held by"));
        assert_eq!(held, !merges);
    }
    Ok(())
}

/// A version that takes the files finds nothing, and the same line merges then. Breaks: leave the files unasked; or ask
/// them of a request that something else keeps, and each look at it lays a whole merge.
#[test]
fn faulty_files_keep_a_request_until_the_check_takes_them() -> Outcome {
    let mut request = Complete::open()?;
    let fault = "build/runs.toml: unknown field `later`".to_owned();
    request.files = Checks::telling(Ok(Files::Faulty(fault)));
    let Standing::Left { why, .. } = request.found()?.standing() else {
        return Err("faulty files keep it".into());
    };
    assert!(why.concat().contains("unknown field `later`"), "{why:?}");
    request.files = Checks::telling(Ok(Files::Clean(PASSES.to_owned())));
    assert!(matches!(request.found()?.standing(), Standing::Merges(_)));
    assert_eq!(request.files.asked.get(), 1);
    request.changes("Cargo.lock");
    assert!(matches!(request.found()?.standing(), Standing::Left { .. }));
    assert_eq!(request.files.asked.get(), 1, "a person merges it anyway");
    Ok(())
}

/// A judgement that names a conflict is kept until either commit moves, and one that failed is made at each look. Break: fail
/// on the conflict, with a merge line or without one.
#[test]
fn a_conflict_with_main_is_told_as_what_keeps_a_request() -> Outcome {
    let why = "it conflicts with main in a.toml";
    let mut request = Complete::unchecked(Ok(Files::Conflicts(why.to_owned())))?;
    assert_eq!(request.leaves()?, [why]);
    request.lines = Lines(BTreeMap::new());
    let told = Complete::told(&request.tried()?);
    assert!(told.iter().any(|told| told == why), "{told:?}");
    Ok(())
}

/// Breaks: count a check that was not made as passed, whether it can't run or knows nothing of the repository, or
/// leave out there which rule is missing or tell it twice; let it stand beside a check that GitHub requires; pass
/// over a job that runs all the same, or a branch whose jobs are named; or merge without the line that tells of the
/// pass.
#[test]
fn the_settings_check_stands_where_github_requires_none() -> Outcome {
    let passes = || Complete::unchecked(Ok(Files::Clean(PASSES.to_owned())));
    let request = passes()?;
    let Standing::Merges(merges) = request.found()?.standing() else {
        return Err("a passed check alone merges it".into());
    };
    assert_eq!(merges.checked.as_deref(), Some(PASSES));
    assert_eq!(request.files.asked.get(), 1);
    assert_eq!(
        Complete::unchecked(Ok(Files::Faulty("a stale command".to_owned())))?.leaves()?,
        ["a stale command"]
    );
    let unchecked = "no check is required of it, or none ran at its head";
    let unwatched = unwatched();
    let mut request = Complete::unchecked(Ok(Files::Elsewhere))?;
    assert_eq!(request.leaves()?, [unchecked, &unwatched]);
    let Standing::Left { why, .. } = request.found()?.standing() else {
        return Err("a person merges what nobody checks".into());
    };
    let by_hand = |why: &str| format!("{why} (it merges by hand)");
    assert_eq!(why, [unchecked, &unwatched].map(by_hand));
    request.lines = Lines(BTreeMap::new());
    let told = Complete::told(&request.tried()?);
    assert!(told.contains(&unwatched), "without a line: {told:?}");
    let unmade = Complete::unchecked(Err("the fetch failed".to_owned()))?.found();
    assert!(unmade.is_err_and(|error| error.to_string().contains("the fetch failed")));

    let mut request = passes()?;
    request.desk = Complete::on(Desk::open()?.approved(URL)?)?;
    assert_eq!(
        request.leaves()?,
        [unchecked, &unwatched],
        "without the settings' word"
    );
    assert_eq!(request.files.asked.get(), 0);

    let cases: &[(&str, Edit)] = &[
        ("none ran at its head", |request| {
            request.ci()?.required = vec!["tests".to_owned()];
            Ok(())
        }),
        ("these checks failed: lint", |request| {
            let ci = request.ci()?;
            ci.state = Some(RollupState::Failure);
            ci.failing = vec!["lint".to_owned()];
            Ok(())
        }),
        ("its checks still run", |request| {
            let ci = request.ci()?;
            ci.state = Some(RollupState::Pending);
            ci.running = vec!["lint".to_owned()];
            Ok(())
        }),
        ("read what changed first", |request| {
            request.line()?.sha = OLDER.to_owned();
            Ok(())
        }),
        ("is red: the job", |request| {
            request.mains = Complete::open()?.mains;
            request.pushes("ci.yml", vec![pushed(1, "ci.yml", Conclusion::Failure)?]);
            Ok(())
        }),
    ];
    for (why, edit) in cases {
        let mut request = passes()?;
        edit(&mut request)?;
        let leaves = request.leaves()?;
        assert!(
            leaves.iter().any(|leaf| leaf.contains(why)),
            "{why}: {leaves:?}"
        );
    }
    Ok(())
}

/// Break: wait for every check of the head, or let one that no rule requires stop the merge once it failed.
#[test]
fn a_check_that_no_rule_requires_holds_no_merge() -> Outcome {
    for (state, runs) in [(RollupState::Pending, true), (RollupState::Failure, false)] {
        let mut request = Complete::open()?;
        let ci = request.github.ci.get_mut(URL).ok_or("PR 9's checks")?;
        assert_eq!(
            (&ci.required, &ci.passed),
            (&vec!["tests".to_owned()], &vec!["tests".to_owned()])
        );
        ci.state = Some(state);
        let beside = if runs {
            &mut ci.running
        } else {
            &mut ci.failing
        };
        beside.push("Index".to_owned());
        assert_eq!(request.leaves()?, Vec::<String>::new(), "{state:?}");
        assert!(
            matches!(request.found()?.standing(), Standing::Merges(_)),
            "{state:?}"
        );
    }
    Ok(())
}

/// A read that fails is no yes. Break: take it for an empty list.
#[test]
fn a_read_that_fails_merges_nothing_by_itself() -> Outcome {
    let mut request = Complete::open()?;
    request.github.touched.clear();
    assert!(request.leaves().is_err());
    // Which branch is the default one is GitHub's word alone here.
    let mut request = Complete::open()?;
    request.github.unnamed = true.into();
    assert!(request.leaves().is_err());
    Ok(())
}

/// Every review is in, and the author's answers about the owner's points are not: they are the author's to give, then
/// the lead's to judge, the one role that reads the change. Break: name a reviewer of no role for either, and nobody is
/// asked.
#[test]
fn an_answer_that_a_merge_waits_for_is_its_authors_and_then_its_judges() -> Outcome {
    for (is_answered, mover) in [
        (false, Mover::Author(Does::Clear)),
        (true, Mover::Reviewers(vec![vec!["team-lead".to_owned()]])),
    ] {
        let mut request = Complete::open()?;
        let case = Case::of_points()?;
        if is_answered {
            case.link("developer", Some(&AS_ASKED))?;
        }
        let desk = case.desk.read_by_the_lead_alone().approved(URL)?;
        request.desk = Complete::on(desk)?;
        let found = request.tried()?;
        assert_eq!(found.mover(), mover, "{:?}", found.lacks);
        let approves = found.lacks.iter().filter(|lack| lack.approve).count();
        assert_eq!(approves, usize::from(is_answered), "{:?}", found.lacks);
        let answers: usize = found.lacks.iter().map(|lack| lack.answers).sum();
        let given = if is_answered { AS_ASKED.len() } else { 0 };
        assert_eq!(answers, given, "{:?}", found.lacks);
    }
    Ok(())
}

/// Breaks: tell the author to clear what the owner alone can answer; or nobody, once the owner said no or a second point has no
/// question with them any more.
#[test]
fn a_request_that_waits_for_the_owners_answer_is_nobodys_move() -> Outcome {
    let says = |id: &str, answer: Answer| -> Outcome<_> { Ok((id.parse()?, answer)) };
    let no = says("Q-0101", Answer::Words("no".to_owned()))?;
    let back = says("Q-0101", Answer::TakenBack)?;
    for (told, mover) in [
        (vec![], Mover::Nobody(Comes::Answer)),
        (vec![no], Mover::Author(Does::Clear)),
        (vec![back], Mover::Author(Does::Clear)),
    ] {
        let mut request = Complete::open()?;
        let case = Case::of_points()?;
        let changed = [("a count", AS_ASKED[0]), ("a sum", AS_ASKED[1])].map(
            |(proposed, entry)| Entry {
                changed: Some(Changed {
                    proposed,
                    why: "a list is long",
                }),
                shown: None,
                ..entry
            },
        );
        case.link("developer", Some(&changed))?;
        let desk = case.desk.approved(URL)?;
        desk.questions.1.replace(told);
        request.desk = Complete::on(desk)?;
        let found = request.tried()?;
        assert_eq!(found.mover(), mover, "{:?}", found.lacks);
    }
    Ok(())
}

/// A decision came after the author's answers. Break: end the look at the wait for the owner, and the author hears of the open point
/// only after his answer.
#[test]
fn an_open_question_is_its_authors_while_another_waits_for_the_owner() -> Outcome {
    let mut request = Complete::open()?;
    let case = Case::of_points()?;
    let changed = Entry {
        changed: Some(Changed {
            proposed: "a count",
            why: "a list is long",
        }),
        shown: None,
        ..AS_ASKED[0]
    };
    case.link("developer", Some(&[changed, AS_ASKED[1]]))?;
    let log = case.desk.store().root().join("decisions/events.jsonl");
    let mut decisions = fs::read_to_string(&log)?;
    let last = decisions.lines().last().ok_or("no decision")?;
    decisions += &(last.replace("P-0002", "P-0003") + "\n");
    fs::write(&log, decisions)?;
    case.link("developer", None)?;
    request.desk = Complete::on(case.desk.approved(URL)?)?;
    let found = request.tried()?;
    assert_eq!(
        found.mover(),
        Mover::Author(Does::Clear),
        "{:?}",
        found.lacks
    );
    Ok(())
}

/// Breaks, each in turn: ask the reviewers of its files whose approve is in; leave the order to the settings; or name the
/// owner while others have yet to say whether the decision that it names covers it, or after one of them said no.
#[test]
fn a_request_waits_for_each_reviewer_its_files_and_its_decision_ask_for() -> Outcome {
    let mut read = Complete::open()?;
    read.desk = Complete::on(Desk::open()?)?.audited("src/**")?;
    read.changes("src/oven.rs");
    let needs = ["developer", "team-lead", "security-auditor"];
    for key in ["developer", "peer"] {
        read.desk.write_as(key, approve(URL, "developer", &needs))?;
    }
    let of = |roles: &[&str]| {
        Mover::Reviewers(roles.iter().map(|role| vec![(*role).to_owned()]).collect())
    };
    let first = read.found()?.mover();
    assert_eq!(first, of(&["security-auditor", "team-lead"]));
    read.desk
        .write_as("team-lead", approve(URL, "team-lead", &needs))?;
    assert_eq!(read.found()?.mover(), of(&["security-auditor"]));

    for (said, then) in [
        (Verdict::NOT_COVERED, Mover::Author(Does::Answer)),
        (Verdict::COVERS, Mover::Manager),
    ] {
        let mut named = Complete::open()?;
        named.desk = Complete::on(Desk::asking()?)?;
        let id = named.desk.decides("alerts may change")?;
        named.desk.names(id)?;
        assert_eq!(
            named.found()?.mover(),
            of(&["architect", "security-auditor"])
        );
        for (role, word) in [("architect", Verdict::COVERS), ("security-auditor", said)] {
            let verdict = Verdict {
                checks: vec![format!("{word}{id}")],
                ..verdict_of(role, Decision::Approve)
            };
            named.desk.write_as(role, verdict)?;
        }
        assert_eq!(named.found()?.mover(), then, "{said}");
    }
    Ok(())
}
