//! Verdicts: a seat's typed review (`TypedSeat`), a since-read measured and
//! capped (`SinceRead`), an approve at the live head (`LiveHead`), no pass asked (`NoPass`), a verdict's message
//! (`VerdictWithMessage`) and the change `co pr diff` prints (`PrDiff`), and each refusal's words.

use std::{
    cell::Cell,
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs,
    os::unix::{
        ffi::OsStringExt,
        fs::symlink,
    },
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    slice,
    sync::LazyLock,
};

use co_core::{
    Assigned,
    Became,
    Body,
    Build,
    CompanyRoles,
    Config,
    Decision,
    Event,
    Fix,
    GateName,
    Globs,
    Group,
    Joined,
    Left,
    MANAGER,
    Mend,
    PathRule,
    PrCoworkers,
    PrJoined,
    PrLinked,
    PrOutside,
    PrRow,
    PrSettled,
    PrState,
    PullRequestRef,
    Scope,
    Severity,
    Sha,
    Subject,
    Tags,
    TakeSaid,
    Taken,
    Trigger,
    Verdict,
    VerdictAct,
};
use co_fixtures::{
    Prepared,
    Suite,
    account,
    assert_alike,
    github::{
        FakeGitHub,
        Repo as _,
        opened,
    },
    name,
    store::{
        command,
        repository,
    },
    tasks::{
        BASE_TIP,
        HEAD,
        REPO,
        TaskFolder,
        URL,
        commit_id,
        numbered,
        pull,
        subject,
        verdict_of,
    },
};
use co_github::{
    Carry,
    CarryError,
    PullRequest,
};
use co_review::{
    change::Checkout,
    company::{
        Company,
        CompanyError,
    },
    diff::{
        self,
        DiffAsk,
        Whole,
    },
    findings::Findings,
    holds::Untold,
    live::{
        AtHead,
        Live,
        Read,
        Reads,
    },
    verdict::{
        Judgment,
        Word,
    },
};
use co_store::{
    log::LogRow as _,
    roster::{
        Began,
        CLAUDE,
        Change,
        FOLDER,
        Holds,
        Session,
    },
    store::StoreError,
    task::{
        Carries,
        Entry,
        NoCarry,
        NoReviews,
        Of,
        Task,
        Tasks,
        Voice,
    },
};

use co_ledger::{
    Signature,
    decisions::{
        Ends,
        Ledger,
        Level,
        Reach,
    },
};

use crate::{
    decided::Decided as _,
    findings::{
        AnswerDoc,
        Doc,
        FIXED,
        Found,
        Judged,
        KEPT,
        OPEN,
        SMALL,
    },
    fixture::{
        HOLDS_TOKEN,
        LATER,
        Outcome,
        Refused,
        Runs,
        Tree,
        member,
        token,
    },
};

mod answered;
mod back;
mod handed;
mod lifts;
mod lock;

/// An older commit of the PR.
const OLD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
/// [`HEAD`] as a verdict names it.
static AT_HEAD: LazyLock<Sha> = LazyLock::new(|| commit_id(HEAD));
/// The PR's thread file.
const THREAD: &str = concat!("threads/", account!(), "-", name!(), "-9.md");

/// A task with the seats `reviews.toml` lists staffed, the build and its config.
struct Bench {
    folder: TaskFolder,
    build: Build,
    config: Config,
    task: String,
    /// PR 9, as a verdict names it.
    nine: Subject,
    github: FakeGitHub,
    written: Cell<usize>,
}

impl Bench {
    /// The staffed task under the shipped seats.
    fn shipped() -> Outcome<Bench> {
        Bench::at(Build::compiled(), TaskFolder::open())
    }

    /// The staffed task under `seats`, a build whose `reviews.toml` lists them and every other file is the shipped
    /// one.
    fn seated(seats: &[&str]) -> Outcome<Bench> {
        let folder = TaskFolder::open();
        let shipped = Build::compiled();
        let root = folder.suite().root().join("build");
        fs::create_dir_all(&root)?;
        for entry in fs::read_dir(shipped.path())? {
            let entry = entry?;
            if entry.file_name() != "reviews.toml" {
                symlink(entry.path(), root.join(entry.file_name()))?;
            }
        }
        symlink(
            shipped.path().join("..").join(".claude"),
            folder.suite().root().join(".claude"),
        )?;
        let seats: Vec<String> = seats.iter().map(|seat| format!("{seat:?}")).collect();
        fs::write(
            root.join("reviews.toml"),
            format!("roles = [{}]\n", seats.join(", ")),
        )?;
        Bench::at(Build::at(root), folder)
    }

    /// Its build's limits are `text` from now on, in a file of its own: the one it opened with is a link to the sample's.
    fn limits(&self, text: &str) -> Outcome {
        let path = self.build.path().join("limits.toml");
        fs::remove_file(&path)?;
        Ok(fs::write(path, text)?)
    }

    /// The staffed task under `seats`, whose member `local_<key>` left the staff for `local_new` under its name,
    /// `dev-1`.
    fn replaced(seats: &[&str], key: &str) -> Outcome<Bench> {
        let bench = Bench::seated(seats)?;
        for session in [member(key).id, "local_new".to_owned()] {
            bench.hire(&session, "dev-1", "developer", CLAUDE)?;
        }
        Ok(bench)
    }

    /// [`Bench::replaced`], and `local_new` with the conversation that member joined the task with.
    fn taken_up(seats: &[&str], key: &str) -> Outcome<(Bench, Session)> {
        let bench = Bench::replaced(seats, key)?;
        let claude = "claude-before".to_owned();
        let joined = Joined {
            claude_session: claude.clone(),
        };
        bench
            .folder
            .append(&bench.task, &member(key), joined.into(), None)?;
        let id = "local_new".to_owned();
        let claude = Some(claude);
        Ok((bench, Session { id, claude }))
    }

    fn at(build: Build, folder: TaskFolder) -> Outcome<Bench> {
        let config = Config::load(&build)?;
        let task = folder.staffed().id;
        let mut github = FakeGitHub::new();
        github.add(URL, HEAD, &["build/co/task.py"]);
        Ok(Bench {
            folder,
            build,
            config,
            task,
            nine: subject(URL),
            github,
            written: Cell::new(0),
        })
    }

    /// The company as `session` acts through it, with no GitHub to carry verdicts.
    fn as_session(&self, session: Session) -> Company<'_> {
        Company {
            config: &self.config,
            build: &self.build,
            store: self.folder.store(),
            conversation: Box::new(Runs::logged(session.id.clone())),
            session,
            carry: Box::new(None::<Carry<'_>>),
            holds: Box::new(Untold),
            lints: Box::new(Untold),
            tests: Box::new(Untold),
            questions: Box::new(Untold),
            stages: Box::new(Untold),
            moves: Box::new(Untold),
        }
    }

    /// The company as the member `key` acts through it.
    fn co(&self, key: &str) -> Company<'_> {
        self.as_session(member(key))
    }

    /// The company as the member `key` acts through it, GitHub's verdicts carried by `carry`.
    fn carried<'b>(
        &'b self,
        key: &str,
        carry: Box<dyn Carries<Error = CarryError> + 'b>,
    ) -> Company<'b> {
        Company {
            carry,
            ..self.co(key)
        }
    }

    /// A verdict on PR 9 at [`HEAD`] naming nothing else.
    fn ask(&self) -> Judgment<'_> {
        Judgment {
            task_id: &self.task,
            subject: &self.nine,
            decision: None,
            sha: Some(&AT_HEAD),
            checks: &[],
            note: "",
            on_behalf: None,
            name: "",
            text: None,
            live: None,
            typed: None,
            words: &[],
            judged: &[],
            answers: &[],
            clone: None,
            taken: None,
            rounds: &[],
            from_summary: false,
            reading: &[],
            tasks: None,
        }
    }

    /// A plain approve of PR 9 at [`HEAD`], noted `read`.
    fn approve(&self) -> Judgment<'_> {
        Judgment {
            decision: Some(Decision::Approve),
            note: "read",
            ..self.ask()
        }
    }

    /// The PR as the fake GitHub answers for a record at `sha`, as `co verdict --sha` reads it.
    fn live(&self, sha: &Sha) -> Option<Live> {
        let reads = Reads {
            github: &self.github,
            config: &self.config,
            approvals: &NoReviews,
        };
        Live::read(&reads, &pr(), Some(sha))
    }

    /// `co verdict` by `key` with `asked`, GitHub answering for its sha.
    fn verdict(&self, key: &str, asked: Judgment<'_>) -> Result<Task, CompanyError> {
        let live = asked.sha.and_then(|sha| self.live(sha));
        self.co(key).verdict(&Judgment {
            live: live.as_ref(),
            ..asked
        })
    }

    /// `doc` as the findings file a seat writes.
    fn typed(&self, doc: &Doc<'_>) -> Outcome<Findings> {
        let n = self.written.replace(self.written.get() + 1);
        let path = self
            .folder
            .suite()
            .root()
            .join(format!("findings-{n}.json"));
        fs::write(&path, serde_json::to_string(doc)?)?;
        Ok(Findings::load(&path)?)
    }

    /// The PR's thread as written.
    fn thread(&self) -> String {
        fs::read_to_string(self.folder.root().join(&self.task).join(THREAD))
            .unwrap_or_default()
    }

    /// The task as stored.
    fn load(&self) -> Outcome<Task> {
        Ok(self.folder.store().load(&self.task)?)
    }

    /// `body` appended by the manager.
    fn by_manager(&self, body: impl Into<Body>) -> Outcome {
        self.folder
            .append(&self.task, &member("manager"), body.into(), None)?;
        Ok(())
    }

    /// `name` hired onto the staff as `role` under `session`, in `harness`.
    fn hire(&self, session: &str, name: &str, role: &str, harness: &str) -> Outcome {
        let hired = Change::Hired {
            at: "2026-12-17T10:00:00+00:00".parse()?,
            session: session.to_owned(),
            name: name.to_owned(),
            role: role.to_owned(),
            harness: harness.to_owned(),
        };
        let line = hired.line()?;
        self.folder
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))?;
        Ok(())
    }

    /// The positions whose review of PR 9 at `sha` counts: the author's self-review is none.
    fn reviews(&self, sha: &str) -> Outcome<Vec<String>> {
        let task = self.load()?;
        let mut carry = NoCarry;
        let mut turns = task.turns(&mut carry);
        let Ok(reviews) = turns.reviews(&pull(URL), Some(&commit_id(sha)));
        Ok(reviews.keys().map(|role| (*role).to_owned()).collect())
    }

    /// `who` takes a row of a new task, which then goes into PR 9.
    fn joins_by_another_task(&self, who: &str) -> Outcome {
        let by = member(who);
        let other = self.folder.create("Roofs", &member("manager")).id;
        let taken = Taken {
            role: "developer".to_owned(),
            member: by.id.clone(),
            name: who.to_owned(),
            row: "Roof".to_owned(),
            repos: vec![REPO.to_owned()],
            word: None,
            leaves: None,
            said: TakeSaid::default(),
        };
        let joined = PrJoined {
            url: pull(URL).into(),
            rows: vec!["Roof".to_owned()],
        };
        for body in [Body::from(taken), joined.into()] {
            self.folder.append(&other, &by, body, None)?;
        }
        Ok(())
    }

    /// The decision standing at `sha` for `member` in `role`, as the merge reads it: among all tasks.
    fn ballot(&self, sha: &str, member: &str, role: &str) -> Outcome<Option<Decision>> {
        let listing = self.folder.store().tasks()?;
        let task = listing.task_of(&subject(URL)).ok_or("no task links it")?;
        let mut carry = NoCarry;
        let mut turns = task.turns(&mut carry);
        let Ok(ballots) = turns.ballots(&subject(URL), Some(&commit_id(sha)), None);
        let given = ballots.everyones();
        let mut given = given.filter(|((voice, _), _)| voice.member == member);
        let of_role = given.find(|((_, position), _)| *position == role);
        Ok(of_role.map(|(_, verdict)| verdict.decision))
    }
}

/// Breaks: record the verdict without its writer's limit, and it stands for the developer the merge needs; or read the
/// limits on the author's own pull request too, and nothing there is self-reviewed.
#[test]
fn a_member_that_takes_no_reviews_fills_no_review_seat() -> Outcome {
    let bench = Bench::seated(&[])?;
    let limited = |member: &str| {
        format!(
            "[[limit]]\nmember = \"{member}\"\nnever = \"reviews\"\nreason = \"a word\"\n"
        )
    };
    let limits = limited("dev-7") + &limited("dev-9");
    bench.limits(&limits)?;
    bench.hire("local_developer", "dev-7", "developer", CLAUDE)?;
    bench.hire("local_dev-8", "dev-8", "developer", CLAUDE)?;
    bench.hire("local_dev-9", "dev-9", "developer", CLAUDE)?;
    let limit = Some("takes no reviews (a word)".to_owned());
    for (who, decision, beside, stands) in [
        ("dev-9", Decision::Approve, &limit, None),
        ("dev-9", Decision::Changes, &limit, None),
        ("dev-8", Decision::Approve, &None, Some(Decision::Approve)),
        (
            "developer",
            Decision::Approve,
            &None,
            Some(Decision::Approve),
        ),
    ] {
        let asked = Judgment {
            decision: Some(decision),
            ..bench.approve()
        };
        let task = bench.verdict(who, asked)?;
        let given = task.on_pr().pop().ok_or("no verdict")?;
        assert_eq!((given.decision, &given.beside), (decision, beside), "{who}");
        assert_eq!(
            bench.ballot(HEAD, &format!("local_{who}"), "developer")?,
            stands,
            "{who}"
        );
    }
    Ok(())
}

/// Breaks: read the author and the hand-overs alone, and the approve of who took a joined row fills the developer's seat;
/// or keep the one it gave before its row went in.
#[test]
fn who_took_a_row_that_the_request_carries_fills_no_review_seat() -> Outcome {
    let bench = Bench::seated(&[])?;
    bench.limits("")?;
    let takes = |who: &str, row: &str| {
        bench.by_manager(Taken {
            role: "developer".to_owned(),
            member: format!("local_{who}"),
            name: who.to_owned(),
            row: row.to_owned(),
            repos: vec![REPO.to_owned()],
            word: None,
            leaves: None,
            said: TakeSaid::default(),
        })
    };
    let approves = |who: &str| -> Outcome<_> {
        let task = bench.verdict(who, bench.approve())?;
        let given = task.on_pr().pop().ok_or("no verdict")?;
        Ok(given.beside)
    };
    let stands = |who: &str| bench.ballot(HEAD, &format!("local_{who}"), "developer");
    for who in ["dev-7", "dev-8"] {
        bench.hire(&format!("local_{who}"), who, "developer", CLAUDE)?;
    }
    takes("dev-7", "Menu")?;
    takes("dev-8", "Other")?;
    assert_eq!(approves("dev-7")?, None);
    assert_eq!(stands("dev-7")?, Some(Decision::Approve));

    bench.by_manager(PrRow {
        url: pull(URL).into(),
        row: "Menu".to_owned(),
        beside: vec!["Head".to_owned()],
    })?;
    assert_eq!(stands("dev-7")?, None, "given before the row went in");
    assert_eq!(approves("dev-7")?.as_deref(), Some("wrote a part of it"));
    assert_eq!(stands("dev-7")?, None);
    let reviewer = bench.load()?.is_reviewer(&pull(URL), "local_dev-7");
    assert!(!reviewer, "it may go on with the request as its author");
    assert_eq!(approves("dev-8")?, None, "its row is in another request");
    assert_eq!(stands("dev-8")?, Some(Decision::Approve));

    bench.by_manager(PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    })?;
    takes("dev-8", "Menu")?;
    assert_eq!(
        stands("dev-8")?,
        Some(Decision::Approve),
        "a take after the merge is of what comes next"
    );
    Ok(())
}

/// Breaks: record what an author says from the conversation of its work as a review, or its review as its self-review; let a
/// self-review judge what the review found; count the review where the author goes back to its
/// work; or go by the staff log where the command runs in another conversation.
#[test]
fn an_author_works_reviews_apart_and_goes_back_to_its_work() -> Outcome {
    let bench = Bench::seated(&["developer"])?;
    bench.limits("")?;
    let author = "local_developer";
    bench.hire(author, "dev-1", "developer", CLAUDE)?;
    let runs = |conversation: &str, actions: &[&str]| -> Outcome {
        let at = "2026-12-17T10:00:00+00:00".parse()?;
        let began = Change::Began(Began {
            at,
            session: author.to_owned(),
            conversation: conversation.to_owned(),
            empty: true,
        });
        let actions = actions.iter().map(|action| action.parse());
        let holds = Change::Holds(Holds {
            at,
            session: author.to_owned(),
            conversation: conversation.to_owned(),
            actions: actions.collect::<Result<_, _>>()?,
            begun: true,
            given: Vec::new(),
        });
        for change in [began, holds] {
            let line = change.line()?;
            let store = bench.folder.store();
            store.log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))?;
        }
        Ok(())
    };
    let gives = |doc: &Doc<'_>| -> Outcome<Verdict> {
        let typed = bench.typed(doc)?;
        let asked = Judgment {
            typed: Some(&typed),
            ..bench.ask()
        };
        let task = bench.verdict("developer", asked)?;
        Ok(task.on_pr().pop().ok_or("no verdict")?)
    };
    let missing = || -> Outcome<Option<Decision>> {
        let task = bench.load()?;
        let mut carry = NoCarry;
        let Ok(reviews) = task.turns(&mut carry).reviews(&pull(URL), Some(&AT_HEAD));
        Ok(reviews.get("developer").map(|given| given.decision))
    };
    let work = format!("developer/work/{}/Menu", bench.task);
    let review = "developer/review/ada/company#9";

    runs("c-work", &[&work])?;
    let own = gives(&Doc::of("approve", &[]))?;
    assert_eq!(own.act, Some(VerdictAct::Work));
    assert_eq!(missing()?, None, "a self-review fills no seat");
    let early = bench
        .co("developer")
        .too_early(bench.task.as_str(), &pull(URL), None)?;
    assert!(early.is_none(), "the work is reviewed before it is ready");

    runs("c-review", &[review])?;
    let early = bench
        .co("developer")
        .too_early(bench.task.as_str(), &pull(URL), None)?;
    assert!(early.is_some(), "a draft waits as for any peer");
    let changes = gives(&Doc::of("changes", &[KEPT]))?;
    assert_eq!(
        (changes.act, changes.beside),
        (Some(VerdictAct::Review), None)
    );
    assert_eq!(missing()?, Some(Decision::Changes));

    runs("c-work", &[&work])?;
    let task = bench.load()?;
    assert_eq!(task.faults_to_answer(&pull(URL)).len(), 1);
    let judges = gives(&Doc::of("approve", &[]).after(&[FIXED]));
    assert!(
        judges.is_err(),
        "the work does not end what the review found"
    );
    assert_eq!(missing()?, Some(Decision::Changes));

    runs("c-review", &[review])?;
    gives(&Doc::of("approve", &[]).after(&[FIXED]))?;
    assert_eq!(missing()?, Some(Decision::Approve));

    // Nobody wrote down that the chat went back to its work.
    let live = bench.live(&AT_HEAD);
    let typed = bench.typed(&Doc::of("approve", &[]))?;
    let runs = Runs(Session {
        id: author.to_owned(),
        claude: Some("c-work".to_owned()),
    });
    let mut co = Company {
        conversation: Box::new(runs),
        ..bench.co("developer")
    };
    let task = co.verdict(&Judgment {
        live: live.as_ref(),
        typed: Some(&typed),
        ..bench.ask()
    })?;
    let given = task.on_pr().pop().ok_or("no verdict")?;
    assert_eq!(given.act, Some(VerdictAct::Work));
    Ok(())
}

/// Breaks, each in turn: forget who took a row once they let go of it, and their approve fills the developer's seat for
/// their own code; take the session that wrote the line for them, where `co` gave the row back; or count a row that they
/// took after the merge.
#[test]
fn who_let_go_of_a_row_that_the_request_carries_fills_no_review_seat() -> Outcome {
    let bench = Bench::seated(&[])?;
    bench.limits("")?;
    let takes = |who: &str| {
        bench.by_manager(Taken {
            role: "developer".to_owned(),
            member: format!("local_{who}"),
            name: who.to_owned(),
            row: "Menu".to_owned(),
            repos: vec![REPO.to_owned()],
            word: None,
            leaves: None,
            said: TakeSaid::default(),
        })
    };
    let given_back = |who: &str| {
        bench.by_manager(Left {
            name: who.to_owned(),
            row: "Menu".to_owned(),
            waits: Vec::new(),
            branch: None,
            done: String::new(),
            left: String::new(),
            tried: String::new(),
            known: String::new(),
            changes: String::new(),
            because: Some("nothing came of it for a day".to_owned()),
            back: None,
            handed_on: BTreeMap::new().into(),
        })
    };
    let stands = |who: &str| bench.ballot(HEAD, &format!("local_{who}"), "developer");
    for who in ["dev-7", "dev-8"] {
        bench.hire(&format!("local_{who}"), who, "developer", CLAUDE)?;
    }
    takes("dev-7")?;
    bench.by_manager(PrRow {
        url: pull(URL).into(),
        row: "Menu".to_owned(),
        beside: Vec::new(),
    })?;
    given_back("dev-7")?;
    let task = bench.verdict("dev-7", bench.approve())?;
    let given = task.on_pr().pop().ok_or("no verdict")?;
    assert_eq!(given.beside.as_deref(), Some("wrote a part of it"));
    assert_eq!(stands("dev-7")?, None);

    bench.verdict("dev-8", bench.approve())?;
    bench.by_manager(PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    })?;
    takes("dev-8")?;
    given_back("dev-8")?;
    assert_eq!(stands("dev-8")?, Some(Decision::Approve));
    Ok(())
}

/// Break: ask the request's own task alone, and the approve fills the developer's seat.
#[test]
fn who_joined_a_row_of_another_task_fills_no_review_seat() -> Outcome {
    let bench = Bench::seated(&[])?;
    bench.limits("")?;
    bench.hire("local_dev-7", "dev-7", "developer", CLAUDE)?;
    bench.joins_by_another_task("dev-7")?;
    let task = bench.verdict("dev-7", bench.approve())?;
    let given = task.on_pr().pop().ok_or("no verdict")?;
    assert_eq!(given.beside.as_deref(), Some("wrote a part of it"));
    assert_eq!(bench.ballot(HEAD, "local_dev-7", "developer")?, None);
    Ok(())
}

/// Break: ask the request's own task alone for who wrote a part, and a verdict given before the row of another task went in
/// stands: an approve fills the seat, and a `changes` holds the merge though its giver approves later.
#[test]
fn a_verdict_before_a_row_of_another_task_went_in_counts_no_more() -> Outcome {
    let mut stand = Vec::new();
    for decision in [Decision::Approve, Decision::Changes] {
        let bench = Bench::seated(&[])?;
        bench.limits("")?;
        bench.hire("local_dev-7", "dev-7", "developer", CLAUDE)?;
        let given = Judgment {
            decision: Some(decision),
            ..bench.approve()
        };
        bench.verdict("dev-7", given)?;
        let stands = || bench.ballot(HEAD, "local_dev-7", "developer");
        assert_eq!(stands()?, Some(decision), "before the row went in");
        bench.joins_by_another_task("dev-7")?;
        if decision == Decision::Changes {
            let task = bench.verdict("dev-7", bench.approve())?;
            let last = task.on_pr().pop().ok_or("no verdict")?;
            assert_eq!(last.beside.as_deref(), Some("wrote a part of it"));
        }
        stand.push(stands()?);
    }
    assert_eq!(stand, [None, None], "an approve, a `changes`");
    Ok(())
}

/// PR 9's verdicts as a task holds them.
trait OnPr9 {
    /// The verdicts on PR 9, oldest first.
    fn on_pr(&self) -> Vec<Verdict>;

    /// The commit and review groups of each verdict on PR 9, oldest first.
    fn recorded(&self) -> Vec<(Option<Sha>, Vec<Group>)> {
        self.on_pr()
            .into_iter()
            .map(|v| (v.sha, v.required.to_vec()))
            .collect()
    }
}

impl OnPr9 for Task {
    fn on_pr(&self) -> Vec<Verdict> {
        self.thread(&subject(URL))
            .into_iter()
            .filter_map(|entry| entry.verdict().cloned())
            .collect()
    }
}

/// The PR open at a head that requires no group, changing `files` over the base tip `base`.
fn live_at(files: &[&str], base: Option<&str>) -> Live {
    Live {
        head: commit_id(HEAD),
        base: Some("main".to_owned()),
        state: PrState::Open,
        draft: false,
        read: Read::Head(AtHead {
            required: Default::default(),
            base_sha: base.map(commit_id),
            files: files.iter().map(|&file| file.to_owned()).collect(),
        }),
    }
}

/// PR 9.
fn pr() -> PullRequestRef {
    URL.parse().expect("a PR link")
}

// TypedSeat: a seat's review is typed fields, at the live head, from no run.

#[test]
fn a_seat_records_typed_fields_with_no_run_file() -> Outcome {
    let bench = Bench::seated(&["developer"])?;
    let typed = bench.typed(&Doc::of("changes", &[KEPT]))?;
    let task = bench.verdict(
        "peer",
        Judgment {
            typed: Some(&typed),
            ..bench.ask()
        },
    )?;
    assert!(bench.thread().contains(
        "1. drops the row.\n   Where: build/co/task.py:3\n   Severity: medium\n   Mend: now\n   Trigger: realistic\n   Fix: small\n   Rule: none\n\n\
         Components:\n- `task.py`'s callers: held because the change reaches none. (`build/co/task.py:3`)"
    ));
    let [verdict] = task.on_pr().try_into().map_err(|_| "one verdict")?;
    let tags = Tags {
        place: "build/co/task.py:3".into(),
        severity: Some(Severity::Medium),
        mend: Some(Mend::Now),
        goes_out: None,
        trigger: Trigger::Realistic,
        fix: Fix::Small,
        rule: "none".into(),
        text: "drops the row.".into(),
    };
    assert_eq!(
        (verdict.decision, verdict.findings.clone(), verdict.read),
        (Decision::Changes, vec![tags], Some(Scope::Whole))
    );
    let line = Event {
        at: "2026-12-17T00:00:00+00:00".parse().expect("a moment"),
        session: "local_peer".into(),
        body: verdict.clone().into(),
    }
    .to_json()?;
    let back = Event::from_json(&line)?.ok_or("a verdict line")?;
    assert_alike!(back.body, verdict.into());
    Ok(())
}

/// A verdict whose note, message or finding holds a credential records nothing. Breaks, each red on its own: drop the
/// check of the note, of the message, or of the text the findings render to.
#[test]
fn a_verdict_that_holds_a_credential_is_refused_wherever_it_stands() -> Outcome {
    let bench = Bench::seated(&["developer"])?;
    let told = format!("read with {}", token());
    let noted = Judgment {
        note: &told,
        ..bench.approve()
    };
    assert_eq!(
        bench.verdict("peer", noted).refused(),
        HOLDS_TOKEN,
        "in the note"
    );
    let messaged = Judgment {
        text: Some(&told),
        ..bench.approve()
    };
    assert_eq!(
        bench.verdict("peer", messaged).refused(),
        HOLDS_TOKEN,
        "in the message"
    );
    let found = Found {
        text: &told,
        ..KEPT
    };
    let typed = bench.typed(&Doc::of("changes", &[found]))?;
    let reviewed = Judgment {
        typed: Some(&typed),
        ..bench.ask()
    };
    assert_eq!(
        bench.verdict("peer", reviewed).refused(),
        HOLDS_TOKEN,
        "in a finding"
    );
    assert!(bench.load()?.on_pr().is_empty());
    assert_eq!(bench.thread(), "");
    Ok(())
}

#[test]
fn each_shipped_seat_in_claude_code_is_refused_a_typed_review_and_the_manager_holds_none()
-> Outcome {
    let bench = Bench::shipped()?;
    for role in ["performance-engineer", "release-operator"] {
        bench.by_manager(Assigned {
            role: role.into(),
            member: format!("local_{role}"),
            name: format!("dry-{role}"),
            repo: None,
            reviews: String::new(),
        })?;
    }
    for role in [
        "developer",
        "architect",
        "security-auditor",
        "performance-engineer",
        "release-operator",
        "team-lead",
    ] {
        let key = if role == "developer" { "peer" } else { role };
        let done = bench.verdict(
            key,
            Judgment {
                decision: Some(Decision::Approve),
                note: "read",
                ..bench.ask()
            },
        );
        assert_eq!(
            done.refused(),
            format!(
                "the {role} review is typed fields: write them to a file and record `co verdict {} {URL} --sha {HEAD} \
                 --findings <file.json>` (`co pr diff {URL}` prints the change)",
                bench.task
            )
        );
    }
    assert!(!bench.build.seats()?.iter().any(|seat| seat == "manager"));
    Ok(())
}

#[test]
fn the_author_s_self_review_and_a_seat_in_another_harness_record_typed_text() -> Outcome {
    let bench = Bench::shipped()?;
    bench.hire("local_developer", "dev-x", "developer", "codex")?;
    bench.hire("local_team-lead", "lead-x", "team-lead", "codex")?;
    let plain = |decision, note| Judgment {
        decision: Some(decision),
        note,
        ..bench.ask()
    };
    bench.verdict("developer", plain(Decision::Approve, "self"))?;
    bench.verdict("team-lead", plain(Decision::Changes, "read"))?;
    Ok(())
}

/// Breaks: take the author's own review as a plain approve, and a fault that they name in its text is no finding; or let
/// their approve leave a finding open that costs more than a little.
#[test]
fn an_author_s_own_review_in_claude_code_names_its_findings() -> Outcome {
    let bench = Bench::shipped()?;
    bench.hire("local_developer", "dev-x", "developer", CLAUDE)?;
    let refused = bench.verdict("developer", bench.approve()).refused();
    assert!(
        refused.starts_with("the developer review is typed fields"),
        "{refused}"
    );
    let gives = |doc: &Doc<'_>| -> Outcome<String> {
        let typed = bench.typed(doc)?;
        let asked = Judgment {
            typed: Some(&typed),
            ..bench.ask()
        };
        Ok(bench.verdict("developer", asked).refused())
    };
    assert_ne!(gives(&Doc::of("approve", &[KEPT]))?, "");
    assert_eq!(gives(&Doc::of("approve", &[SMALL]))?, "");
    assert_eq!(bench.load()?.open_findings(&pull(URL)).len(), 1);
    Ok(())
}

/// Breaks: ask the author's own approve to end what a reviewer raised; or a reviewer's to end what the author raised.
#[test]
fn the_author_and_a_reviewer_of_its_position_answer_each_for_their_own_findings()
-> Outcome {
    for (raises, approves) in [("peer", "developer"), ("developer", "peer")] {
        let bench = Bench::shipped()?;
        bench.hire("local_developer", "dev-x", "developer", CLAUDE)?;
        let gives = |key: &str, doc: &Doc<'_>| -> Outcome<String> {
            let typed = bench.typed(doc)?;
            let asked = Judgment {
                typed: Some(&typed),
                ..bench.ask()
            };
            Ok(bench.verdict(key, asked).refused())
        };
        assert_eq!(gives(raises, &Doc::of("changes", &[KEPT]))?, "");
        let mut approve = Doc::of("approve", &[]);
        let given = bench.load()?.verdicts().next_back().ok_or("a verdict")?.at;
        let given = given.to_string();
        if approves == "developer" {
            approve.answered.push(AnswerDoc {
                by: "dry-peer",
                given: &given,
                finding: 1,
                commit: None,
                test: None,
                stays: Some("the row is written again at the next start"),
            });
        }
        assert_eq!(gives(approves, &approve)?, "", "{raises}");
        assert_eq!(bench.load()?.open_findings(&pull(URL)).len(), 1);
    }
    Ok(())
}

/// Breaks: let a decision for the whole repository or the company leave a finding as it is, though it says nothing of the
/// request; refuse one for a single act that links it; or ask for the repair though the owner's decision for this task leaves
/// it.
#[test]
fn a_finding_is_left_as_it_is_by_a_decision_that_reaches_the_request() -> Outcome {
    let bench = Bench::shipped()?;
    let whole = |task: &str| -> Outcome<Reach> {
        let level = Level::Task {
            task: task.parse()?,
            rows: Vec::new(),
        };
        Ok(Reach::of(level, Ends::Task)?)
    };
    let company = |ends| Reach::of(Level::Company, ends);
    let repo = Level::Repository(pull(URL).repo);
    let named = format!("the finding on {URL} stays");
    bench.folder.store().root().decide(
        &bench.task,
        &[
            ("P-0001", "it stays", Some(whole(&bench.task)?)),
            ("P-0002", "it stays", Some(whole("T-0009")?)),
            ("P-0003", "it stays", Some(Reach::of(repo, Ends::Replaced)?)),
            ("P-0004", "it stays", Some(company(Ends::Replaced)?)),
            ("P-0005", "it stays", Some(company(Ends::Used)?)),
            ("P-0006", &named, Some(company(Ends::Used)?)),
            ("P-0007", &named, Some(company(Ends::Replaced)?)),
        ],
    )?;
    let gives = |doc: &Doc<'_>| -> Outcome<String> {
        let typed = bench.typed(doc)?;
        let asked = Judgment {
            typed: Some(&typed),
            ..bench.ask()
        };
        Ok(bench.verdict("security-auditor", asked).refused())
    };
    let left_by = |id| {
        Doc::of("approve", &[]).after(&[Judged {
            decision: Some(id),
            ..OPEN
        }])
    };
    for id in ["P-0006", "P-0007"] {
        assert_eq!(gives(&Doc::of("changes", &[KEPT]))?, "", "{id}");
        assert_eq!(gives(&left_by(id))?, "", "{id}");
    }
    assert_eq!(gives(&Doc::of("changes", &[KEPT]))?, "");
    for id in ["P-0002", "P-0003", "P-0004", "P-0005"] {
        let refused = gives(&left_by(id))?;
        let start = format!("{id} leaves no finding on");
        assert!(refused.starts_with(&start), "{refused}");
    }
    assert_eq!(gives(&left_by("P-0001"))?, "");
    let task = bench.load()?;
    assert!(task.open_findings(&pull(URL)).is_empty());
    let ended = task.verdicts_of(
        &pull(URL),
        Voice::review("local_security-auditor"),
        &"security-auditor".into(),
    );
    let became = ended.last().map(|last| last.judged[0].became.clone());
    assert_eq!(became, Some(Became::Decided("P-0001".parse()?)));
    Ok(())
}

/// A verdict on a PR GitHub reports closed records the settle once: the next verdict finds it recorded. Break: compare
/// no recorded state, and every verdict on the closed PR appends another settle.
#[test]
fn a_verdict_on_a_pr_github_reports_closed_records_the_settle_once() -> Outcome {
    let mut bench = Bench::seated(&[])?;
    bench.github.prs.get_mut(URL).ok_or("the PR")?.state = PrState::Closed;
    let plain = |decision, note| Judgment {
        decision: Some(decision),
        note,
        ..bench.ask()
    };
    bench.verdict("developer", plain(Decision::Approve, "self"))?;
    let task = bench.verdict("team-lead", plain(Decision::Changes, "read"))?;
    let settles: Vec<PrState> = task
        .events
        .iter()
        .filter_map(|event| match &event.body {
            Body::PrSettled(settled) => Some(settled.state),
            _ => None,
        })
        .collect();
    assert_eq!(settles, [PrState::Closed]);
    Ok(())
}

/// Break: settle a coworker's merged request at the first verdict after it and say nothing of its review, and nobody else reads it.
#[test]
fn a_verdict_on_a_coworkers_merged_pr_leaves_its_other_seats_open() -> Outcome {
    let mut bench = Bench::seated(&[])?;
    bench.github.prs.get_mut(URL).ok_or("the PR")?.state = PrState::Merged;
    let outside = PrOutside {
        url: pull(URL),
        author: "ada".to_owned(),
    };
    let theirs = PrCoworkers { url: pull(URL) };
    for body in [Body::from(outside), theirs.into()] {
        bench
            .folder
            .append(&bench.task, &member("developer"), body, None)?;
    }
    let read = Judgment {
        decision: Some(Decision::Approve),
        note: "read",
        ..bench.ask()
    };
    let task = bench.verdict("team-lead", read)?;
    assert_eq!(task.goes_on(&pull(URL)), Some(&*AT_HEAD));
    assert_eq!(task.recorded_state(&pull(URL)), PrState::Merged);
    Ok(())
}

/// Breaks: keep what the link said once the files say otherwise, and code pushed to a design leaves its row open for ever,
/// or a design that lost its code ends the row.
#[test]
fn the_files_at_the_last_verdict_say_whether_a_merge_ends_the_row() -> Outcome {
    let (design, code) = ("designs/T-0001-Menu/design.md", "src/menu.rs");
    let ends = [
        ([&[design][..], &[design, code]], true),
        ([&[design, code], &[design]], false),
    ];
    for (heads, ended) in ends {
        let mut bench = Bench::seated(&[])?;
        bench.config.routing.paths.push(PathRule {
            repo: REPO.to_owned(),
            globs: Globs::new(vec!["designs/**".to_owned()])?,
            importance: "design".to_owned(),
        });
        let taken = Taken {
            role: "developer".to_owned(),
            member: member("developer").id,
            name: "dev-1".to_owned(),
            row: "Menu".to_owned(),
            repos: Vec::new(),
            word: None,
            leaves: None,
            said: TakeSaid::default(),
        };
        let of_row = PrRow {
            url: pull(URL).into(),
            row: "Menu".to_owned(),
            beside: Vec::new(),
        };
        let author = member("developer");
        for body in [taken.into(), of_row.into()] {
            bench.folder.append(&bench.task, &author, body, None)?;
        }
        for (files, state) in heads.into_iter().zip([PrState::Open, PrState::Merged]) {
            bench.github.add(URL, HEAD, files);
            bench.github.prs.get_mut(URL).ok_or("the PR")?.state = state;
            let judged = Judgment {
                decision: Some(Decision::Changes),
                note: "read",
                ..bench.ask()
            };
            let task = bench.verdict("team-lead", judged)?;
            let is_design = files == [design];
            assert_eq!(task.is_design(&pull(URL)), is_design, "{files:?}, {state}");
            assert_eq!(task.rows_of(&pull(URL), Of::Any), ["Menu"], "{files:?}");
        }
        let task = bench.folder.store().load(&bench.task)?;
        assert_eq!(task.merged_rows(None).contains_key("Menu"), ended);
    }
    Ok(())
}

/// Closed, opened again unseen, then merged. Break: ask only whether an end is recorded, and the task keeps the close.
#[test]
fn a_verdict_on_a_merged_pr_records_the_merge_over_a_close() -> Outcome {
    let mut bench = Bench::seated(&[])?;
    let verdicts = [
        (PrState::Closed, "developer", Decision::Approve, "self"),
        (PrState::Merged, "team-lead", Decision::Changes, "read"),
    ];
    for (state, who, decision, note) in verdicts {
        bench.github.prs.get_mut(URL).ok_or("the PR")?.state = state;
        let judged = Judgment {
            decision: Some(decision),
            note,
            ..bench.ask()
        };
        let task = bench.verdict(who, judged)?;
        let settled: Vec<PrState> =
            task.settled.values().map(|end| end.body.state).collect();
        assert_eq!(settled, [state]);
    }
    Ok(())
}

#[test]
fn findings_take_no_typed_decision_or_body_beside_them() -> Outcome {
    let bench = Bench::seated(&["developer"])?;
    let typed = bench.typed(&Doc::of("changes", &[KEPT]))?;
    let beside = [
        Judgment {
            decision: Some(Decision::Approve),
            ..bench.ask()
        },
        Judgment {
            note: "read",
            ..bench.ask()
        },
        Judgment {
            text: Some("lgtm"),
            ..bench.ask()
        },
    ];
    for asked in beside {
        let done = bench.verdict(
            "peer",
            Judgment {
                typed: Some(&typed),
                ..asked
            },
        );
        assert_eq!(
            done.refused(),
            "--findings holds the decision and the findings: name no decision, --body-file or --note beside it."
        );
    }
    Ok(())
}

#[test]
fn a_where_outside_the_diff_is_refused() -> Outcome {
    let bench = Bench::seated(&["developer"])?;
    let outside = Found {
        place: "build/co/cli.py:40",
        ..KEPT
    };
    let outside = bench.typed(&Doc::of("changes", &[outside]))?;
    let done = bench.verdict(
        "peer",
        Judgment {
            typed: Some(&outside),
            ..bench.ask()
        },
    );
    assert!(
        done.refused().contains(
            "finding 1: where \"build/co/cli.py:40\" names no file of the diff"
        )
    );
    Ok(())
}

#[test]
fn a_typed_verdict_at_another_head_than_the_live_one_is_refused() -> Outcome {
    let mut bench = Bench::seated(&["developer"])?;
    bench.github.older.insert(URL.into(), vec![commit_id(OLD)]);
    for (decision, found, noun) in [
        ("changes", vec![KEPT], "a changes"),
        ("approve", vec![], "an approve"),
    ] {
        let typed = bench.typed(&Doc::of(decision, &found))?;
        let done = bench.verdict(
            "peer",
            Judgment {
                sha: Some(&commit_id(OLD)),
                typed: Some(&typed),
                ..bench.ask()
            },
        );
        assert_eq!(
            done.refused(),
            format!(
                "{URL} is at {HEAD}, so {noun} at {OLD} is not recorded: read {}..{} first, then {decision} with \
                 --sha {HEAD}",
                &OLD[..7],
                &HEAD[..7]
            )
        );
    }
    let typed = bench.typed(&Doc::of("changes", &[KEPT]))?;
    let done = bench.co("peer").verdict(&Judgment {
        typed: Some(&typed),
        ..bench.ask()
    });
    assert_eq!(
        done.refused(),
        format!(
            "GitHub did not answer, so the live head of {URL} is unknown: the changes is not recorded. Run it again \
             once GitHub answers."
        )
    );
    Ok(())
}

/// Breaks: pass over an earlier finding that the review does not name; ask for a new one that carries an open one on; or let
/// an approve leave one open that costs more than a little.
#[test]
fn a_seat_judges_each_of_its_findings_and_approves_over_no_serious_one() -> Outcome {
    let mut bench = Bench::seated(&["developer"])?;
    bench
        .github
        .add(URL, HEAD, &["build/co/task.py", "build/co/cli.py"]);
    let second = Found {
        place: "build/co/task.py:9",
        text: "keeps a stale row.",
        ..KEPT
    };
    let first = bench.typed(&Doc::of("changes", &[KEPT, second]))?;
    bench.verdict(
        "peer",
        Judgment {
            typed: Some(&first),
            ..bench.ask()
        },
    )?;
    let unnamed = bench.typed(&Doc::of("changes", &[KEPT]).after(&[FIXED]))?;
    let done = bench.verdict(
        "peer",
        Judgment {
            typed: Some(&unnamed),
            ..bench.ask()
        },
    );
    assert!(done.refused().contains("prior does not judge finding(s) 2"));
    let open = Judged { finding: 2, ..OPEN };
    let carried = bench.typed(&Doc::of("changes", &[]).after(&[FIXED, open]))?;
    bench.verdict(
        "peer",
        Judgment {
            typed: Some(&carried),
            ..bench.ask()
        },
    )?;
    assert!(
        bench
            .thread()
            .contains("Prior findings:\n- 1: fixed\n- 2: still open")
    );
    let over = bench.typed(&Doc::of("approve", &[]).after(&[open]))?;
    let refused = bench.verdict(
        "peer",
        Judgment {
            typed: Some(&over),
            ..bench.ask()
        },
    );
    let refused = refused.refused();
    assert!(
        refused.starts_with("approve with open finding(s) to be mended now: medium 2 of"),
        "{refused}"
    );
    let mended = Judged {
        finding: 2,
        ..FIXED
    };
    let closed = bench.typed(&Doc::of("approve", &[]).after(&[mended]))?;
    bench.verdict(
        "peer",
        Judgment {
            typed: Some(&closed),
            ..bench.ask()
        },
    )?;
    Ok(())
}

/// Break: ask only a review as typed fields for the open findings, and a plain approve of a role that `reviews.toml` does not
/// list, or of a member in another harness, leaves a serious one open.
#[test]
fn a_plain_approve_answers_for_the_open_findings_too() -> Outcome {
    for (seats, harness) in [(&[][..], CLAUDE), (&["developer"][..], "codex")] {
        let bench = Bench::seated(seats)?;
        bench.hire("local_peer", "dev-x", "developer", harness)?;
        let gives = |doc: &Doc<'_>| -> Outcome<String> {
            let typed = bench.typed(doc)?;
            let asked = Judgment {
                typed: Some(&typed),
                ..bench.ask()
            };
            Ok(bench.verdict("peer", asked).refused())
        };
        let stands = || bench.ballot(HEAD, "local_peer", "developer");
        assert_eq!(gives(&Doc::of("changes", &[KEPT]))?, "");

        let refused = bench.verdict("peer", bench.approve()).refused();
        assert!(
            refused.starts_with("approve with open finding(s) to be mended now")
                && refused.contains("--findings"),
            "{harness}: {refused}"
        );
        assert_eq!(stands()?, Some(Decision::Changes), "{harness}");

        assert_eq!(gives(&Doc::of("approve", &[SMALL]).after(&[FIXED]))?, "");
        assert_eq!(bench.load()?.open_findings(&pull(URL)).len(), 1);
        bench.verdict("peer", bench.approve())?;
        assert_eq!(stands()?, Some(Decision::Approve), "{harness}");
    }
    Ok(())
}

/// Where the company has no team lead, its manager calls a finding no fault, and each verdict says that there is none.
/// Breaks, each in turn: take the word of the task's team lead there too; write `unled` in no verdict.
#[test]
fn the_manager_calls_a_finding_no_fault_where_the_company_has_no_team_lead() -> Outcome {
    let mut bench = Bench::shipped()?;
    let changes = bench.typed(&Doc::of("changes", &[KEPT]))?;
    let ask = Judgment {
        typed: Some(&changes),
        ..bench.ask()
    };
    let unled = |task: &Task| {
        let thread = task.thread(&subject(URL));
        let last = thread.iter().rev().find_map(Entry::verdict);
        last.map(|verdict| verdict.unled)
    };
    assert_eq!(unled(&bench.verdict("peer", ask)?), Some(false));
    bench.config.roles = CompanyRoles::of(
        [MANAGER, "developer", "security-auditor"].map(|role| (role, false)),
    );
    let left = bench.typed(&Doc::of("approve", &[]).after(&[Judged {
        wrong: Some("M-0007"),
        ..OPEN
    }]))?;
    let approve = |key: &str| -> Outcome<Result<Task, CompanyError>> {
        let words = [Word {
            id: "M-0007".to_owned(),
            from: format!("local_{key}").parse()?,
            at: "2999-01-01T00:00:00+00:00".parse()?,
            text: format!("Finding 1 of {URL} is no fault."),
        }];
        Ok(bench.verdict(
            "peer",
            Judgment {
                typed: Some(&left),
                words: &words,
                ..bench.ask()
            },
        ))
    };
    assert_eq!(
        approve("team-lead")?.refused(),
        format!(
            "M-0007 is no word of the manager of {}: only the manager says that a finding is no fault",
            bench.task
        )
    );
    assert_eq!(unled(&approve("manager")??), Some(true));
    let thread = bench.thread();
    assert!(
        thread.contains("no fault, the manager says in M-0007"),
        "{thread}"
    );
    Ok(())
}

/// A finding that the team lead calls no fault is approved over as that, never as fixed, and the thread shows the lead's
/// message, with a warning for one that is older than the finding or speaks of something else, by neither name of the
/// change. Breaks: take a word from
/// any member; take the PR's author for its lead; let it end a finding of the security auditor; name the message by
/// its id alone.
#[test]
fn a_finding_the_lead_calls_no_fault_is_approved_over_in_the_lead_s_own_word() -> Outcome
{
    let bench = Bench::shipped()?;
    let changes = bench.typed(&Doc::of("changes", &[KEPT]))?;
    let left = bench.typed(&Doc::of("approve", &[]).after(&[Judged {
        wrong: Some("M-0007"),
        ..OPEN
    }]))?;
    let word = |key: &str| -> Outcome<[Word; 1]> {
        Ok([Word {
            id: "M-0007".to_owned(),
            from: format!("local_{key}").parse()?,
            at: "2999-01-01T00:00:00+00:00".parse()?,
            text: format!("\n**Finding 1 is no fault.**\nIt is on {URL}."),
        }])
    };
    let lead = word("team-lead")?;
    let approve = |key, words: &[Word]| {
        bench.verdict(
            key,
            Judgment {
                typed: Some(&left),
                words,
                ..bench.ask()
            },
        )
    };
    for key in ["peer", "security-auditor"] {
        bench.verdict(
            key,
            Judgment {
                typed: Some(&changes),
                ..bench.ask()
            },
        )?;
    }
    assert_eq!(
        approve("peer", &[]).refused(),
        "M-0007 was not read: name a message you sent or received"
    );
    assert_eq!(
        approve("peer", &word("architect")?).refused(),
        format!(
            "M-0007 is no word of the team lead of {}: only the team lead says that a finding is no fault",
            bench.task
        )
    );
    assert_eq!(
        approve("security-auditor", &lead).refused(),
        "M-0007 is no word on a finding of the security-auditor: it is fixed, withdrawn by who raised it, or left as it is \
         by the owner's decision"
    );
    approve("peer", &lead)?;
    assert!(bench.thread().trim_end().ends_with(
        "Prior findings:\n- 1: no fault, the team lead says in M-0007, sent \
                 2999-01-01T00:00:00+00:00: \"**Finding 1 is no fault.**\""
    ));
    let again = || {
        bench.verdict(
            "peer",
            Judgment {
                typed: Some(&changes),
                ..bench.ask()
            },
        )
    };
    again()?;
    let [mut wrong] = word("team-lead")?;
    wrong.at = "2020-01-01T00:00:00+00:00".parse()?;
    wrong.text = "x".repeat(201);
    approve("peer", &[wrong])?;
    let thread = bench.thread();
    let shown = format!(
        "M-0007, sent 2020-01-01T00:00:00+00:00: \"{}\"…\n",
        "x".repeat(200)
    );
    let (_, warned) = thread
        .split_once(&shown)
        .ok_or("the wrong word is not shown")?;
    assert!(
        warned.starts_with("  Warning: it is older than the finding, made at "),
        "{warned}"
    );
    let astray = format!("\n  Warning: it names neither {URL} nor {}", bench.task);
    assert!(warned.trim_end().ends_with(&astray), "{warned}");
    for body in numbered(URL) {
        bench
            .folder
            .append(&bench.task, &member("developer"), body, None)?;
    }
    again()?;
    approve("peer", &lead)?;
    let thread = bench.folder.root().join(&bench.task);
    let thread = fs::read_to_string(thread.join("threads/C-0001.md"))?;
    let last = thread.trim_end().lines().last().ok_or("no thread")?;
    assert!(
        last.contains("no fault, the team lead says in M-0007"),
        "{last}"
    );
    again()?;
    let linked = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    bench
        .folder
        .append(&bench.task, &member("team-lead"), linked.into(), None)?;
    assert_eq!(
        approve("peer", &lead).refused(),
        "M-0007 is from the author of C-0001, or of a part of it, who decides no finding on it"
    );
    Ok(())
}

/// Break: ask the request's own task alone for who wrote a part, and a team lead whose row of another task went in says that
/// a finding there is no fault.
#[test]
fn a_lead_who_wrote_a_part_by_another_task_decides_no_finding() -> Outcome {
    let bench = Bench::shipped()?;
    let changes = bench.typed(&Doc::of("changes", &[KEPT]))?;
    let given = Judgment {
        typed: Some(&changes),
        ..bench.ask()
    };
    bench.verdict("peer", given)?;
    let no_fault = Judged {
        wrong: Some("M-0007"),
        ..OPEN
    };
    let typed = bench.typed(&Doc::of("approve", &[]).after(&[no_fault]))?;
    let words = [Word {
        id: "M-0007".to_owned(),
        from: "local_team-lead".parse()?,
        at: "2999-01-01T00:00:00+00:00".parse()?,
        text: format!("Finding 1 of {URL} is no fault."),
    }];
    bench.joins_by_another_task("team-lead")?;
    let refused = bench.verdict(
        "peer",
        Judgment {
            typed: Some(&typed),
            words: &words,
            ..bench.ask()
        },
    );
    let why = refused.refused();
    assert!(why.contains("who decides no finding on it"), "{why}");
    Ok(())
}

/// Break: take the plain approve of a seat whose `changes` the team lead approved over, and its finding is gone with no
/// word of what ended it.
#[test]
fn a_lead_s_approve_ends_no_finding_of_another_seat() -> Outcome {
    let bench = Bench::shipped()?;
    let changes = bench.typed(&Doc::of("changes", &[KEPT]))?;
    let approve = bench.typed(&Doc::of("approve", &[]))?;
    let withdrawn = Judged {
        withdrawn: Some("the caller checks it"),
        ..OPEN
    };
    let ends = bench.typed(&Doc::of("approve", &[]).after(&[withdrawn]))?;
    let gives = |who: &str, typed| {
        bench.verdict(
            who,
            Judgment {
                typed: Some(typed),
                ..bench.ask()
            },
        )
    };
    gives("security-auditor", &changes)?;
    gives("team-lead", &approve)?;
    let plain = Judgment {
        decision: Some(Decision::Approve),
        note: "agree",
        ..bench.ask()
    };
    let refused = bench.verdict("security-auditor", plain).refused();
    assert!(
        refused.starts_with("the security-auditor review is typed fields"),
        "{refused}"
    );
    let refused = gives("security-auditor", &approve).refused();
    assert!(
        refused.starts_with("prior does not judge finding(s) 1"),
        "{refused}"
    );
    gives("security-auditor", &ends)?;
    assert_eq!(
        bench.ballot(HEAD, "local_security-auditor", "security-auditor")?,
        Some(Decision::Approve)
    );
    assert!(bench.load()?.open_findings(&pull(URL)).is_empty());
    Ok(())
}

#[test]
fn findings_beside_a_decision_are_refused_before_membership() -> Outcome {
    let bench = Bench::seated(&["developer"])?;
    let typed = bench.typed(&Doc::of("approve", &[]))?;
    let stranger = Session {
        id: "local_stranger".into(),
        claude: Some("claude-stranger".into()),
    };
    let done = bench.as_session(stranger).verdict(&Judgment {
        decision: Some(Decision::Approve),
        typed: Some(&typed),
        ..bench.ask()
    });
    assert!(
        done.refused()
            .starts_with("--findings holds the decision and the findings")
    );
    Ok(())
}

// Who records: a member, by its own session or a conversation that joined as it, until it leaves the staff.

/// Neither word of a session that left the staff counts for its role's seat, and its successor's does. Break: ask the
/// task alone who its members are, and both are recorded.
#[test]
fn a_member_that_left_the_staff_records_no_verdict_and_the_one_with_its_name_does()
-> Outcome {
    let bench = Bench::replaced(&[], "peer")?;
    let read = |decision| Judgment {
        decision: Some(decision),
        note: "read",
        ..bench.ask()
    };
    for decision in [Decision::Approve, Decision::Changes] {
        assert_eq!(
            bench.verdict("peer", read(decision)).refused(),
            "session local_peer left the staff: dev-1 is session local_new now. Take no company work here."
        );
    }
    assert!(bench.load()?.on_pr().is_empty());
    bench.verdict("new", read(Decision::Approve))?;
    assert_eq!(
        bench.ballot(HEAD, "local_new", "developer")?,
        Some(Decision::Approve)
    );
    Ok(())
}

/// The conversation of a member that left, taken up by the standing session with its name, records as that session.
/// Break: hold the role of whatever member the conversation joined as, and the verdict carries no name.
#[test]
fn a_conversation_that_joined_as_a_member_that_left_records_as_the_standing_one()
-> Outcome {
    let (bench, session) = Bench::taken_up(&[], "peer")?;
    let live = bench.live(&commit_id(HEAD));
    bench.as_session(session).verdict(&Judgment {
        decision: Some(Decision::Approve),
        note: "read",
        live: live.as_ref(),
        ..bench.ask()
    })?;
    let names: Vec<String> = bench.load()?.on_pr().into_iter().map(|v| v.name).collect();
    assert_eq!(names, ["dev-1"]);
    Ok(())
}

/// The PR a member linked before leaving the staff is the PR of the standing session hired under its name: that
/// session's typed approve there is the author's self-review, not a seat's, and the link names it. Breaks: `judge`
/// that moves no link; or count no typed review as the author's own.
#[test]
fn a_name_hired_again_self_reviews_the_pr_its_predecessor_linked() -> Outcome {
    let bench = Bench::replaced(&["developer"], "developer")?;
    let approve = bench.typed(&Doc::of("approve", &[]))?;
    let asked = Judgment {
        typed: Some(&approve),
        ..bench.ask()
    };
    bench.verdict("new", asked)?;
    let task = bench.load()?;
    assert_eq!(task.self_reviewer(&pull(URL)), Some("local_new"));
    assert!(task.self_reviewed(&pull(URL)));
    Ok(())
}

/// The rows of a predecessor's request stay its rows, in their order, once its heir reviews it. Break: link it without
/// naming them again.
#[test]
fn a_name_hired_again_keeps_the_rows_of_its_predecessor_s_pr() -> Outcome {
    let bench = Bench::replaced(&["developer"], "developer")?;
    let named = PrRow {
        url: pull(URL).into(),
        row: "Lock".to_owned(),
        beside: vec!["Fence".to_owned()],
    };
    bench
        .folder
        .append(&bench.task, &member("developer"), named.into(), None)?;
    assert_eq!(
        bench.load()?.rows_of(&pull(URL), Of::Any),
        ["Fence", "Lock"]
    );
    let approve = bench.typed(&Doc::of("approve", &[]))?;
    let asked = Judgment {
        typed: Some(&approve),
        ..bench.ask()
    };
    bench.verdict("new", asked)?;
    let task = bench.load()?;
    assert_eq!(task.self_reviewer(&pull(URL)), Some("local_new"));
    assert_eq!(task.rows_of(&pull(URL), Of::Any), ["Fence", "Lock"]);
    Ok(())
}

/// The heir's approve of its predecessor's PR adds no review to those the merge gate counts. Break: `judge` that moves
/// no link, and the approve counts for the developer position.
#[test]
fn a_name_hired_again_adds_no_review_to_its_predecessor_s_pr() -> Outcome {
    let bench = Bench::replaced(&[], "developer")?;
    bench.verdict("new", bench.approve())?;
    assert_eq!(bench.reviews(HEAD)?, Vec::<String>::new());
    Ok(())
}

/// The standing session with the name of a peer that left reviews the PR as that peer did, as another member than its
/// author. Break: an `inherited` that moves the link to any session holding a name that left, and the approve is the
/// author's.
#[test]
fn a_name_hired_again_over_a_reviewer_reviews_as_a_peer() -> Outcome {
    let bench = Bench::replaced(&[], "peer")?;
    bench.verdict("new", bench.approve())?;
    assert_eq!(bench.reviews(HEAD)?, ["developer"]);
    assert_eq!(
        bench.load()?.self_reviewer(&pull(URL)),
        Some("local_developer")
    );
    Ok(())
}

/// The link moves in the write of the heir's verdict, so a refused verdict moves none. Break: the move written in a
/// write of its own before the verdict's.
#[test]
fn a_refused_verdict_of_a_name_hired_again_moves_no_link() -> Outcome {
    let bench = Bench::replaced(&[], "developer")?;
    let unnamed = Judgment {
        sha: None,
        ..bench.approve()
    };
    let refused = bench.verdict("new", unnamed).refused();
    assert!(refused.starts_with("name the judged commit"), "{refused}");
    assert_eq!(
        bench.load()?.self_reviewer(&pull(URL)),
        Some("local_developer")
    );
    Ok(())
}

/// A `changes` the author gave its own PR before leaving the staff sends back no round once the PR is its heir's.
/// Break: `rounds` that leaves out only the present author's verdicts, and the predecessor's self-review is a round.
#[test]
fn a_predecessor_s_own_changes_is_no_round_of_its_heir_s_pr() -> Outcome {
    let bench = Bench::seated(&[])?;
    bench.hire("local_developer", "dev-1", "developer", CLAUDE)?;
    let changes = Judgment {
        decision: Some(Decision::Changes),
        note: "self",
        ..bench.ask()
    };
    bench.verdict("developer", changes)?;
    bench.hire("local_new", "dev-1", "developer", CLAUDE)?;
    bench.verdict("new", bench.approve())?;
    let task = bench.load()?;
    assert_eq!(task.self_reviewer(&pull(URL)), Some("local_new"));
    assert!(
        task.rounds(&pull(URL)).is_empty(),
        "{:?}",
        task.rounds(&pull(URL))
    );
    Ok(())
}

/// The task's developer reviews its own push first; a session that is none of its members, but for the conversation of
/// one that left, does not. Break: ask the task who the writer is through that conversation, and its approve is
/// recorded.
#[test]
fn a_push_s_self_review_is_the_developer_s_and_not_its_taken_up_conversation_s() -> Outcome
{
    let push = format!("push:{REPO}@t9");
    let own = |bench: &Bench, session: Session| {
        bench.as_session(session).verdict(&Judgment {
            subject: &subject(&push),
            decision: Some(Decision::Approve),
            note: "self",
            ..bench.ask()
        })
    };
    own(&Bench::seated(&[])?, member("developer"))?;

    let (bench, session) = Bench::taken_up(&[], "developer")?;
    assert!(own(&bench, session).refused().starts_with(&format!(
        "The first verdict on {push} is its author's self-review"
    )));
    Ok(())
}

/// A push goes once its author and the gate's groups approved its commit, no reviewer's last verdict there asks for
/// changes, an owner of the gate pushes it, and each workflow it changes carries a security auditor's `not-critical`
/// at that commit from a member who neither wrote nor pushes it, or the owner's decision names the push. Any member of
/// the task sees where it stands.
///
/// Break: let it go without one group's approve, past a changes, by its author, with the auditor's mark at another
/// commit, without the check or by the pusher, or by a decision nobody recorded or sorted, one for something else, or
/// one that names neither the commit nor the push.
#[test]
fn a_push_goes_once_its_author_the_gate_and_an_auditor_s_mark_let_it() -> Outcome {
    let bench = Bench::seated(&[])?;
    let text = format!("push:{REPO}@t9");
    let on = subject(&text);
    let Subject::Push(push) = &on else {
        panic!("{on:?}")
    };
    let not_critical = ["not-critical".to_owned()];
    let judged = |key: &str, decision: Decision, sha: &Sha, checks: &[String]| {
        bench.co(key).verdict(&Judgment {
            subject: &on,
            decision: Some(decision),
            sha: Some(sha),
            checks,
            note: "read",
            ..bench.ask()
        })
    };
    let workflow = [".github/workflows/ci.yml".to_owned()];
    let missing = |key: &str, files: &[String], decision: Option<&str>| {
        let decision = decision
            .map(str::parse)
            .transpose()
            .expect("a decision's id");
        bench
            .co(key)
            .push_standing(push, &AT_HEAD, files, decision)
            .map(|standing| standing.missing.join("\n"))
    };
    judged("developer", Decision::Approve, &AT_HEAD, &[])?;
    let alone = missing("manager", &workflow, None)?;
    assert!(alone.contains("the approve of another member"), "{alone}");
    assert!(alone.contains("ci.yml: an approve of"), "{alone}");
    judged("security-auditor", Decision::Changes, &AT_HEAD, &[])?;
    assert!(missing("manager", &workflow, None)?.contains("the changes asked"));
    for key in ["team-lead", "manager", "peer"] {
        judged(key, Decision::Approve, &AT_HEAD, &[])?;
    }
    judged(
        "security-auditor",
        Decision::Approve,
        &commit_id(BASE_TIP),
        &not_critical,
    )?;
    let elsewhere = missing("manager", &workflow, None)?;
    assert!(elsewhere.contains("ci.yml: an approve of"), "{elsewhere}");
    judged("security-auditor", Decision::Approve, &AT_HEAD, &[])?;
    let unmarked = missing("manager", &workflow, None)?;
    assert!(unmarked.contains("ci.yml: an approve of"), "{unmarked}");
    judged(
        "security-auditor",
        Decision::Approve,
        &AT_HEAD,
        &not_critical,
    )?;
    assert_eq!(missing("manager", &workflow, None)?, "");
    let own = missing("security-auditor", &workflow, None)?;
    assert!(own.contains("ci.yml: an approve of"), "{own}");
    assert!(own.contains("an owner of [gate.push] pushes it"), "{own}");
    let by_author = missing("developer", &workflow, None)?;
    assert!(
        by_author.contains("another member than local_developer"),
        "{by_author}"
    );
    let owners = [".github/CODEOWNERS".to_owned()];
    let unrowed = missing("manager", &owners, None)?;
    assert!(unrowed.contains("CODEOWNERS: --decision"), "{unrowed}");
    let unrecorded = missing("manager", &owners, Some("P-9999")).refused();
    assert!(unrecorded.contains("nobody recorded it"), "{unrecorded}");
    let company = || Reach::of(Level::Company, Ends::Replaced);
    let once = || Reach::of(Level::Company, Ends::Used);
    let whole = |task: &str| -> Outcome<Reach> {
        let level = Level::Task {
            task: task.parse()?,
            rows: Vec::new(),
        };
        Ok(Reach::of(level, Ends::Task)?)
    };
    let settles = format!("{text} may name a secret");
    bench.folder.store().root().decide(
        &bench.task,
        &[
            ("P-0007", "a style rule", Some(company()?)),
            ("P-0008", &settles, Some(company()?)),
            ("P-0009", &format!("{text}2 may"), Some(company()?)),
            ("P-0010", &format!("{text} once"), Some(once()?)),
            ("P-0011", &format!("{} once", *AT_HEAD), Some(once()?)),
        ],
    )?;
    let other = missing("manager", &owners, Some("P-0007"))?;
    assert!(
        other.starts_with("P-0007 does not name the push, so each of"),
        "{other}"
    );
    let decided = bench.co("manager").push_standing(
        push,
        &AT_HEAD,
        &owners,
        Some("P-0008".parse()?),
    )?;
    assert_eq!((decided.settles, decided.missing.len()), (Some(settles), 0));
    let longer = missing("manager", &owners, Some("P-0009"))?;
    assert!(
        longer.starts_with("P-0009 does not name the push"),
        "{longer}"
    );
    let used = missing("manager", &owners, Some("P-0010")).refused();
    assert!(used.contains("it was used"), "{used}");
    assert_eq!(missing("manager", &owners, Some("P-0011"))?, "");
    let own = Reach::of(Level::Repository(push.repo.clone()), Ends::Replaced)?;
    let elsewhere = Reach::of(Level::Repository("else/where".parse()?), Ends::Replaced)?;
    bench.folder.store().root().decide(
        &bench.task,
        &[
            ("P-0001", &text, Some(whole(&bench.task)?)),
            ("P-0002", &text, Some(own)),
            ("P-0003", &text, Some(whole("T-0009")?)),
            ("P-0004", &text, Some(elsewhere)),
            ("P-0005", &text, None),
        ],
    )?;
    for reaches in ["P-0001", "P-0002"] {
        assert_eq!(missing("manager", &owners, Some(reaches))?, "", "{reaches}");
    }
    for (id, why) in [
        ("P-0003", "it holds for something else"),
        ("P-0004", "it holds for something else"),
        ("P-0005", "nobody has said for whom it holds"),
    ] {
        let refused = missing("manager", &owners, Some(id)).refused();
        assert!(
            refused.contains(&format!("is not pushed by {id}: {why}.")),
            "{refused}"
        );
    }
    Ok(())
}

/// A decision that does not name the push lets it go once an architect and a security auditor both name it in their
/// approve of the commit, and only while it holds.
///
/// Break: ask one of the two alone; take an approve of another commit, one that names another decision, one by whoever
/// asked for the push or pushes it; or let a decision through that ended, also after both named it,
/// or that was for one act.
#[test]
fn a_push_goes_by_a_standing_decision_that_both_name_at_the_commit() -> Outcome {
    let bench = Bench::seated(&["architect"])?;
    let text = format!("push:{REPO}@t9");
    let on = subject(&text);
    let Subject::Push(push) = &on else {
        panic!("{on:?}")
    };
    let covers = |id: &str| vec![format!("covers:{id}")];
    let judged = |key: &str, sha: &Sha, checks: &[String]| {
        bench.co(key).verdict(&Judgment {
            subject: &on,
            decision: Some(Decision::Approve),
            sha: Some(sha),
            checks,
            note: "read",
            ..bench.ask()
        })
    };
    let owners = [".github/CODEOWNERS".to_owned()];
    let missing = |key: &str, id: &str| -> Outcome<String> {
        let decision = Some(id.parse()?);
        let standing = bench
            .co(key)
            .push_standing(push, &AT_HEAD, &owners, decision)?;
        Ok(standing.missing.join("\n"))
    };
    let ended = Reach::of(Level::Company, Ends::On("2000-01-01".parse()?))?;
    bench.folder.store().root().decide(
        &bench.task,
        &[
            (
                "P-0007",
                "code owners change",
                Some(Reach::of(Level::Company, Ends::Replaced)?),
            ),
            (
                "P-0008",
                "code owners changed once",
                Some(Reach::of(Level::Company, Ends::Used)?),
            ),
            ("P-0009", "code owners changed then", Some(ended)),
        ],
    )?;
    for key in ["developer", "team-lead", "manager", "peer"] {
        judged(key, &AT_HEAD, &[])?;
    }
    judged("architect", &AT_HEAD, &covers("P-0007"))?;
    let alone = missing("manager", "P-0007")?;
    assert!(
        alone.contains("`--checks covers:P-0007`: security-auditor: "),
        "{alone}"
    );
    for (sha, checks, why) in [
        (
            &commit_id(BASE_TIP),
            covers("P-0007"),
            "approves another commit",
        ),
        (&*AT_HEAD, covers("P-0008"), "names P-0008"),
        (&*AT_HEAD, Vec::new(), "names no decision"),
    ] {
        judged("security-auditor", sha, &checks)?;
        let lacks = missing("manager", "P-0007")?;
        assert!(lacks.ends_with(why), "{lacks}");
    }
    judged("security-auditor", &AT_HEAD, &covers("P-0007"))?;
    assert_eq!(missing("manager", "P-0007")?, "");
    let by_auditor = missing("security-auditor", "P-0007")?;
    assert!(
        by_auditor.contains("P-0007 does not name the push"),
        "{by_auditor}"
    );
    for id in ["P-0008", "P-0009"] {
        let over = missing("manager", id).expect_err(id).to_string();
        assert!(
            over.contains(&format!("is not pushed by {id}: it ")),
            "{over}"
        );
    }
    let store = bench.folder.store();
    let by = Signature {
        by: "manager",
        at: LATER.parse()?,
    };
    let line = Ledger::of(store)?.end(
        "P-0007".parse()?,
        "taken back",
        by,
        &bench.config.approvals,
    )?;
    store.write(|write| write.add_rows(slice::from_ref(&line), "ended"))?;
    let ended = missing("manager", "P-0007")
        .expect_err("it ended")
        .to_string();
    assert!(
        ended.contains("is not pushed by P-0007: it is over"),
        "{ended}"
    );
    Ok(())
}

/// A push by a decision that does not name it needs both roles in the company. Break: leave out the look at the roles.
#[test]
fn a_company_without_both_roles_pushes_by_a_decision_that_names_the_push_alone() -> Outcome
{
    let mut bench = Bench::seated(&[])?;
    let text = format!("push:{REPO}@t9");
    let on = subject(&text);
    let Subject::Push(push) = &on else {
        panic!("{on:?}")
    };
    let covering = ["covers:P-0007".to_owned()];
    for key in [
        "developer",
        "team-lead",
        "manager",
        "peer",
        "architect",
        "security-auditor",
    ] {
        bench.co(key).verdict(&Judgment {
            subject: &on,
            decision: Some(Decision::Approve),
            sha: Some(&AT_HEAD),
            checks: &covering,
            note: "read",
            ..bench.ask()
        })?;
    }
    let company = || Reach::of(Level::Company, Ends::Replaced);
    let named = format!("{text} may");
    bench.folder.store().root().decide(
        &bench.task,
        &[
            ("P-0007", "code owners change", Some(company()?)),
            ("P-0008", &named, Some(company()?)),
        ],
    )?;
    let owners = [".github/CODEOWNERS".to_owned()];
    let all = [
        MANAGER,
        "team-lead",
        "developer",
        "architect",
        "security-auditor",
    ];
    for gone in [
        &["architect"][..],
        &["security-auditor"],
        &["architect", "security-auditor"],
    ] {
        let left = all.into_iter().filter(|role| !gone.contains(role));
        bench.config.roles = CompanyRoles::of(left.map(|role| (role, false)));
        let missing = |id: &str| -> Outcome<String> {
            let decision = Some(id.parse()?);
            let standing = bench
                .co("manager")
                .push_standing(push, &AT_HEAD, &owners, decision)?;
            Ok(standing.missing.join("\n"))
        };
        let lacks = missing("P-0007")?;
        assert!(
            lacks.starts_with("P-0007 does not name the push"),
            "{gone:?}: {lacks}"
        );
        assert_eq!(missing("P-0008")?, "", "{gone:?}");
    }
    Ok(())
}

// NoPass, LiveHead and VerdictWithMessage: a plain review, at the live head, with its message.

#[test]
fn a_developer_review_records_without_a_pass() -> Outcome {
    let bench = Bench::seated(&[])?;
    for key in ["developer", "peer"] {
        bench.verdict(
            key,
            Judgment {
                decision: Some(Decision::Approve),
                note: "read",
                ..bench.ask()
            },
        )?;
    }
    assert_eq!(
        bench.ballot(HEAD, "local_peer", "developer")?,
        Some(Decision::Approve)
    );
    Ok(())
}

#[test]
fn an_approve_names_the_live_head() -> Outcome {
    let mut bench = Bench::seated(&[])?;
    bench.github.older.insert(URL.into(), vec![commit_id(OLD)]);
    for key in ["developer", "peer"] {
        let done = bench.verdict(
            key,
            Judgment {
                decision: Some(Decision::Approve),
                sha: Some(&commit_id(OLD)),
                ..bench.ask()
            },
        );
        assert_eq!(
            done.refused(),
            format!(
                "{URL} is at {HEAD}, so an approve at {OLD} is not recorded: read {}..{} first, then approve with \
                 --sha {HEAD}",
                &OLD[..7],
                &HEAD[..7]
            ),
            "{key}"
        );
    }
    assert!(bench.load()?.on_pr().is_empty());
    let task = bench.verdict(
        "peer",
        Judgment {
            decision: Some(Decision::Approve),
            ..bench.ask()
        },
    )?;
    let groups = bench.config.required(
        &pr().repo,
        &["build/co/task.py".into()],
        GateName::Merge,
        &[],
    );
    assert_eq!(task.recorded(), vec![(Some(AT_HEAD.clone()), groups)]);
    Ok(())
}

#[test]
fn without_github_no_approve_is_recorded() -> Outcome {
    let mut bench = Bench::seated(&[])?;
    bench.github.prs.clear();
    assert_eq!(
        bench.live(&commit_id(HEAD)),
        None,
        "pull_request does not answer"
    );
    let done = bench.verdict(
        "peer",
        Judgment {
            decision: Some(Decision::Approve),
            ..bench.ask()
        },
    );
    assert!(done.refused().starts_with(&format!(
        "GitHub did not answer, so the live head of {URL} is unknown: the approve is not recorded"
    )));
    assert!(bench.load()?.on_pr().is_empty());
    Ok(())
}

/// Break: an answer that gives no list of files told as no answer, and the reviewer tries again for good.
#[test]
fn a_verdict_at_the_head_whose_files_do_not_read_is_refused_with_the_reason() -> Outcome {
    let mut bench = Bench::seated(&[])?;
    bench.github.files.clear();
    for (decision, start) in [
        (
            Decision::Approve,
            format!(
                "the approve is not recorded: {URL} is at {HEAD}, but the files it changes do not read: "
            ),
        ),
        (
            Decision::Changes,
            format!(
                "nothing is recorded at {HEAD}: the files that {URL} changes do not read: "
            ),
        ),
    ] {
        let done = bench.verdict(
            "peer",
            Judgment {
                decision: Some(decision),
                ..bench.ask()
            },
        );
        let said = done.refused();
        assert!(said.starts_with(&start), "{said}");
        assert!(said.contains(&format!("no files of {URL}")), "{said}");
    }
    assert!(bench.load()?.on_pr().is_empty());
    Ok(())
}

#[test]
fn a_changes_goes_at_any_commit_of_the_pr() -> Outcome {
    let mut bench = Bench::seated(&[])?;
    bench.github.older.insert(URL.into(), vec![commit_id(OLD)]);
    let task = bench.verdict(
        "peer",
        Judgment {
            decision: Some(Decision::Changes),
            sha: Some(&commit_id(OLD)),
            ..bench.ask()
        },
    )?;
    assert_eq!(
        task.recorded(),
        vec![(Some(commit_id(OLD)), Vec::new())],
        "only the head's groups are known"
    );
    Ok(())
}

#[test]
fn nothing_is_recorded_at_a_commit_that_is_not_the_prs() -> Outcome {
    let bench = Bench::seated(&[])?;
    let done = bench.verdict(
        "peer",
        Judgment {
            decision: Some(Decision::Changes),
            sha: Some(&commit_id(OLD)),
            ..bench.ask()
        },
    );
    assert_eq!(
        done.refused(),
        format!(
            "nothing is recorded at {OLD}: it is no commit of {URL}, which is at {HEAD}, and the PR's thread holds no \
             entry there."
        )
    );
    assert!(bench.load()?.on_pr().is_empty());
    Ok(())
}

#[test]
fn without_github_a_changes_goes_at_a_commit_of_the_thread() -> Outcome {
    let bench = Bench::seated(&[])?;
    let changes = Judgment {
        decision: Some(Decision::Changes),
        ..bench.ask()
    };
    assert_eq!(
        bench.co("peer").verdict(&changes).refused(),
        format!(
            "nothing is recorded at {HEAD}: GitHub did not answer, and the PR's thread holds no entry there."
        )
    );
    assert!(bench.load()?.on_pr().is_empty());
    bench.verdict(
        "developer",
        Judgment {
            decision: Some(Decision::Approve),
            ..bench.ask()
        },
    )?;
    let task = bench.co("peer").verdict(&changes)?;
    assert_eq!(task.recorded()[1..], [(Some(AT_HEAD.clone()), Vec::new())]);
    Ok(())
}

#[test]
fn a_commit_the_thread_holds_takes_a_changes_after_a_force_push() -> Outcome {
    let mut bench = Bench::seated(&[])?;
    bench.verdict(
        "developer",
        Judgment {
            decision: Some(Decision::Approve),
            ..bench.ask()
        },
    )?;
    bench.github.add(URL, &"c".repeat(40), &["README.md"]);
    let task = bench.verdict(
        "peer",
        Judgment {
            decision: Some(Decision::Changes),
            ..bench.ask()
        },
    )?;
    assert_eq!(task.recorded()[1..], [(Some(AT_HEAD.clone()), Vec::new())]);
    Ok(())
}

#[test]
fn a_release_and_a_route_verdict_record_without_github() -> Outcome {
    let bench = Bench::seated(&[])?;
    bench.co("security-auditor").verdict(&Judgment {
        subject: &subject("route"),
        decision: Some(Decision::Approve),
        sha: None,
        ..bench.ask()
    })?;
    let release = format!("release:{REPO}@v1");
    let task = bench.co("manager").verdict(&Judgment {
        subject: &subject(&release),
        decision: Some(Decision::Approve),
        sha: Some(&commit_id(OLD)),
        on_behalf: Some("release-operator"),
        ..bench.ask()
    })?;
    let shas: Vec<Option<Sha>> = task.verdicts().map(|v| v.body.sha.clone()).collect();
    assert_eq!(shas[shas.len() - 2..], [None, Some(commit_id(OLD))]);
    Ok(())
}

/// Break: take a number that no change of the task has, and a verdict stands on nothing.
#[test]
fn a_verdict_on_a_change_that_the_task_has_not_is_refused_and_writes_nothing() -> Outcome
{
    let bench = Bench::seated(&[])?;
    let before = bench.load()?.events.len();
    let done = bench.co("peer").verdict(&Judgment {
        subject: &subject("C-0001"),
        ..bench.approve()
    });
    let refused = done.refused();
    let why = format!("{} has no change C-0001.", bench.task);
    assert!(refused.contains(&why), "{refused}");
    assert_eq!(bench.load()?.events.len(), before);
    Ok(())
}

#[test]
fn one_write_carries_the_verdict_and_its_message_under_the_subagent_s_name() -> Outcome {
    let bench = Bench::seated(&[])?;
    let before = bench.load()?.events.len();
    bench.verdict(
        "manager",
        Judgment {
            decision: Some(Decision::Changes),
            on_behalf: Some("team-lead"),
            name: "arch-58",
            note: "lock order",
            text: Some("## Finding\nThe lock leaks."),
            ..bench.ask()
        },
    )?;
    let task = bench.load()?;
    let joined = usize::from(task.aliases.contains_key("claude-manager"));
    assert_eq!(
        task.events.len(),
        before + joined + 1,
        "one event carries the verdict and the message"
    );
    let thread = bench.thread();
    assert!(thread.contains(&format!(
        "· team-lead (arch-58) at {} · changes\n\n## Finding\nThe lock leaks.\n",
        &HEAD[..7]
    )));
    assert!(
        !thread.contains("lock order"),
        "the note stays in status.md when a message is given"
    );
    Ok(())
}

#[test]
fn name_needs_for_and_a_message_needs_a_pr() -> Outcome {
    let bench = Bench::seated(&[])?;
    let done = bench.verdict(
        "peer",
        Judgment {
            decision: Some(Decision::Approve),
            name: "p2",
            ..bench.ask()
        },
    );
    assert!(done.refused().contains("with --for"));
    let done = bench.co("security-auditor").verdict(&Judgment {
        subject: &subject("route"),
        sha: None,
        decision: Some(Decision::Approve),
        text: Some("ok"),
        ..bench.ask()
    });
    assert!(done.refused().contains("has no thread"));
    Ok(())
}

#[test]
fn a_covers_check_names_one_decision_id() -> Outcome {
    let bench = Bench::seated(&[])?;
    let checks = [
        "build".to_owned(),
        "covers:P-12".to_owned(),
        "not-covered:x".to_owned(),
    ];
    let done = bench.verdict(
        "peer",
        Judgment {
            decision: Some(Decision::Approve),
            checks: &checks,
            ..bench.ask()
        },
    );
    assert_eq!(
        done.refused(),
        "--checks covers:P-12, not-covered:x: covers: and not-covered: name one decision id, as covers:P-0001."
    );
    let checks = ["covers:P-0008".to_owned()];
    bench.verdict(
        "peer",
        Judgment {
            decision: Some(Decision::Approve),
            checks: &checks,
            ..bench.ask()
        },
    )?;
    Ok(())
}

#[test]
fn a_verdict_names_a_full_sha() -> Outcome {
    let bench = Bench::seated(&[])?;
    let done = bench.co("peer").verdict(&Judgment {
        decision: Some(Decision::Changes),
        sha: None,
        ..bench.ask()
    });
    assert_eq!(
        done.refused(),
        "name the judged commit as a full 40-character sha: --sha <sha>"
    );
    Ok(())
}

// DiffClone: a clone whose base rewrites a.txt's lines at its first head, then five heads each add a 40-line file.

/// A PR's clone: the base, then `heads`, with the shipped seats.
struct Clone {
    bench: Bench,
    path: PathBuf,
    base: String,
    heads: Vec<String>,
}

impl Clone {
    /// `DiffClone` with a.txt of `lines` lines, 100 or 2,000.
    fn open(lines: usize) -> Outcome<Clone> {
        static HUNDRED: Prepared =
            Prepared::new("diff-100", |path| Clone::fill(path, 100));
        static TWO_THOUSAND: Prepared =
            Prepared::new("diff-2000", |path| Clone::fill(path, 2000));
        let bench = Bench::shipped()?;
        let path = bench.folder.suite().root().join("clone");
        match lines {
            100 => HUNDRED.copy(&path)?,
            2000 => TWO_THOUSAND.copy(&path)?,
            _ => return Err(format!("no prepared clone has {lines} lines").into()),
        }
        let commits = path.run(&["log", "--reverse", "--format=%H"]);
        let mut commits = commits.lines().map(str::to_owned);
        Ok(Clone {
            bench,
            path,
            base: commits.next().ok_or("a base commit")?,
            heads: commits.collect(),
        })
    }

    /// Commits a base whose a.txt has `lines` lines, a head that changes each of them, and five heads that each add a
    /// file.
    fn fill(path: &Path, lines: usize) -> Outcome {
        path.run(&["init", "-q", "-b", "main"]);
        let text = |suffix: &str| {
            (0..lines)
                .map(|n| format!("line {n}{suffix}\n"))
                .collect::<String>()
        };
        path.put("a.txt", &text(""))?;
        path.commit_all("base");
        path.put("a.txt", &text(" two"))?;
        path.commit_all("head 0");
        for n in 1..6 {
            let added = (0..40)
                .map(|k| format!("b{n} line {k}\n"))
                .collect::<String>();
            path.put(&format!("b{n}.txt"), &added)?;
            path.commit_all(&format!("head {n}"));
        }
        Ok(())
    }

    /// `key`'s typed verdict at `sha`, live there, reading `read`, as `DiffClone.typed` records it.
    fn typed(&self, key: &str, sha: &str, more: Typed<'_>) -> Outcome<Task> {
        let findings = self.bench.typed(&more.doc)?;
        let live = Live {
            head: commit_id(sha),
            ..live_at(&["a.txt", "b1.txt"], Some(&self.base))
        };
        let clone = self.checkout();
        Ok(self.bench.co(key).verdict(&Judgment {
            sha: Some(&commit_id(sha)),
            live: Some(&live),
            typed: Some(&findings),
            clone: more.clone.then_some(&clone),
            on_behalf: more.on_behalf,
            name: more.name,
            ..self.bench.ask()
        })?)
    }

    /// The clone as a reviewer reads it: the base says which files are generated.
    fn checkout(&self) -> Checkout {
        Checkout::at(&self.path).marked(Some(commit_id(&self.base)))
    }

    /// A PR of two heads, each with a new `made/tree.json` that is most of its change. `base` and `first` are the
    /// `.gitattributes` of its base and of its first head, where they have any.
    fn generating(base: Option<&str>, first: Option<&str>) -> Outcome<Clone> {
        let mut clone = Clone::open(100)?;
        let path = clone.path.clone();
        path.run(&["checkout", "-q", "--detach", &clone.base]);
        if let Some(marks) = base {
            path.put(".gitattributes", marks)?;
        }
        fs::create_dir(path.join("made"))?;
        path.put("made/tree.json", "[]\n")?;
        clone.base = path.commit_all("a base with a generated file");
        if let Some(marks) = first {
            path.put(".gitattributes", marks)?;
        }
        path.put("a.txt", &"read by a person\n".repeat(100))?;
        path.put("made/tree.json", &format!("[{}]\n", "1,".repeat(20_000)))?;
        let read = path.commit_all("the head that was read");
        path.put(
            "a.txt",
            &format!("{}one more\n", "read by a person\n".repeat(100)),
        )?;
        path.put("made/tree.json", &format!("[{}]\n", "2,".repeat(20_000)))?;
        clone.heads = vec![read, path.commit_all("one more line")];
        Ok(clone)
    }

    /// Whether `co pr diff --since` prints `key` what it prints without `--since`, under a first line that holds `why`.
    fn whole_for(&self, key: &str, why: &str) -> Outcome<bool> {
        let printed = self.diff(key, true, None)?;
        let (first, rest) = printed.split_once('\n').ok_or("one line alone")?;
        let whole = self.diff(key, false, None)?;
        Ok(first.starts_with("the whole change, ")
            && first.contains(why)
            && rest == whole)
    }

    /// The PR at its last head, as GitHub answers for it.
    fn pr(&self) -> PullRequest {
        let mut pr = opened(pr(), self.heads.last().cloned().unwrap_or_default());
        pr.base_sha = Some(commit_id(&self.base));
        pr
    }

    /// `co pr diff` as `key` would print it.
    fn diff(
        &self,
        key: &str,
        since: bool,
        on_behalf: Option<&str>,
    ) -> Result<String, CompanyError> {
        let change = diff::Change::try_from(&self.pr())?;
        let clone = self.checkout();
        let shown = self.bench.co(key).diff(&DiffAsk {
            change: &change,
            clone: &clone,
            whole: &Whole::of(&change, &clone)?,
            since,
            on_behalf,
        })?;
        Ok(shown.to_string())
    }

    /// The tree diff `start..end` as the seat reads it.
    fn tree_diff(&self, start: &str, end: &str) -> Outcome<Vec<u8>> {
        Ok(Checkout::at(&self.path).tree_diff(start, end)?)
    }

    /// The sizes of the step `since..at` and of the whole patch to `at`.
    fn sizes(&self, since: usize, at: usize) -> Outcome<(usize, usize)> {
        Ok((
            self.tree_diff(&self.heads[since], &self.heads[at])?.len(),
            self.tree_diff(&self.base, &self.heads[at])?.len(),
        ))
    }
}

/// A typed verdict in a clone: its document, whether it names the clone, and the manager's subagent it is for.
#[derive(Clone)]
struct Typed<'a> {
    doc: Doc<'a>,
    clone: bool,
    on_behalf: Option<&'a str>,
    name: &'a str,
}

impl Typed<'static> {
    /// A whole read approving, the clone named.
    fn whole() -> Self {
        Typed {
            doc: Doc::of("approve", &[]),
            clone: true,
            on_behalf: None,
            name: "",
        }
    }

    /// `doc` read since its reviewer's own last verdict.
    fn since(doc: Doc<'static>) -> Self {
        Typed {
            doc: Doc {
                read: "since",
                ..doc
            },
            ..Typed::whole()
        }
    }

    /// A since-read approving.
    fn since_approve() -> Self {
        Typed::since(Doc::of("approve", &[]))
    }
}

/// `SinceRead.FOUND`.
const FOUND: Found = Found {
    place: "a.txt:3",
    ..KEPT
};

// SinceRead: a typed review says whether it read the whole change or the change since its own last verdict.

#[test]
fn a_since_read_needs_the_clone_and_records_its_base_and_size() -> Outcome {
    let clone = Clone::open(100)?;
    clone.typed("peer", &clone.heads[1], Typed::whole())?;
    let done = clone.typed(
        "peer",
        &clone.heads[2],
        Typed {
            clone: false,
            ..Typed::since_approve()
        },
    );
    let why = done.err().map(|e| e.to_string()).unwrap_or_default();
    assert_eq!(
        why,
        "a read of the change since your last verdict is measured in a clone holding both heads: --clone <path>"
    );
    let task = clone.typed("peer", &clone.heads[2], Typed::since_approve())?;
    let all = task.on_pr();
    let [.., whole, last] = all.as_slice() else {
        return Err("two verdicts".into());
    };
    let (step, _) = clone.sizes(1, 2)?;
    assert_eq!(
        (
            last.read,
            last.since_base.as_ref().map(Sha::as_str),
            last.since_bytes
        ),
        (
            Some(Scope::Since),
            Some(clone.heads[1].as_str()),
            step as u64
        )
    );
    let line = |verdict: &Verdict| {
        Event {
            at: "2026-12-17T00:00:00+00:00".parse().expect("a moment"),
            session: "local_peer".into(),
            body: verdict.clone().into(),
        }
        .to_json()
    };
    let back = Event::from_json(&line(last)?)?.ok_or("a verdict line")?;
    assert_alike!(back.body, last.clone().into());
    assert!(
        line(whole)?.contains(r#","read":"whole"}"#),
        "{}",
        line(whole)?
    );
    Ok(())
}

/// The mark that a repository gives a file which a program writes.
const MARK: &str = "made/*.json linguist-generated\n";

/// Breaks: count the generated file in the step or in the whole patch, print its text, or leave out its name.
#[test]
fn a_file_that_the_base_marks_as_generated_counts_in_no_read() -> Outcome {
    for mark in [MARK, "made/*.json linguist-generated=true\n"] {
        let clone = Clone::generating(Some(mark), None)?;
        clone.typed("peer", &clone.heads[0], Typed::whole())?;
        for since in [true, false] {
            let shown = clone.diff("peer", since, None)?;
            assert!(!shown.starts_with("the whole change, "), "{shown}");
            assert!(shown.contains("+one more\n"), "{shown}");
            assert!(shown.contains("\nmade/tree.json, 40003 bytes\n"), "{shown}");
            assert!(!shown.contains("2,2,"), "its text is shown");
        }
        let task = clone.typed("peer", &clone.heads[1], Typed::since_approve())?;
        let all = task.on_pr();
        let last = all.last().ok_or("a verdict")?;
        assert_eq!(last.read, Some(Scope::Since));
        assert!(last.since_bytes < 1000, "{}", last.since_bytes);
    }
    Ok(())
}

/// Nobody hides a file from its readers. Break: read the marks from the head.
#[test]
fn a_request_that_marks_a_file_itself_shows_it_whole() -> Outcome {
    let not = "made/*.json -linguist-generated\n";
    for base in [None, Some(not)] {
        let clone = Clone::generating(base, Some(MARK))?;
        clone.typed("peer", &clone.heads[0], Typed::whole())?;
        let shown = clone.diff("peer", false, None)?;
        assert!(shown.contains("2,2,") && !shown.contains(" bytes\n"));
        let refused = clone.typed("peer", &clone.heads[1], Typed::since_approve());
        let why = refused.err().map(|e| e.to_string()).unwrap_or_default();
        assert!(why.contains("pass 30% of the PR's patch"), "{why}");
    }
    Ok(())
}

/// Both name the change without what the merge brought. Break: record or print the step from the last head.
#[test]
fn a_since_read_over_a_merge_of_the_base_records_and_prints_one_change() -> Outcome {
    let mut clone = Clone::open(100)?;
    let path = clone.path.clone();
    clone.typed("peer", clone.heads.last().ok_or("a head")?, Typed::whole())?;
    path.run(&["checkout", "-q", "-b", "trunk", &clone.base]);
    path.put("d.txt", &"on the base\n".repeat(2000))?;
    let tip = path.commit_all("the base moves on");
    path.run(&["checkout", "-q", "main"]);
    path.run(&["merge", "-q", "--no-edit", "trunk"]);
    path.put("c.txt", "the PR's own\n")?;
    let head = path.commit_all("one more file");
    let start = path.run(&["rev-parse", "HEAD~"]);
    clone.base = tip.clone();
    clone.heads.push(head.clone());
    let own = clone.tree_diff(&start, &head)?;
    let printed = clone.diff("peer", true, None)?;
    assert!(
        printed.contains(&format!("\nmerged since: {tip} of main; ")),
        "{printed}"
    );
    assert!(
        printed.ends_with(&format!(
            "files:\nc.txt\n\n{}",
            String::from_utf8(own.clone())?
        )),
        "{printed}"
    );
    let task = clone.typed("peer", &head, Typed::since_approve())?;
    let bytes = task.on_pr().last().ok_or("a verdict")?.since_bytes;
    assert_eq!(bytes, own.len() as u64);
    Ok(())
}

#[test]
fn a_since_read_s_thread_text_names_its_base() -> Outcome {
    let clone = Clone::open(100)?;
    clone.typed("peer", &clone.heads[1], Typed::whole())?;
    clone.typed("peer", &clone.heads[2], Typed::since_approve())?;
    let thread = clone.bench.thread();
    assert!(thread.contains(&format!(
        "Since: {}, the head of my last verdict; this review read the change from there\n\nComponents:",
        clone.heads[1]
    )));
    assert_eq!(thread.matches("Since: ").count(), 1);
    Ok(())
}

/// An approve that says nothing of what it read, as an earlier version recorded it. Break: count it as a read of the whole
/// change.
#[test]
fn an_approve_agreeing_with_the_lead_neither_breaks_nor_starts_a_run_of_since_reads()
-> Outcome {
    // test_flow.py lifts the share to 1.0; a.txt of 2000 lines keeps four 40-line steps under 30% of the patch.
    let clone = Clone::open(2000)?;
    let auditor = "security-auditor";
    clone.typed(auditor, &clone.heads[0], Typed::whole())?;
    clone.typed(auditor, &clone.heads[1], Typed::since_approve())?;
    let changes = Typed::since(Doc::of("changes", &[FOUND]));
    clone.typed(auditor, &clone.heads[2], changes)?;
    clone.typed("team-lead", &clone.heads[2], Typed::whole())?;
    let agreed = Verdict {
        sha: Some(commit_id(&clone.heads[2])),
        ..verdict_of(auditor, Decision::Approve)
    };
    let Bench { folder, task, .. } = &clone.bench;
    folder.append(task, &member(auditor), agreed.into(), None)?;
    let mended = Typed::since(Doc::of("approve", &[]).after(&[FIXED]));
    clone.typed(auditor, &clone.heads[3], mended)?;
    let done = clone.typed(auditor, &clone.heads[4], Typed::since_approve());
    let why = done.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(
        why.contains("3 since-reads since your last read of the whole change"),
        "{why}"
    );
    Ok(())
}

#[test]
fn a_fourth_since_read_in_a_row_is_refused_and_a_whole_read_resets_the_count() -> Outcome
{
    // test_flow.py lifts the share to 1.0; a.txt of 2000 lines keeps the steps under 30% of the patch.
    let clone = Clone::open(2000)?;
    clone.typed("peer", &clone.heads[0], Typed::whole())?;
    for at in 1..4 {
        clone.typed("peer", &clone.heads[at], Typed::since_approve())?;
    }
    let refusal = "3 since-reads since your last read of the whole change";
    let done = clone.typed("peer", &clone.heads[4], Typed::since_approve());
    let why = done.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(why.contains(refusal), "{why}");
    assert!(clone.whole_for("peer", refusal)?);
    clone.typed("peer", &clone.heads[4], Typed::whole())?;
    clone.typed("peer", &clone.heads[5], Typed::since_approve())?;
    Ok(())
}

#[test]
fn the_cap_is_the_sum_of_the_since_reads_in_a_row_not_each_step() -> Outcome {
    let share = 0.3;
    let clone = Clone::open(100)?;
    let (one, whole_one) = clone.sizes(0, 1)?;
    let (two, whole_two) = clone.sizes(1, 2)?;
    assert!((one as f64) < share * whole_one as f64);
    assert!((two as f64) < share * whole_two as f64);
    assert!(
        ((one + two) as f64) > share * whole_two as f64,
        "the fixture's two steps pass the cap together"
    );
    clone.typed("peer", &clone.heads[0], Typed::whole())?;
    clone.typed("peer", &clone.heads[1], Typed::since_approve())?;
    let refusal =
        "the changes since your last read of the whole change pass 30% of the PR's patch";
    let mut at_two = Clone {
        heads: clone.heads[..3].to_vec(),
        ..clone
    };
    assert!(at_two.whole_for("peer", refusal)?);
    let two = at_two.heads.pop().ok_or("head 2")?;
    let done = at_two.typed("peer", &two, Typed::since_approve());
    let why = done.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(why.contains("pass 30% of the PR's patch"), "{why}");
    Ok(())
}

// PrDiff: the change from a clone, with no PR text.

#[test]
fn it_prints_base_head_merge_base_files_and_diff_alone() -> Outcome {
    let clone = Clone::open(100)?;
    let last = clone.heads.last().ok_or("a head")?;
    let diff = String::from_utf8(clone.tree_diff(&clone.base, last)?)?;
    let files: String = (1..6).map(|n| format!("b{n}.txt\n")).collect();
    assert_eq!(
        clone.diff("peer", false, None)?,
        format!(
            "base: main {base}\nhead: {last}\nmerge base: {base}\nfiles:\na.txt\n{files}\n{diff}",
            base = clone.base
        )
    );
    Ok(())
}

/// `.claude` prints under its own name, a tree may hold `review-config` or two paths differing by case, and a name not in
/// UTF-8 stops nothing.
#[test]
fn every_path_prints_as_the_tree_names_it() -> Outcome {
    let mut clone = Clone::open(100)?;
    let held = clone.bench.folder.suite().root().join("x");
    fs::write(&held, "x\n")?;
    let blob =
        clone
            .path
            .run(&["hash-object", "-w", held.to_str().ok_or("a UTF-8 path")?]);
    let paths: [&[u8]; 5] = [
        b".claude/x.md",
        b"CLAUDE.md",
        b"review-config/y.md",
        b"A.txt",
        b"caf\xe9.md",
    ];
    for path in paths {
        let entry =
            OsString::from_vec([b"100644,", blob.as_bytes(), b",", path].concat());
        let added = command(&clone.path)
            .args(["update-index", "--add", "--cacheinfo"])
            .arg(entry)
            .status()?;
        assert!(added.success(), "{}", String::from_utf8_lossy(path));
    }
    clone
        .path
        .run(&["commit", "-qm", "paths the copy cannot hold"]);
    let head = clone.path.head();
    clone.heads.push(head);
    let printed = clone.diff("peer", false, None)?;
    for path in [".claude/x.md", "CLAUDE.md", "review-config/y.md", "A.txt"] {
        assert!(printed.contains(&format!("\n{path}\n")), "{path}");
        assert!(
            printed.contains(&format!("diff --git a/{path} b/{path}\n")),
            "{path}"
        );
    }
    assert!(printed.contains("\ncaf\u{fffd}.md\n"));
    assert!(!printed.contains("dot-claude"));
    Ok(())
}

/// Seats clone with `--filter=blob:none`, and the borrowing repository has no remote to fetch a
/// missing blob from.
#[test]
fn a_partial_clone_prints_the_diff_and_reads_since() -> Outcome {
    let mut clone = Clone::open(100)?;
    let root = clone.bench.folder.suite().root().to_path_buf();
    let origin = root.join("origin.git");
    let named = |path: &Path| path.to_str().map(str::to_owned).ok_or("a UTF-8 path");
    root.run(&[
        "clone",
        "-q",
        "--bare",
        &named(&clone.path)?,
        &named(&origin)?,
    ]);
    origin.run(&["config", "uploadpack.allowFilter", "true"]);
    let partial = root.join("partial");
    let url = format!("file://{}", named(&origin)?);
    root.run(&[
        "clone",
        "-q",
        "--no-checkout",
        "--filter=blob:none",
        &url,
        &named(&partial)?,
    ]);
    let full = clone.diff("peer", false, None)?;
    clone.path = partial;
    assert_eq!(clone.diff("peer", false, None)?, full);
    clone.typed("peer", &clone.heads[4], Typed::whole())?;
    assert!(
        clone
            .diff("peer", true, None)?
            .contains("diff --git a/b5.txt b/b5.txt")
    );
    Ok(())
}

/// A hook exports `GIT_DIR`. Runs [`diffed_under_the_caller_s_repository_variables`] with
/// `GIT_DIR` and `GIT_INDEX_FILE` naming another repository.
#[test]
fn the_caller_s_repository_variables_point_git_nowhere_else() -> Outcome {
    let suite = Suite::open()?;
    let other = suite.root().join("other");
    repository(&other);
    let run = Command::new(env::current_exe()?)
        .args([
            "verdict::diffed_under_the_caller_s_repository_variables",
            "--exact",
            "--ignored",
        ])
        .env("GIT_DIR", other.join(".git"))
        .env("GIT_INDEX_FILE", other.join("index"))
        .output()?;
    let out = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success(), "{}\n{out}", run.status);
    assert!(out.contains("1 passed"), "the child ran no test\n{out}");
    Ok(())
}

/// The half [`the_caller_s_repository_variables_point_git_nowhere_else`] runs under another repository's variables.
#[test]
#[ignore = "its parent test runs it under another repository's variables"]
fn diffed_under_the_caller_s_repository_variables() -> Outcome {
    let clone = Clone::open(100)?;
    let last = clone.heads.last().ok_or("a head")?;
    assert!(
        clone
            .diff("peer", false, None)?
            .contains(&format!("head: {last}\n"))
    );
    Ok(())
}

#[test]
fn since_prints_the_change_since_the_caller_s_own_last_verdict() -> Outcome {
    let clone = Clone::open(100)?;
    clone.typed("peer", &clone.heads[4], Typed::whole())?;
    let printed = clone.diff("peer", true, None)?;
    assert!(printed.contains(&format!(
        "since: {}, the head of your last developer verdict\nfiles:\nb5.txt\n\ndiff --git a/b5.txt",
        clone.heads[4]
    )));
    assert!(!printed.contains("a/a.txt"));
    Ok(())
}

#[test]
fn since_starts_at_the_caller_s_own_last_verdict_in_its_position() -> Outcome {
    let clone = Clone::open(100)?;
    let sub = Typed {
        doc: Doc::of("changes", &[FOUND]),
        on_behalf: Some("developer"),
        name: "sub-1",
        ..Typed::whole()
    };
    clone.typed("manager", &clone.heads[4], sub)?;
    let none =
        format!("you have no typed manager verdict on {URL}: read the whole change");
    assert!(clone.whole_for("manager", &none)?);
    Ok(())
}

#[test]
fn for_names_the_manager_s_subagent_s_position() -> Outcome {
    let clone = Clone::open(100)?;
    let sub = Typed {
        doc: Doc::of("changes", &[FOUND]),
        on_behalf: Some("developer"),
        name: "sub-1",
        ..Typed::whole()
    };
    clone.typed("manager", &clone.heads[4], sub)?;
    let printed = clone.diff("manager", true, Some("developer"))?;
    assert!(printed.contains(&format!(
        "since: {}, the head of your last developer verdict",
        clone.heads[4]
    )));
    assert!(printed.contains(
        "are open; `prior` judges each:\n1. medium, now, a.txt:3: drops the row."
    ));
    Ok(())
}

#[test]
fn both_print_the_findings_of_the_caller_s_own_last_changes() -> Outcome {
    let clone = Clone::open(100)?;
    let twice = Found {
        text: "drops the row.\nTwice.",
        ..FOUND
    };
    let changes = Typed {
        doc: Doc::of("changes", &[twice]),
        ..Typed::whole()
    };
    clone.typed("peer", &clone.heads[4], changes)?;
    let listed = "these findings of your developer verdicts are open; `prior` judges each:\n\
                  1. medium, now, a.txt:3: drops the row.\n   Twice.\n\n";
    for since in [false, true] {
        assert!(
            clone.diff("peer", since, None)?.contains(listed),
            "since {since}"
        );
    }
    let fixed = Typed {
        doc: Doc::of("approve", &[]).after(&[FIXED]),
        ..Typed::whole()
    };
    clone.typed("peer", &clone.heads[5], fixed)?;
    assert!(
        !clone
            .diff("peer", false, None)?
            .contains("are open; `prior` judges each")
    );
    Ok(())
}

#[test]
fn since_from_a_head_that_is_lacking_prints_the_whole_change_and_names_it() -> Outcome {
    let clone = Clone::open(100)?;
    let gone = "e".repeat(40);
    clone.typed("peer", &gone, Typed::whole())?;
    let lacks = format!("the commits at hand lack {gone}");
    assert!(clone.whole_for("peer", &lacks)?);
    Ok(())
}

#[test]
fn since_with_no_own_verdict_prints_the_whole_change() -> Outcome {
    let clone = Clone::open(100)?;
    let none = format!("you have no typed developer verdict on {URL}");
    assert!(clone.whole_for("peer", &none)?);
    Ok(())
}
