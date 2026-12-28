//! `co queue`'s fold over the task store: each review seat type PRs wait on, the PRs waiting on it oldest first, and
//! how many no member holds. The command's own cases are co-cli's.

use std::{
    collections::BTreeMap,
    convert::Infallible,
    fs,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    Assigned,
    At,
    Body,
    Build,
    Config,
    Created,
    Decision,
    PrLinked,
    PrSettled,
    PrState,
    PullRequestRef,
    Routing,
    Sha,
    StaffLimits,
    StepTaken,
    Verdict,
};
use co_fixtures::{
    Suite,
    clock::Hands,
    github::{
        Answer,
        Asked,
        FakeGitHub,
        Read,
        ScriptedGh,
        TRUNK,
        Together,
    },
    tasks::{
        commit_id,
        pull,
        subject,
    },
};
use co_github::{
    Carry,
    Compare,
    Counts,
    KeptCarry,
    Known,
    Part,
    Tips,
    carry::FRESH,
};
use co_store::{
    queue::{
        Line,
        Queue,
        Wait,
    },
    roster::{
        Seating,
        Session,
        Sitter,
    },
    store::{
        ReadStore,
        Store,
        Writer,
    },
    task::{
        Ahead as _,
        Carries,
        LoadError,
        NoCarry,
        Tasks as _,
    },
};
use jiff::Timestamp;

const REPO: &str = "ada/company";
const URL: &str = "https://github.com/ada/company/pull/9";
/// A second PR of the task.
const SECOND: &str = "https://github.com/ada/company/pull/10";
/// The head the author first reviewed.
const OLD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
/// A merge of main into [`OLD`], which carries it.
const MERGED: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
/// A push after a request for changes, which carries nothing.
const NEW: &str = "cccccccccccccccccccccccccccccccccccccccc";

const AUDITOR: &[&[&str]] = &[&["security-auditor"]];
const DEVELOPER_AND_AUDITOR: &[&[&str]] = &[&["developer"], &["security-auditor"]];

/// A session's id: `local_` and the key the tests name it by.
fn id(who: &str) -> String {
    format!("local_{who}")
}

/// The moment `time` on the tests' day, as the store writes an event's `at`.
fn at(time: &str) -> At {
    let moment: Timestamp = format!("2026-12-17T{time}:00Z").parse().expect("a moment");
    At::from(moment)
}

/// The carry of a merge of main: [`MERGED`] of PR 9 carries [`OLD`], and no other head carries any.
struct MainMerge;

impl Carries for MainMerge {
    type Error = Infallible;

    fn heads(&mut self, pr: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>, Infallible> {
        Ok(if *pr == pull(URL) && sha.as_str() == MERGED {
            vec![commit_id(OLD)]
        } else {
            Vec::new()
        })
    }

    fn kept(
        &mut self,
        _url: &PullRequestRef,
        _sha: &Sha,
        _verdict: &Verdict,
    ) -> Result<bool, Infallible> {
        Ok(false)
    }

    fn on_base(
        &mut self,
        _url: &PullRequestRef,
        _verdict: &Verdict,
    ) -> Result<bool, Infallible> {
        Ok(true)
    }

    fn reads_on(
        &mut self,
        _url: &PullRequestRef,
        _before: &Verdict,
        _after: &Verdict,
    ) -> Result<bool, Infallible> {
        Ok(true)
    }

    fn hold(&mut self, _held: bool) {}

    fn expect(&mut self, _: &[&PullRequestRef]) {}

    fn told(&mut self, _: &PullRequestRef, _: &Tips, _: Duration) {}
}

/// A task in a plain folder, written by the company's sessions at the times the test sets.
struct Case {
    store: Store,
    wall: Hands,
    routing: Routing,
    task: String,
    suite: Suite,
}

impl Case {
    /// A task whose manager staffed an author, a peer developer bound to it and a security auditor; the author linked
    /// PR 9 at 10:00.
    fn new() -> Case {
        let suite = Suite::open().expect("a temporary folder");
        let wall = Hands::at(at("10:00").into());
        let store = Store::folder(suite.root().join("tasks")).with_clock(wall.clone());
        let build = Build::compiled();
        let routing = Config::load(&build).expect("the build's config").routing;
        let manager = session("manager");
        let mut writer = Writer {
            session: &manager,
            routing: &routing,
            carry: &mut NoCarry,
        };
        let task = store
            .write(|write| {
                write.create(
                    Created {
                        title: "Review queue".into(),
                        repos: vec![REPO.into()],
                        differs: None,
                    },
                    "",
                    writer.again(),
                    &build,
                )
            })
            .expect("a new task")
            .id;
        let case = Case {
            store,
            wall,
            routing,
            task,
            suite,
        };
        for (who, role, reviews) in [
            ("developer", "developer", ""),
            ("peer", "developer", "developer"),
            ("security-auditor", "security-auditor", ""),
        ] {
            let assigned = Assigned {
                role: role.into(),
                member: id(who),
                name: format!("dry-{who}"),
                repo: None,
                reviews: if reviews.is_empty() {
                    String::new()
                } else {
                    id(reviews)
                },
            };
            case.by("manager", assigned);
        }
        case.link(URL)
    }

    /// The writes after this happen at `time`.
    fn at(&self, time: &str) -> &Case {
        self.wall.set(at(time).into());
        self
    }

    /// `body` appended to the task by `who`.
    fn by(&self, who: &str, body: impl Into<Body>) -> &Case {
        let who = session(who);
        let writer = Writer {
            session: &who,
            routing: &self.routing,
            carry: &mut NoCarry,
        };
        let body = body.into();
        self.store
            .append(
                &self.task,
                |_| Ok::<_, LoadError>(body.clone()),
                writer,
                None,
            )
            .expect("a write");
        self
    }

    /// The author links `url`.
    fn link(self, url: &str) -> Case {
        let linked = PrLinked {
            url: pull(url).into(),
            author: String::new(),
        };
        self.by("developer", linked);
        self
    }

    /// `who`'s `decision`, in the role it holds on the task, on `url` at `sha`, requiring `required`.
    fn verdict(
        &self,
        who: &str,
        decision: Decision,
        (url, sha): (&str, &str),
        required: &[&[&str]],
    ) -> &Case {
        let task = self.store.load(&self.task).expect("the task");
        let role = task.members.get(&id(who)).expect("a member of the task");
        let verdict = Verdict {
            subject: subject(url).into(),
            sha: Some(commit_id(sha)),
            role: role.as_str().into(),
            decision,
            checks: Vec::new(),
            note: String::new(),
            required: required
                .iter()
                .map(|group| group.iter().map(|role| (*role).to_owned()).collect())
                .collect(),
            name: String::new(),
            base_sha: None,
            findings: Vec::new(),
            read: None,
            since_base: None,
            since: None,
            since_bytes: 0,
            unled: false,
            beside: None,
            lifts: BTreeMap::new(),
            back: Vec::new(),
            taken: None,
        };
        self.by(who, verdict)
    }

    /// The author's self-review of `url` at `sha`, requiring `required`.
    fn reviewed(&self, url: &str, sha: &str, required: &[&[&str]]) -> &Case {
        self.verdict("developer", Decision::Approve, (url, sha), required)
    }

    /// GitHub's word that `url` is now `state`.
    fn settled(&self, url: &str, state: PrState) -> &Case {
        let settled = PrSettled {
            url: pull(url).into(),
            state,
        };
        self.by("manager", settled)
    }

    /// The manager closes the task.
    fn done(&self) -> &Case {
        let taken = StepTaken {
            step: "done".into(),
            note: String::new(),
        };
        self.by("manager", taken)
    }

    /// The queue now, its standing members `standing`, read with `carry`.
    fn queue(&self, standing: &Seating, carry: &mut impl Carries) -> Queue {
        Queue::of(&self.store, standing, carry, &|_| false).expect("the queue")
    }

    /// The queue now, with no standing member and the carry of a merge of main.
    fn now(&self) -> Queue {
        self.queue(&Seating::default(), &mut MainMerge)
    }
}

/// A session named `local_<who>`, with no Claude transcript.
fn session(who: &str) -> Session {
    Session {
        id: id(who),
        claude: None,
    }
}

/// The line of the seat type `group`, its PRs waiting since each time, `unheld` of them with no holder.
fn line(role: &str, waiting: &[(&str, &str)], unheld: usize) -> Line {
    Line {
        roles: vec![role.to_owned()],
        waiting: waiting
            .iter()
            .map(|(url, time)| Wait {
                url: pull(url),
                since: at(time),
            })
            .collect(),
        unheld,
    }
}

/// Only a seat still waiting counts: one a member approved or sent back waits on no reviewer.
///
/// Break: count every seat whatever its state, and the approved developer seat and the auditor's changes stay listed.
#[test]
fn an_approved_or_sent_back_seat_is_not_waiting() {
    let case = Case::new();
    case.at("10:01").reviewed(URL, OLD, DEVELOPER_AND_AUDITOR);
    let both = vec![
        line("developer", &[(URL, "10:01")], 0),
        line("security-auditor", &[(URL, "10:01")], 0),
    ];
    assert_eq!(case.now().lines, both);
    case.at("10:05").verdict(
        "peer",
        Decision::Approve,
        (URL, OLD),
        DEVELOPER_AND_AUDITOR,
    );
    assert_eq!(
        case.now().lines,
        [line("security-auditor", &[(URL, "10:01")], 0)]
    );
    case.at("10:06").verdict(
        "security-auditor",
        Decision::Changes,
        (URL, OLD),
        DEVELOPER_AND_AUDITOR,
    );
    assert_eq!(case.now(), Queue::default());
}

/// A merge of main moves the head but not the wait: the merged head's seats wait since the first entry at the head it
/// carries.
///
/// Break: start the wait at the first entry at the head alone, and the merged head waits since 10:30.
#[test]
fn a_head_a_merge_of_main_carries_keeps_its_wait() {
    let case = Case::new();
    case.at("10:01").reviewed(URL, OLD, AUDITOR);
    case.at("10:30").reviewed(URL, MERGED, AUDITOR);
    assert_eq!(
        case.now().lines,
        [line("security-auditor", &[(URL, "10:01")], 0)]
    );
    let uncarried = case.queue(&Seating::default(), &mut NoCarry);
    assert_eq!(
        uncarried.lines,
        [line("security-auditor", &[(URL, "10:30")], 0)]
    );
}

/// GitHub does not tell what PR 9's head carries: the queue names that PR unread and still counts PR 10's seat.
///
/// Break: count the failed read as nothing carried, and the PR waits since 10:30; or fail the queue with it.
#[test]
fn a_pr_whose_carry_github_does_not_tell_is_unread_and_the_others_wait() {
    let case = Case::new().link(SECOND);
    case.at("10:01").reviewed(URL, OLD, AUDITOR);
    case.at("10:30").reviewed(URL, MERGED, AUDITOR);
    case.at("10:40").reviewed(SECOND, NEW, AUDITOR);
    let mut github = FakeGitHub::new();
    github.parents_fail = true;
    let known = Known::new(case.suite.root().join("known"));
    known.keep_parents(
        &REPO.parse().expect("a repo"),
        &NEW.parse().expect("a sha"),
        &[OLD.parse().expect("a sha")],
    );
    let mut carry = Carry::new(&github, known, Carry::monotonic());
    let queue = case.queue(&Seating::default(), &mut carry);
    assert_eq!(
        queue.lines,
        [line("security-auditor", &[(SECOND, "10:40")], 0)]
    );
    assert_eq!(queue.unread, [pull(URL)]);
}

/// The queue asks GitHub once for the bases of all its PRs. Break: leave `expect` out of `Queue::of`, and each head that
/// is a merge asks for its own.
#[test]
fn the_bases_of_all_prs_are_one_read() {
    let case = Case::new().link(SECOND);
    let known = Known::new(case.suite.root().join("known"));
    let parents = [OLD, NEW].map(|sha| sha.parse().expect("a sha"));
    known.keep_parents(
        &REPO.parse().expect("a repo"),
        &MERGED.parse().expect("a sha"),
        &parents,
    );
    let mut github = FakeGitHub::new();
    for url in [URL, SECOND] {
        case.at("10:01").reviewed(url, MERGED, AUDITOR);
        github.add(url, MERGED, &[]);
    }
    let mut carry = Carry::new(&github, known, Carry::monotonic());
    case.queue(&Seating::default(), &mut carry);
    assert_eq!(github.pulls(), 1);
}

/// A read ahead asks for several PRs at once: GitHub here compares only for two at the same time. Break: look one after
/// the other, and the first compare is asked alone.
#[test]
fn a_read_ahead_reads_several_prs_at_once() {
    let case = Case::new().link(SECOND);
    let (base, merges) = ("3".repeat(40), ["1", "2"].map(|digit| digit.repeat(40)));
    let mut github = FakeGitHub {
        compare_any: Some(Compare {
            files: Vec::new(),
            merge_base: String::new(),
        }),
        holds: [(REPO.to_owned(), base.clone(), format!("refs/heads/{TRUNK}"))].into(),
        together: vec![Together::new(vec![Read::Compare], 2)],
        ..FakeGitHub::new()
    };
    for (url, merge) in [URL, SECOND].into_iter().zip(&merges) {
        github.add(url, merge, &[]);
        github
            .parents_of
            .insert(merge.clone(), vec![OLD.into(), base.clone()]);
        case.reviewed(url, merge, AUDITOR);
    }
    let github = Arc::new(github);
    let store = ReadStore::folder(case.suite.root().join("tasks"));
    let carry = KeptCarry::new(
        github.clone(),
        Known::new(case.suite.root().join("known")),
        Carry::monotonic(),
    );
    carry.read_ahead(&store).expect("the tasks");
    let queue = carry
        .lend(|carry| Queue::read(&store, &StaffLimits::default(), carry, &|_| false));
    let queue = queue.expect("the queue");
    assert_eq!(queue.unread, []);
    assert_eq!(
        queue
            .lines
            .iter()
            .map(|line| line.waiting.len())
            .sum::<usize>(),
        2
    );
    let compare = Asked::Compare(REPO.to_owned(), base, merges[0].clone());
    assert_eq!(github.count(&compare), 1, "the first PR's head is compared");
}

/// The calls of a read ahead count for the part of the program that asks for it. Break: start its threads without their
/// part.
#[test]
fn a_read_ahead_counts_for_the_part_that_asks_for_it() {
    let case = Case::new();
    case.reviewed(URL, OLD, AUDITOR);
    let script = ScriptedGh::new(&[Answer::failed("gh: Not Found (HTTP 404)")]);
    let counts = Counts::default();
    let carry = KeptCarry::new(
        Arc::new(script.gh().counted_in(counts.clone())),
        Known::new(case.suite.root().join("known")),
        Carry::monotonic(),
    );
    let part = Part::route("next");
    part.clone()
        .does(|| carry.read_ahead(&case.store))
        .expect("the tasks");
    let parts: Vec<Part> = counts.take().into_keys().map(|asked| asked.part).collect();
    assert!(!parts.is_empty(), "GitHub is asked");
    assert!(parts.iter().all(|one| *one == part), "{parts:?}");
}

/// A read ahead that is not due yet leaves the store alone: here a file stands where the store was, which no read of it
/// takes. Break: read the tasks before [`KeptCarry::ahead`] says whether it is due.
#[test]
fn a_read_ahead_that_is_not_due_reads_no_task() {
    let case = Case::new();
    let now = Arc::new(Mutex::new(Duration::ZERO));
    let time = now.clone();
    let carry = KeptCarry::new(
        Arc::new(FakeGitHub::new()),
        Known::new(case.suite.root().join("known")),
        Box::new(move || *time.lock().expect("no panic")),
    );
    carry.read_ahead(&case.store).expect("the tasks");
    let folder = case.suite.root().join("tasks");
    fs::rename(&folder, case.suite.root().join("moved")).expect("the store moves");
    fs::write(&folder, "").expect("a file");
    carry.read_ahead(&case.store).expect("nothing is read");
    *now.lock().expect("no panic") = FRESH;
    assert!(
        carry.read_ahead(&case.store).is_err(),
        "a due one reads the store"
    );
}

/// A new head after a request for changes carries nothing, so its seats wait again from its own first entry.
///
/// Break: start the wait at the thread's first entry, and the auditor's seat waits since 10:01.
#[test]
fn a_new_head_after_changes_waits_from_its_own_first_entry() {
    let case = Case::new();
    case.at("10:01").reviewed(URL, OLD, AUDITOR);
    case.at("10:10")
        .verdict("security-auditor", Decision::Changes, (URL, OLD), AUDITOR);
    assert_eq!(case.now(), Queue::default());
    case.at("10:30").reviewed(URL, NEW, AUDITOR);
    assert_eq!(
        case.now().lines,
        [line("security-auditor", &[(URL, "10:30")], 0)]
    );
}

/// A merged PR waits on no one; reopened, its seats wait again as they did.
///
/// Break: fold settled PRs too, and the merged PR stays in the queue.
#[test]
fn a_merged_pr_leaves_the_queue_and_a_reopened_one_returns() {
    let case = Case::new();
    case.at("10:01").reviewed(URL, OLD, AUDITOR);
    case.at("10:20").settled(URL, PrState::Merged);
    assert_eq!(case.now(), Queue::default());
    case.at("10:40").settled(URL, PrState::Open);
    assert_eq!(
        case.now().lines,
        [line("security-auditor", &[(URL, "10:01")], 0)]
    );
}

/// Two PRs waiting on one seat type count two on its line, the older wait first, and the line with the oldest wait
/// comes first.
///
/// Break: keep the fold's order, or one line per PR, and PR 10's wait is not first.
#[test]
fn two_prs_waiting_on_one_seat_type_count_two_by_the_older_wait() {
    let case = Case::new().link(SECOND);
    case.at("10:05").reviewed(SECOND, NEW, AUDITOR);
    case.at("10:30").reviewed(URL, OLD, DEVELOPER_AND_AUDITOR);
    let lines = vec![
        line("security-auditor", &[(SECOND, "10:05"), (URL, "10:30")], 0),
        line("developer", &[(URL, "10:30")], 0),
    ];
    assert_eq!(case.now().lines, lines);
}

/// A seat type no member of the task holds and no standing member's position fills counts as unheld; a standing
/// member of its position holds it.
///
/// Break: count unheld seats by the task's members alone, and the standing engineer's seat stays unheld.
#[test]
fn a_seat_type_no_member_holds_counts_as_unheld() {
    let case = Case::new();
    case.at("10:01")
        .reviewed(URL, OLD, &[&["performance-engineer"]]);
    assert_eq!(
        case.now().lines,
        [line("performance-engineer", &[(URL, "10:01")], 1)]
    );
    let standing = Seating {
        sitters: vec![Sitter {
            session: id("perf-1"),
            name: "perf-1".to_owned(),
            position: "performance-engineer".to_owned(),
        }],
        limits: StaffLimits::default(),
    };
    let held = case.queue(&standing, &mut MainMerge);
    assert_eq!(
        held.lines,
        [line("performance-engineer", &[(URL, "10:01")], 0)]
    );
}

/// A done task's PRs wait on no one, whatever GitHub's word on them the store lacks.
///
/// Break: fold every task, and the done task's PR stays in the queue.
#[test]
fn a_done_tasks_prs_are_not_in_the_queue() {
    let case = Case::new();
    case.at("10:01").reviewed(URL, OLD, AUDITOR);
    case.at("11:00").done();
    assert_eq!(case.now(), Queue::default());
}
