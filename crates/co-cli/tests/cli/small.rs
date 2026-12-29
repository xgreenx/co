//! The small company of `sample`, one developer and one reviewer, as somebody sets a copy of it up: a program of its own
//! reads its settings, writes its prompts and opens its first task, and a request of that task goes to its merge.

use std::{
    collections::BTreeMap,
    error::Error,
    ffi::OsString,
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::{
        PermissionsExt as _,
        symlink,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Output,
    },
    slice,
    time::Duration,
};

use co_core::{
    Acts,
    At,
    Build,
    ChangeName,
    Config,
    Decision,
    PrState,
    PullRequestRef,
    Refusal,
    Sha,
    TaskId,
    UnreadFiles,
    daemon::Request,
};
use co_fixtures::{
    github::{
        ALL_METHODS,
        FakeGitHub,
        OWNER_LOGIN,
        Repo as _,
        ci_at,
        opened,
    },
    tasks::{
        HEAD,
        commit_id,
        pull,
        repositories,
        session,
        subject,
    },
};
use co_github::{
    Activity,
    AskAgain,
    Carry,
    Login,
    MergeMethod,
    MergeState,
    MergeStatus,
    RollupState,
};
use co_lints::Gap;
use co_messages::queue::{
    HeldPr,
    Item,
};
use co_review::{
    company::{
        Assignment,
        Company,
        CompanyError,
    },
    holds::{
        HeadLints,
        Holds,
        Untold,
    },
    link::{
        Link,
        LinkedFrom,
    },
    live::{
        Live,
        Reads,
    },
    merge::{
        MergeRequest,
        Merging,
        Trunk,
    },
    verdict::Judgment,
};
use co_store::{
    Plan,
    log::LogRow as _,
    origin::NAMED,
    raised::{
        TaskQuestions,
        TellsQuestions,
    },
    roster::{
        Change,
        FOLDER,
    },
    spec::Spec,
    store::{
        Store,
        StoreError,
    },
    task::{
        NoCarry,
        NoReviews,
        TaskFile,
        Tasks as _,
        Who,
    },
};
use serde::de::IgnoredAny;
use tempfile::TempDir;

use crate::{
    ran::short_home,
    stand_in::{
        Answer,
        StandIn,
    },
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The company's repository, as its settings name it before anybody writes their own.
const REPO: &str = "your-login/your-company";
/// Its first pull request.
const FIRST: &str = "https://github.com/your-login/your-company/pull/1";
/// The branch of it.
const BRANCH: &str = "hello";

/// Nobody holds a pull request and nobody asked a question.
struct Quiet;

impl Holds for Quiet {
    fn on(&self, _: &PullRequestRef) -> Result<Vec<HeldPr>, Refusal> {
        Ok(Vec::new())
    }
}

impl HeadLints for Quiet {
    fn stops(
        &self,
        _: &ChangeName,
        _: &Sha,
        _: &UnreadFiles,
    ) -> Result<Option<Gap>, Refusal> {
        Ok(None)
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
    /// Its manager's home, short enough for the daemon's socket under it.
    user: TempDir,
}

impl Small {
    fn open() -> Outcome<Small> {
        let small = Small {
            home: tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?,
            user: short_home(),
        };
        let root = small.root();
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sample");
        Small::copy(&sample, &root)?;
        fs::hard_link(env!("CARGO_BIN_EXE_co"), root.join("bin/co-current"))?;
        symlink("../build/company.toml", root.join("bin/co-current.toml"))?;
        root.init("main");
        root.run(&[
            "remote",
            "add",
            "origin",
            &format!("https://github.com/{REPO}.git"),
        ]);
        let here = format!(
            "[url \"{}\"]\ninsteadOf = https://github.com/{REPO}.git\n",
            root.display()
        );
        fs::write(small.user.path().join(".gitconfig"), here)?;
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
        fs::write(
            acts.join("acts.toml"),
            "[press]\nmerge = \"program:land\"\n",
        )?;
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
        fs::write(
            acts.join("acts.toml"),
            format!("[program]\npath = [\"{}\"]\n", program.display()),
        )?;
        let refused = self.co(&run).expect_err("no folder").to_string();
        assert!(refused.contains("it is no folder"), "{refused}");
        Ok(fs::remove_dir_all(&acts)?)
    }

    /// Has its program read a proxy's address whose host has the shape of a credential, as `co update` does: it is refused
    /// by the variable's name, and the value stays unsaid. Break: check no value.
    fn reads_env(&self) -> Outcome {
        let settings = self.root().join("build/company.toml");
        let before = fs::read_to_string(&settings)?;
        let host = "sk-".to_owned() + &"a1".repeat(16);
        fs::write(
            &settings,
            format!("{before}\n[claude.env]\nHTTPS_PROXY = \"http://{host}\"\n"),
        )?;
        let refused = self
            .co(&["settings"])
            .expect_err("a credential")
            .to_string();
        assert!(
            refused.contains("HTTPS_PROXY in `env` under `[claude]` looks like"),
            "{refused}"
        );
        assert!(!refused.contains(&host), "{refused}");
        Ok(fs::write(&settings, before)?)
    }

    /// A file of a part that nobody can read leaves the names of the settings, which `co update` reads, and a part that is
    /// off is told with what adds it. Breaks: refuse for a part that nobody can tell; or bring another model than the
    /// company names.
    fn tells_parts(&self) -> Outcome {
        let hooks = self.root().join(".claude/settings.json");
        fs::create_dir_all(hooks.parent().ok_or("no folder")?)?;
        let before = fs::read(&hooks).ok();
        fs::write(&hooks, "{ \"hooks\": ")?;
        let memory = self.root().join("build/memory.toml");
        let usual = fs::read_to_string(&memory)?;
        let revision = "0123456789abcdef0123456789abcdef01234567";
        fs::write(
            &memory,
            format!(
                "{usual}\n[model]\nrepository = \"acme/small\"\nrevision = \"{revision}\"\npooling = \"mean\"\n"
            ),
        )?;
        let ran = self.run(&["settings"])?;
        fs::write(&memory, usual)?;
        let told = String::from_utf8(ran.stderr)?;
        assert!(ran.status.success() && !ran.stdout.is_empty(), "{told}");
        assert!(told.contains("Claude Code's hooks: unknown: "), "{told}");
        assert!(told.contains("co/acme/small/resolve/"), "{told}");
        assert!(told.contains("How to add a part: "), "{told}");
        match before {
            Some(before) => fs::write(&hooks, before)?,
            None => fs::remove_file(&hooks)?,
        }
        Ok(())
    }

    /// One that serves: its settings filled in and its prompts written on `main`.
    fn serving() -> Outcome<Small> {
        let small = Small::open()?;
        small.push(&["build", "docs", "agents"], "The company");
        let settings = small.root().join("build/company.toml");
        let filled = fs::read_to_string(&settings)?.replace("sample = true\n", "");
        fs::write(&settings, filled)?;
        small.co(&["roles", "gen"])?;
        small.push(&["build", ".claude"], "The prompts");
        Ok(small)
    }

    /// `co decision add` of words that ask for `asked`, a file of features, and hold for all rows of the task that
    /// records them, with `flags` beside it.
    fn decides(&self, asked: Option<&str>, flags: &[&str]) -> Outcome<Output> {
        let file = self.home.path().join("features.toml");
        let mut args = vec![
            "decision",
            "add",
            "--said",
            "2026-12-17",
            "--source",
            "words.md:1",
        ];
        args.extend([
            "--words",
            "Show me the pictures",
            "--settles",
            "pictures are shown",
        ]);
        args.extend([
            "--for",
            "task",
            "--rows",
            "all",
            "--ends",
            "task",
            "--replaces",
            "none",
        ]);
        args.extend(flags);
        if let Some(asked) = asked {
            fs::write(&file, asked)?;
            args.extend(["--features", file.to_str().ok_or("no text")?]);
        }
        self.run(&args)
    }

    /// Every file of its tasks with its text.
    fn written(&self) -> Outcome<BTreeMap<PathBuf, String>> {
        let mut written = BTreeMap::new();
        let mut folders = vec![self.tasks()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder)? {
                let path = entry?.path();
                // The lock's file counts its takers, those that were refused too.
                match path.is_dir() {
                    true => folders.push(path),
                    false if path.ends_with(".lock") => {}
                    false => {
                        drop(written.insert(path.clone(), fs::read_to_string(path)?))
                    }
                }
            }
        }
        Ok(written)
    }

    /// What `bin/co-current <args>` prints for the manager; a refusal fails the test with its words.
    fn co(&self, args: &[&str]) -> Outcome<String> {
        let ran = self.run(args)?;
        match ran.status.success() {
            true => Ok(String::from_utf8(ran.stdout)?),
            false => Err(format!(
                "co {args:?}: {}",
                String::from_utf8_lossy(&ran.stderr)
            )
            .into()),
        }
    }

    /// `bin/co-current <args>` run by the manager.
    fn run(&self, args: &[&str]) -> Outcome<Output> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let env: BTreeMap<&str, OsString> = BTreeMap::from([
            ("PATH", path),
            ("HOME", self.user.path().into()),
            ("CO_STORE", self.tasks().into()),
            (NAMED, self.root().into()),
            ("CLAUDE_CODE_HOST_SESSION_ID", "local_manager".into()),
            ("CLAUDE_CODE_SESSION_ID", "claude-manager".into()),
        ]);
        let mut co = Command::new(self.root().join("bin/co-current"));
        Ok(co
            .args(args)
            .current_dir(self.root())
            .env_clear()
            .envs(env)
            .output()?)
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
            lints: Box::new(Quiet),
            tests: Box::new(Untold),
            questions: Box::new(Quiet),
            stages: Box::new(Untold),
            moves: Box::new(Untold),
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
        self.store
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))?;
        Ok(())
    }

    /// The approve of `key` on the first request of `task_id` at its head.
    fn approve(
        &self,
        github: &FakeGitHub,
        key: &str,
        task_id: &str,
    ) -> Outcome<Result<(), CompanyError>> {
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
            taken: None,
            reading: &[],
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
            files: None,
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
pub(crate) fn github(
    (pr, head): (&str, &str),
    branch: &str,
    file: &str,
) -> Outcome<FakeGitHub> {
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
        base: "main".to_owned(),
        default_branch: "main".to_owned(),
        by_itself: false,
        landed: None,
        vetoers: Vec::new(),
        methods: ALL_METHODS,
    };
    github.merge_state.insert(pr.to_owned(), state);
    let activity = Activity {
        pushed: None,
        notes: Vec::new(),
        opener: Login::from(OWNER_LOGIN),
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
    small.push(&["build", "docs", "agents"], "The company");
    let refused = small
        .co(&["settings"])
        .expect_err("nobody filled it in")
        .to_string();
    assert!(refused.contains("holds the sample's settings"), "{refused}");
    let settings = small.root().join("build/company.toml");
    fs::write(
        &settings,
        fs::read_to_string(&settings)?.replace("sample = true\n", ""),
    )?;
    small.co(&["settings"])?;
    small.tells_parts()?;
    small.reads_acts()?;
    small.reads_env()?;
    small.co(&["roles", "gen"])?;
    small.co(&["roles", "check"])?;
    small.push(&["build", ".claude"], "The prompts");
    small.co(&[
        "task",
        "new",
        "--repo",
        REPO,
        "--goal",
        "The shop has a page.",
        "The first page",
    ])?;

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
    pr.author = Login::from(OWNER_LOGIN);
    pr.bot = false;
    pr.head_branch = BRANCH.to_owned();
    let link = Link {
        pr,
        files: vec!["README.md".to_owned()],
        default: Some("main".to_owned()),
        pushed: None,
        from: LinkedFrom {
            branch: Some(BRANCH.to_owned()),
            head: Some(commit_id(HEAD)),
        },
    };
    office.member("dev-1").link(task, &link)?;
    let github = github((FIRST, HEAD), BRANCH, "README.md")?;
    office.approve(&github, "dev-1", task)??;
    let missing = || {
        office.member("manager").empty_places(
            &github,
            &FIRST.parse().expect("a link"),
            &commit_id(HEAD),
        )
    };
    assert_eq!(missing()?, Some(vec![vec!["developer".to_owned()]]));
    office.approve(&github, "rev-1", task)??;
    assert_eq!(missing()?, Some(Vec::new()));
    let judged = office.store.load(task)?;
    let turn = judged
        .turns(&mut NoCarry)
        .turn(&pull(FIRST))?
        .ok_or("no turn")?;
    assert_eq!(
        (turn.who, turn.notify),
        (Who::Merge, vec!["local_manager".to_owned()])
    );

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
        let text =
            change(fs::read_to_string(&path)?).ok_or("the sample reads otherwise")?;
        Ok(fs::write(&path, text)?)
    };
    fs::remove_file(root.join("agents/reviewer.md"))?;
    edit("docs/org.md", &|text| {
        let row = text
            .lines()
            .find(|line| line.starts_with("| **Reviewer** |"))?;
        Some(text.replace(&format!("{row}\n"), ""))
    })?;
    edit("build/company.toml", &|text| {
        Some(text.replace("sample = true\n", ""))
    })?;
    small.push(&["build", "docs", "agents"], "The company");
    edit("build/roles.toml", &|text| {
        let (before, _) = text.split_once("[role.reviewer]")?;
        Some(before.to_owned())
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

/// A new row, as a file of features holds it.
const FILEVIEW: &str = r#"{ word = "Fileview", text = "pictures open", owner = "free (developer)", files = "page/", after = "any", points = 3 }"#;

/// A file of the features `(name, row)`, the work of `task`.
fn features(task: &str, features: &[(&str, &str)]) -> String {
    let mut file = format!("task = {task}\n");
    for (name, row) in features {
        file += &format!(
            "[[feature]]\narea = \"Chat\"\nname = \"{name}\"\nfeature = \"{name} open in place.\"\nrow = {row}\n"
        );
    }
    file
}

/// The file of features that `co decision add` prints is one it records, in a plan that asks for a row's plain words.
/// Breaks: print a file that does not read; or leave the words out of the row, which the plan then refuses.
#[test]
fn the_printed_file_of_features_is_recorded_with_the_plain_words_of_its_row() -> Outcome {
    let small = Small::serving()?;
    small.co(&[
        "task",
        "new",
        "--repo",
        REPO,
        "--goal",
        "The shop has a page.",
        "The first page",
    ])?;
    let tasks = small.tasks();
    let daemon = StandIn {
        home: small.user.path(),
        tasks: &tasks,
    };
    daemon.serve(|_: Request<IgnoredAny>| Answer::of(&Vec::<Item>::new()));
    let columns = "| task | owner | files it owns | after | points | feature | what | why | gives | state |\n";
    let plan = format!("# Plan\n\n{columns}{}|\n", "|---".repeat(10));
    fs::write(tasks.join("T-0001/plan.md"), &plan)?;

    let asked = String::from_utf8(small.decides(None, &["--task", "T-0001"])?.stdout)?;
    let file = asked
        .split_once("whose work each is:\n")
        .ok_or("no file")?
        .1;
    let lines = file.lines().take_while(|line| line.starts_with("    "));
    let file: String = lines.map(|line| format!("{line}\n")).collect();
    let file = file
        .replace("T-0002", "T-0001")
        .replace("what = \"…\"", "what = \"Pictures are shown.\"");
    let recorded = small.decides(Some(&file), &["--task", "T-0001"])?;
    let said = String::from_utf8_lossy(&recorded.stderr);
    assert!(recorded.status.success(), "{said}\n{file}");
    let office = Office::of(&small.root().join("build"), &tasks)?;
    let plan = Plan::from(office.store.text("T-0001", TaskFile::Plan)?.as_str());
    let row = plan.open_row("Fileview").ok_or("no row")?;
    let plain = row.plain.ok_or("no plain words")?;
    assert_eq!(
        (
            plain.what.as_str(),
            plain.why.as_deref(),
            plain.gives.as_deref()
        ),
        ("Pictures are shown.", Some("…"), Some("…"))
    );
    Ok(())
}

/// Words that ask for something new are recorded together with the task or subtask that builds it, or not at all.
/// Breaks, each in turn: record the words without the answer; open the task before the rows are checked, and a refused
/// file leaves it behind; ask for `--task` where the file opens one.
#[test]
fn the_owners_words_for_a_new_feature_come_with_its_work_or_not_at_all() -> Outcome {
    let small = Small::serving()?;
    let own = format!(
        r#"{{ title = "Pictures", repos = ["{REPO}"], goal = "Pictures of the shop." }}"#
    );
    small.co(&[
        "task",
        "new",
        "--repo",
        REPO,
        "--goal",
        "The shop has a page.",
        "The first page",
    ])?;
    let tasks = small.tasks();
    let daemon = StandIn {
        home: small.user.path(),
        tasks: &tasks,
    };
    daemon.serve(|_: Request<IgnoredAny>| Answer::of(&Vec::<Item>::new()));
    let before = small.written()?;

    let unsaid = small.decides(None, &["--task", "T-0001"])?;
    let [asked, said] = [unsaid.stdout, unsaid.stderr].map(String::from_utf8);
    let (asked, said) = (asked?, said?);
    assert_eq!(unsaid.status.code(), Some(1), "{asked}");
    assert!(
        asked.starts_with("Nothing is recorded yet."),
        "{asked}{said}"
    );
    let again = asked
        .trim_end()
        .lines()
        .last()
        .ok_or("no line to send again")?;
    assert!(
        again.starts_with("bin/co decision add ") && again.ends_with(" --feature '…'"),
        "{again}"
    );
    for wrong in [
        features(&own, &[("Files", FILEVIEW), ("Albums", FILEVIEW)]),
        features(&own, &[("Files", r#""Fileview""#)]),
        features(
            &own,
            &[("Files", &FILEVIEW.replace("points = 3", "points = 4"))],
        ),
        features(r#""T-0009""#, &[("Files", FILEVIEW)]),
        "[[feature]]\nname = \"Files\"\n".to_owned(),
    ] {
        let refused = small.decides(Some(&wrong), &[])?;
        assert!(!refused.status.success(), "{wrong}");
        assert_eq!(small.written()?, before, "{wrong}");
    }

    let asked = features(&own, &[("Files", FILEVIEW), ("Albums", r#""Fileview""#)]);
    let recorded = small.decides(Some(&asked), &[])?;
    let said = String::from_utf8_lossy(&recorded.stderr);
    assert!(recorded.status.success(), "{said}");
    let office = Office::of(&small.root().join("build"), &small.tasks())?;
    let opened = office.store.load("T-0002")?;
    assert_eq!(
        (opened.title.as_str(), opened.repos),
        ("Pictures", repositories(&[REPO]))
    );
    let row = |task: &str| -> Outcome<Vec<(String, String)>> {
        let plan = Plan::from(office.store.text(task, TaskFile::Plan)?.as_str());
        let row = plan.open_row("Fileview").ok_or("no row")?;
        Ok(row
            .features
            .iter()
            .map(|feature| (row.owner.clone(), feature.to_string()))
            .collect())
    };
    let built = |name: &str| ("free (developer)".to_owned(), name.to_owned());
    assert_eq!(row("T-0002")?, [built("Files"), built("Albums")]);
    let spec: Spec = office.store.text("T-0002", TaskFile::Spec)?.parse()?;
    for name in ["Files", "Albums"] {
        let stands = spec.feature(name).ok_or(name)?;
        assert_eq!(
            (stands.area.as_str(), stands.says.as_str()),
            ("Chat", &*format!("{name} open in place."))
        );
    }

    let asked = features(r#""T-0001""#, &[("Notes", FILEVIEW)]);
    let recorded = small.decides(Some(&asked), &["--task", "T-0001"])?;
    let said = String::from_utf8_lossy(&recorded.stderr);
    assert!(recorded.status.success(), "{said}");
    assert_eq!(row("T-0001")?, [built("Notes")]);
    assert_eq!(
        small
            .co(&["decision", "list", "T-0001"])?
            .matches("pictures are shown")
            .count(),
        1
    );
    Ok(())
}
