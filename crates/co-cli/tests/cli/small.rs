//! The small company of `sample`, one developer and one reviewer, as somebody sets a copy of it up: a program of its own
//! reads its settings, writes its prompts and opens its first task, and a request of that task goes to its merge.

use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::OsString;
use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::slice;
use std::time::Duration;

use co_core::company::OWNER_LOGIN;
use co_core::{Acts, At, Build, Config, Decision, PrState, PullRequestRef, Refusal, TaskId};
use co_fixtures::github::{ALL_METHODS, FakeGitHub, Repo as _, ci_at, opened};
use co_fixtures::tasks::{HEAD, commit_id, pull, session, subject};
use co_github::{Activity, AskAgain, Carry, Login, MergeMethod, MergeState, MergeStatus, RollupState};
use co_messages::queue::HeldPr;
use co_review::company::{Assignment, Company, CompanyError};
use co_review::holds::Holds;
use co_review::link::{Link, LinkedFrom};
use co_review::live::{Live, Reads};
use co_review::merge::{MergeRequest, Merging, Trunk};
use co_review::verdict::Judgment;
use co_store::log::LogRow as _;
use co_store::origin::NAMED;
use co_store::raised::{TaskQuestions, TellsQuestions};
use co_store::roster::{Change, FOLDER};
use co_store::store::{Store, StoreError};
use co_store::task::{NoCarry, NoReviews, Tasks as _, Who};
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The company's repository, as its settings name it before anybody writes their own.
const REPO: &str = "your-login/your-company";
/// Its first pull request.
const FIRST: &str = "https://github.com/your-login/your-company/pull/1";
/// The branch of it.
const BRANCH: &str = "hello";
/// The commit `roles.toml` names until the company has one.
const NO_COMMIT: &str = "0000000000000000000000000000000000000000";

/// Nobody holds a pull request and nobody asked a question.
struct Quiet;

impl Holds for Quiet {
    fn on(&self, _: &PullRequestRef) -> Result<Vec<HeldPr>, Refusal> {
        Ok(Vec::new())
    }
}

impl TellsQuestions for Quiet {
    fn of(&self, _: &[TaskId]) -> Result<TaskQuestions, Refusal> {
        Ok(TaskQuestions::default())
    }
}

/// A copy of the small company with a program of its own, in a home where its address on GitHub leads to that copy.
struct Small {
    home: TempDir,
}

impl Small {
    fn open() -> Outcome<Small> {
        let small = Small {
            home: tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?,
        };
        let root = small.root();
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sample");
        Small::copy(&sample, &root)?;
        fs::create_dir(root.join("bin"))?;
        fs::hard_link(env!("CARGO_BIN_EXE_co"), root.join("bin/co"))?;
        symlink("../build/company.toml", root.join("bin/co.toml"))?;
        root.init("main");
        root.run(&["remote", "add", "origin", &format!("https://github.com/{REPO}.git")]);
        let here = format!(
            "[url \"{}\"]\ninsteadOf = https://github.com/{REPO}.git\n",
            root.display()
        );
        fs::write(small.home.path().join(".gitconfig"), here)?;
        Ok(small)
    }

    /// The files under `from`, in `to`.
    fn copy(from: &Path, to: &Path) -> Outcome {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            let to = to.join(entry.file_name());
            match entry.file_type()?.is_dir() {
                true => Small::copy(&entry.path(), &to)?,
                false => drop(fs::copy(entry.path(), to)?),
            }
        }
        Ok(())
    }

    /// The company's folder.
    fn root(&self) -> PathBuf {
        self.home.path().join("your-company")
    }

    /// The folder of its tasks.
    fn tasks(&self) -> PathBuf {
        self.home.path().join("tasks")
    }

    /// `paths` committed on `main`, as `origin` has it then: the commit.
    fn push(&self, paths: &[&str], subject: &str) -> String {
        let root = self.root();
        root.commit_paths(paths, subject);
        root.run(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        root.head()
    }

    /// Has its program read folders of acts, as `co update` does: nothing goes to a folder without a table, and a doer
    /// that is none is named, as is a program that can't run there. Break: ask no program whether it is ready.
    fn reads_acts(&self) -> Outcome {
        let acts = self.root().join("build/acts");
        let folder = acts.to_str().ok_or("no text")?;
        self.co(&["settings", "acts", folder])?;
        fs::create_dir(&acts)?;
        fs::write(acts.join("acts.toml"), "[press]\nmerge = \"nobody\"\n")?;
        for args in [&["settings", "acts", folder][..], &["settings"]] {
            let refused = self.co(args).expect_err("a bad doer").to_string();
            assert!(refused.contains("[press] merge"), "{refused}");
        }
        fs::write(acts.join("acts.toml"), "[press]\nmerge = \"program:land\"\n")?;
        let run = ["settings", "acts", folder];
        let program = acts.join("land");
        fs::set_permissions(&acts, Permissions::from_mode(0o755))?;
        for (mode, lacks) in [
            (None, "No such file"),
            (Some(0o644), "not marked as a program"),
            (Some(0o755), ""),
        ] {
            if let Some(mode) = mode {
                fs::write(&program, "#!/bin/sh\n")?;
                fs::set_permissions(&program, Permissions::from_mode(mode))?;
            }
            match self.co(&run) {
                Ok(_) => assert_eq!(lacks, "", "{mode:?}"),
                Err(refused) => assert!(
                    !lacks.is_empty() && refused.to_string().contains(lacks),
                    "{mode:?}: {refused}"
                ),
            }
        }
        Ok(fs::remove_dir_all(&acts)?)
    }

    /// What `bin/co <args>` prints for the manager; a refusal fails the test with its words.
    fn co(&self, args: &[&str]) -> Outcome<String> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let env: BTreeMap<&str, OsString> = BTreeMap::from([
            ("PATH", path),
            ("HOME", self.home.path().into()),
            ("CO_STORE", self.tasks().into()),
            (NAMED, self.root().into()),
            ("CLAUDE_CODE_HOST_SESSION_ID", "local_manager".into()),
            ("CLAUDE_CODE_SESSION_ID", "claude-manager".into()),
        ]);
        let ran = Command::new(self.root().join("bin/co"))
            .args(args)
            .current_dir(self.root())
            .env_clear()
            .envs(env)
            .output()?;
        match ran.status.success() {
            true => Ok(String::from_utf8(ran.stdout)?),
            false => Err(format!("co {args:?}: {}", String::from_utf8_lossy(&ran.stderr)).into()),
        }
    }
}

/// The company at work: its settings and its tasks, as each member acts on them.
pub(crate) struct Office {
    build: Build,
    config: Config,
    store: Store,
}

impl Office {
    /// The company with its settings in `build` and its tasks in `tasks`.
    pub(crate) fn of(build: &Path, tasks: &Path) -> Outcome<Office> {
        let build = Build::at(build);
        Ok(Office {
            config: Config::load(&build)?,
            store: Store::folder(tasks),
            build,
        })
    }

    /// The company as the member `local_<key>` acts on it.
    fn member(&self, key: &str) -> Company<'_> {
        Company {
            config: &self.config,
            build: &self.build,
            store: &self.store,
            session: session(&format!("local_{key}")),
            carry: Box::new(None::<Carry<'_>>),
            holds: Box::new(Quiet),
            questions: Box::new(Quiet),
        }
    }

    /// `local_<name>` on the staff as `name`, in `role`.
    fn hire(&self, name: &str, role: &str) -> Outcome {
        let hired = Change::Hired {
            at: "2026-12-17T10:00:00+00:00".parse::<At>()?,
            session: format!("local_{name}"),
            name: name.to_owned(),
            role: role.to_owned(),
            harness: String::new(),
        };
        let line = hired.line()?;
        self.store.log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line]))?;
        Ok(())
    }

    /// The approve of `key` on the first request of `task_id` at its head.
    fn approve(&self, github: &FakeGitHub, key: &str, task_id: &str) -> Outcome<Result<(), CompanyError>> {
        let reads = Reads {
            github,
            config: &self.config,
            approvals: &NoReviews,
        };
        let live = Live::read(&reads, &FIRST.parse()?, Some(&commit_id(HEAD)));
        let judged = self.member(key).verdict(&Judgment {
            task_id,
            subject: &subject(FIRST),
            decision: Some(Decision::Approve),
            sha: Some(&commit_id(HEAD)),
            checks: &[],
            note: "read",
            on_behalf: None,
            name: "",
            text: None,
            live: live.as_ref(),
            typed: None,
            words: &[],
            judged: &[],
            clone: None,
        });
        Ok(judged.map(drop))
    }

    /// The merge of `pr` at `head` by the manager `local_<key>`: the method, or why it did not merge.
    pub(crate) fn merge(
        &self,
        github: &FakeGitHub,
        key: &str,
        (pr, head): (&str, &str),
    ) -> Outcome<Result<MergeMethod, String>> {
        let request = MergeRequest {
            pr: pr.parse()?,
            sha: head.parse()?,
            joint: false,
            unnamed: None,
            read: None,
            decision: None,
            reverts: None,
        };
        let merging = Merging {
            github,
            acting: github,
            acts: Acts::read(self.build.path(), true)?,
            again: AskAgain {
                times: 1,
                apart: Duration::ZERO,
            },
            trunk: Trunk::default(),
        };
        let mut manager = self.member(key);
        let attempt = manager
            .merge(merging, slice::from_ref(&request), |_, _| ())
            .next()
            .ok_or("no attempt")?;
        if let Err(why) = attempt.merged {
            return Ok(Err(why.to_string()));
        }
        match github.merged.lock().map_err(|_| "the merges")?.as_slice() {
            [(url, sha, method)] if url == pr && sha == head => Ok(Ok(*method)),
            merges => Err(format!("{merges:?}").into()),
        }
    }
}

/// GitHub with `pr` open at `head` of `branch`, a change of `file`, its checks passed and nothing said.
pub(crate) fn github((pr, head): (&str, &str), branch: &str, file: &str) -> Outcome<FakeGitHub> {
    let mut github = FakeGitHub::new();
    github.add(pr, head, &[file]);
    let mut ci = ci_at(head, Some(RollupState::Success), branch, "main");
    ci.passed = vec!["tests".to_owned()];
    github.ci.insert(pr.to_owned(), ci);
    let state = MergeState {
        status: MergeStatus::Clean,
        decision: None,
        rebaseable: true,
        state: PrState::Open,
        stacked_on: None,
        into_default: true,
        by_itself: false,
        methods: ALL_METHODS,
    };
    github.merge_state.insert(pr.to_owned(), state);
    let activity = Activity {
        pushed: None,
        notes: Vec::new(),
        opener: Login::from(&*OWNER_LOGIN),
    };
    github.activities.insert(pr.to_owned(), activity);
    Ok(github)
}

/// Breaks, each in turn, in `sample`: empty `always` in `routing.toml`, and no review is missing;
/// leave `unled` out of a verdict, and its turn waits for a team lead; take `agents/reviewer.md` away, and no prompt is written; take `sample = true` out of `company.toml`, and an untouched
/// copy is served.
#[test]
fn a_copy_of_the_small_company_takes_a_request_to_its_merge() -> Outcome {
    let small = Small::open()?;
    let commit = small.push(&["build", "docs", "agents"], "The company");
    let roles = small.root().join("build/roles.toml");
    fs::write(&roles, fs::read_to_string(&roles)?.replace(NO_COMMIT, &commit))?;
    let refused = small.co(&["settings"]).expect_err("nobody filled it in").to_string();
    assert!(refused.contains("holds the sample's settings"), "{refused}");
    let settings = small.root().join("build/company.toml");
    fs::write(&settings, fs::read_to_string(&settings)?.replace("sample = true\n", ""))?;
    small.co(&["settings"])?;
    small.reads_acts()?;
    small.co(&["roles", "gen"])?;
    small.co(&["roles", "check"])?;
    small.push(&["build", ".claude"], "The prompts");
    small.co(&["task", "new", "--repo", REPO, "The first page"])?;

    let office = Office::of(&small.root().join("build"), &small.tasks())?;
    let task = "T-0001";
    office.hire("dev-1", "developer")?;
    office.hire("rev-1", "reviewer")?;
    office.member("manager").assign(&Assignment {
        task_id: &task.parse()?,
        role: "developer",
        member: "local_dev-1",
        name: "dev-1",
        repo: None,
        reviews: None,
    })?;
    let mut pr = opened(FIRST.parse()?, HEAD);
    pr.author = Login::from(&*OWNER_LOGIN);
    pr.bot = false;
    pr.head_branch = BRANCH.to_owned();
    let link = Link {
        pr,
        files: vec!["README.md".to_owned()],
        default: Some("main".to_owned()),
        from: LinkedFrom {
            branch: Some(BRANCH.to_owned()),
            head: Some(commit_id(HEAD)),
        },
    };
    office.member("dev-1").link(task, &link)?;
    let github = github((FIRST, HEAD), BRANCH, "README.md")?;
    office.approve(&github, "dev-1", task)??;
    let missing = || {
        office
            .member("manager")
            .empty_places(&github, &FIRST.parse().expect("a link"), &commit_id(HEAD))
    };
    assert_eq!(missing()?, Some(vec![vec!["developer".to_owned()]]));
    office.approve(&github, "rev-1", task)??;
    assert_eq!(missing()?, Some(Vec::new()));
    let judged = office.store.load(task)?;
    let turn = judged.turns(&mut NoCarry).turn(&pull(FIRST))?.ok_or("no turn")?;
    assert_eq!((turn.who, turn.notify), (Who::Merge, vec!["local_manager".to_owned()]));

    assert_eq!(
        office.merge(&github, "manager", (FIRST, HEAD))?,
        Ok(MergeMethod::Squash)
    );
    Ok(())
}

/// The small company without its reviewer: a developer reads a colleague's pull request by its own card. Breaks, each in
/// turn, in `co roles review`: ask the pin for the reviewer's prompt; send its reader to `agents/reviewer.md`.
#[test]
fn a_company_without_a_reviewer_has_a_developer_review() -> Outcome {
    let small = Small::open()?;
    let root = small.root();
    let edit = |file: &str, change: &dyn Fn(String) -> Option<String>| -> Outcome {
        let path = root.join(file);
        let text = change(fs::read_to_string(&path)?).ok_or("the sample reads otherwise")?;
        Ok(fs::write(&path, text)?)
    };
    fs::remove_file(root.join("agents/reviewer.md"))?;
    edit("docs/org.md", &|text| {
        let row = text.lines().find(|line| line.starts_with("| **Reviewer** |"))?;
        Some(text.replace(&format!("{row}\n"), ""))
    })?;
    edit("build/company.toml", &|text| Some(text.replace("sample = true\n", "")))?;
    let commit = small.push(&["build", "docs", "agents"], "The company");
    edit("build/roles.toml", &|text| {
        let (before, _) = text.split_once("[role.reviewer]")?;
        Some(before.replace(NO_COMMIT, &commit))
    })?;
    small.co(&["settings"])?;
    small.co(&["roles", "gen"])?;
    let pin = small.push(&["build", ".claude"], "The prompts");
    let review = [
        "roles",
        "review",
        FIRST,
        "--name",
        "review-1",
        "--manager",
        "local_manager",
        "--pin",
        &pin,
    ];
    let prompt = small.co(&review)?;
    assert!(
        prompt.contains(FIRST) && !prompt.contains("agents/reviewer.md"),
        "{prompt}"
    );
    Ok(())
}
