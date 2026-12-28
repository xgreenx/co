//! Which run may leave: clones with a GitHub of the test's own, a folder that shows what was pushed there.

use std::{
    collections::BTreeSet,
    error::Error,
    fs,
    io::Write,
    os::unix::fs::{
        PermissionsExt as _,
        symlink,
    },
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    sync::{
        Arc,
        atomic::{
            AtomicUsize,
            Ordering,
        },
    },
    thread,
    time::Duration,
};

use co_core::{
    At,
    Build,
    CommandRunner,
    Done,
    RoleKey,
    RunError,
    Sha,
    System,
};
use co_run::{
    Adder,
    Away,
    Built,
    Files,
    Folder,
    Goes,
    Heard,
    Host,
    InTurn,
    Job,
    Lane,
    Lanes,
    Machine,
    PickedTests,
    Reach,
    Runs,
    Search,
    Sends,
    Stays,
    Tests,
    What,
};
use tempfile::TempDir;

pub(crate) type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const SETTINGS: &str = r#"
programs = ["cargo test"]

[leaves]
programs = ["cargo test", "cargo check", "cargo clippy", "forge test", "npx playwright test"]
unpushed = ["acme/tool"]
unseen = ["private-", "fix-sec"]
front = ["next", "pin"]
threads = 4
pins = ["pnpm-lock.yaml"]
"#;
pub(crate) const TEST: [&str; 6] =
    ["cargo", "test", "--workspace", "--test", "cli", "layers"];
/// A line over code that macOS alone compiles.
const MAC: &str = "#[cfg(target_os = \"macos\")]\n";
const LONG_AGO: &str = "2000-01-01T00:00:00+00:00";
const LATER: &str = "2100-01-01T00:00:00+00:00";

/// A search that finds one word.
pub(crate) struct Finds;

impl Search for Finds {
    fn finds(
        &self,
        clone: &Path,
        base: &Sha,
        commit: &Sha,
    ) -> Result<Option<String>, String> {
        let changes = Command::new("git")
            .arg("-C")
            .arg(clone)
            .args([
                "diff",
                "--no-ext-diff",
                "--no-color",
                base.as_str(),
                commit.as_str(),
            ])
            .output()
            .map_err(|error| error.to_string())?;
        let found = String::from_utf8_lossy(&changes.stdout).contains("our-secret-name");
        Ok(found.then(|| "kept.txt:1: our-secret-name\n".to_owned()))
    }
}

/// A search that does not run.
struct Broken;

impl Search for Broken {
    fn finds(&self, _: &Path, _: &Sha, _: &Sha) -> Result<Option<String>, String> {
        Err("no words".to_owned())
    }
}

/// A network on which git says this of GitHub.
struct Says(&'static str);

impl CommandRunner for Says {
    fn run(&self, command: &co_core::Command) -> Result<Done, RunError> {
        if !command.argv().iter().any(|word| word == "ls-remote") {
            return System::default().run(command);
        }
        Ok(Done {
            program: "git".to_owned(),
            code: Some(128),
            signal: None,
            stdout: Vec::new(),
            stderr: self.0.as_bytes().to_vec(),
        })
    }
}

/// A clone, and the GitHub that shows its first commit.
pub(crate) struct Bench {
    folder: TempDir,
    clone: PathBuf,
    lanes: Lanes,
}

impl Bench {
    pub(crate) fn open() -> Outcome<Bench> {
        Bench::with(SETTINGS)
    }

    fn with(settings: &str) -> Outcome<Bench> {
        let folder = tempfile::tempdir()?;
        fs::write(folder.path().join("lanes.toml"), settings)?;
        let bench = Bench {
            clone: folder.path().join("clone"),
            lanes: Lanes::of(&Build::at(folder.path()))?,
            folder,
        };
        fs::create_dir(&bench.clone)?;
        bench.git(&["init", "-q", "-b", "trunk"])?;
        for (key, value) in [
            ("user.name", "Lin"),
            ("user.email", "lin@example.com"),
            ("commit.gpgsign", "false"),
            // Settings of a member's own, by which git writes otherwise for a person.
            ("color.ui", "always"),
            ("diff.external", "/usr/bin/true"),
        ] {
            bench.git(&["config", key, value])?;
        }
        bench.commit(&[("kept.txt", "committed\n")])?;
        bench.git(&["update-ref", "refs/remotes/origin/trunk", "HEAD"])?;
        bench.calls_default("trunk")?;
        let github = bench.shown().display().to_string();
        bench.git(&["clone", "-q", "--bare", ".", &github])?;
        Ok(bench)
    }

    /// The clone is told that origin's default branch is `branch`.
    fn calls_default(&self, branch: &str) -> Outcome {
        let named = format!("refs/remotes/origin/{branch}");
        self.git(&["symbolic-ref", "refs/remotes/origin/HEAD", &named])?;
        Ok(())
    }

    pub(crate) fn folder(&self) -> &Path {
        self.folder.path()
    }

    pub(crate) fn shown(&self) -> PathBuf {
        self.folder.path().join("github/acme/tool")
    }

    pub(crate) fn git_in(folder: &Path, words: &[&str]) -> Outcome<String> {
        let done = Command::new("git")
            .arg("-C")
            .arg(folder)
            .args(words)
            .output()?;
        if !done.status.success() {
            return Err(format!(
                "git {words:?}: {}",
                String::from_utf8_lossy(&done.stderr)
            )
            .into());
        }
        Ok(String::from_utf8(done.stdout)?.trim().to_owned())
    }

    pub(crate) fn git(&self, words: &[&str]) -> Outcome<String> {
        Bench::git_in(&self.clone, words)
    }

    pub(crate) fn put(&self, file: &str, text: impl AsRef<[u8]>) -> Outcome {
        let path = self.clone.join(file);
        fs::create_dir_all(path.parent().ok_or("no folder")?)?;
        Ok(fs::write(path, text)?)
    }

    /// Commits these files.
    pub(crate) fn commit(&self, files: &[(&str, &str)]) -> Outcome<Sha> {
        for (file, text) in files {
            self.put(file, text)?;
            self.git(&["add", file])?;
        }
        self.git(&["commit", "-q", "--no-verify", "-m", "more"])?;
        self.head()
    }

    pub(crate) fn head(&self) -> Outcome<Sha> {
        Ok(self.git(&["rev-parse", "HEAD"])?.parse()?)
    }

    /// Pushes the clone's commit to `branch`.
    pub(crate) fn push(&self, branch: &str) -> Outcome {
        let to = self.shown().display().to_string();
        self.git(&[
            "push",
            "-q",
            "--no-verify",
            &to,
            &format!("HEAD:refs/heads/{branch}"),
        ])?;
        Ok(())
    }

    /// `HEAD` is what the clone has of the default branch.
    fn fetched(&self) -> Outcome {
        self.git(&["update-ref", "refs/remotes/origin/trunk", "HEAD"])
            .map(drop)
    }

    /// The tree of the clone's files with this one, as the queue writes it, and git knows the file.
    pub(crate) fn edited(&self, file: &str, text: impl AsRef<[u8]>) -> Outcome<Sha> {
        self.put(file, text)?;
        self.git(&["add", file])?;
        Ok(self.git(&["write-tree"])?.parse()?)
    }

    /// The same, where git does not know the file.
    fn loose(&self, file: &str, text: &str) -> Outcome<Sha> {
        let index = self.git(&["write-tree"])?;
        let tree = self.edited(file, text)?;
        self.git(&["read-tree", &index])?;
        Ok(tree)
    }

    /// A run of `command` on the clone's commit.
    pub(crate) fn run(&self, command: &[&str]) -> Outcome<What> {
        Ok(What {
            owner: "dev-1".to_owned(),
            task: None,
            row: None,
            repo: Some("acme/tool".parse()?),
            clone: self.clone.clone(),
            folder: PathBuf::new(),
            commit: Some(self.head()?),
            branch: None,
            tree: Some(self.git(&["rev-parse", "HEAD^{tree}"])?.parse()?),
            command: command.iter().map(|word| (*word).to_owned()).collect(),
            lane: Lane::Away,
            front: None,
            alone: false,
            mac: None,
            server: None,
            public: false,
            part: None,
            in_turn: None,
            picked: None,
            adder: Adder::default(),
            github: None,
        })
    }

    /// A run of tests on the files `tree`.
    pub(crate) fn of(&self, tree: Sha) -> Outcome<What> {
        Ok(What {
            tree: Some(tree),
            ..self.run(&TEST)?
        })
    }

    fn asks<T>(
        &self,
        search: &dyn Search,
        runner: &dyn CommandRunner,
        ask: impl FnOnce(&Away<'_>) -> T,
    ) -> Outcome<T> {
        let github = format!("file://{}", self.folder.path().join("github").display());
        Ok(ask(&Away {
            leaves: self.lanes.leaving().ok_or("nothing leaves")?,
            github: &github,
            search,
            runner,
        }))
    }

    fn since(&self, what: &What, added: &str) -> Outcome<Result<Job, Stays>> {
        let added: At = added.parse()?;
        self.asks(&Finds, &System::default(), |away| {
            away.job(what, added, None)
        })
    }

    pub(crate) fn job(&self, what: &What) -> Outcome<Job> {
        Ok(self.since(what, LATER)??)
    }

    /// The files of `what` in which another machine leaves code for macOS unbuilt.
    fn unbuilt(&self, what: &What) -> Outcome<BTreeSet<String>> {
        Ok(self.job(what)?.unbuilt(&self.clone, &System::default())?)
    }

    fn goes(&self, what: &What) -> Outcome<Goes> {
        let added: At = LATER.parse()?;
        self.asks(&Finds, &System::default(), |away| away.goes(what, added))
    }

    /// `what` stays, and `why` is part of the reason.
    fn stays(&self, why: &str, what: &What) -> Outcome<Stays> {
        self.stays_since(why, what, LATER)
    }

    fn stays_since(&self, why: &str, what: &What, added: &str) -> Outcome<Stays> {
        let stays = self
            .since(what, added)?
            .err()
            .ok_or_else(|| format!("it goes: {why}: {what:?}"))?;
        assert!(stays.to_string().contains(why), "{why}: {stays}");
        Ok(stays)
    }
}

/// GitHub, which says that the tests passed and keeps what the run pushed.
#[derive(Default)]
pub(crate) struct Github {
    /// Where it holds the repository; nowhere for one that hears of no commit.
    pub(crate) shown: PathBuf,
    /// A pipe that hears once the branch is there, where the tests then go on without an end.
    pub(crate) line: Option<PathBuf>,
    /// The queue's folder, where the run leaves its number for its commit.
    pub(crate) queue: PathBuf,
}

impl Tests for Github {
    fn ended(
        &self,
        (id, job): (u64, &Job),
        log: &mut dyn Write,
        push: &dyn Fn() -> Result<(), Stays>,
    ) -> Result<i32, Stays> {
        let odd = |error: Box<dyn Error>| Stays::Shut(error.to_string());
        Runs::at(&self.queue)
            .and_then(|runs| runs.hears_of(&job.commit, id))
            .map_err(|error| odd(error.into()))?;
        push()?;
        let holds = [
            "for-each-ref",
            "--format=%(refname)",
            "--points-at",
            job.commit.as_str(),
        ];
        let holds = Bench::git_in(&self.shown, &holds).map_err(odd)?;
        let list = match job.hosted {
            Some(Host::Mac) => {
                let list = format!("{}:macos-tests.txt", job.commit);
                Bench::git_in(&self.shown, &["show", &list]).map_err(odd)?
            }
            _ => "every test".to_owned(),
        };
        writeln!(log, "{holds} runs {}", list.replace('\n', ", "))
            .map_err(|error| odd(error.into()))?;
        if let Some(line) = &self.line {
            let told = fs::write(line, "up\n");
            told.map_err(|error| odd(error.into()))?;
            loop {
                thread::park();
            }
        }
        Ok(0)
    }
}

/// Counts the programs that start.
#[derive(Default)]
struct Counts(AtomicUsize);

impl CommandRunner for Counts {
    fn run(&self, command: &co_core::Command) -> Result<Done, RunError> {
        self.0.fetch_add(1, Ordering::Relaxed);
        System::default().run(command)
    }
}

/// Counts the calls of git that hold a word.
struct Calls {
    word: &'static str,
    seen: AtomicUsize,
}

impl Calls {
    fn of(word: &'static str) -> Calls {
        Calls {
            word,
            seen: AtomicUsize::default(),
        }
    }

    fn seen(&self) -> usize {
        self.seen.load(Ordering::Relaxed)
    }
}

impl CommandRunner for Calls {
    fn run(&self, command: &co_core::Command) -> Result<Done, RunError> {
        let holds = command.argv().iter().any(|word| word == self.word);
        self.seen.fetch_add(usize::from(holds), Ordering::Relaxed);
        System::default().run(command)
    }
}

/// Break: ask GitHub again what the look has asked, or ask it for a run that no machine takes.
#[test]
fn a_look_that_began_early_is_the_one_question_to_github() -> Outcome {
    let bench = Bench::open()?;
    let what = bench.run(&TEST)?;
    let github = format!("file://{}", bench.folder().join("github").display());
    let asked = Arc::new(Calls::of("ls-remote"));
    let hears = Github::default();
    let sends = |machine| -> Outcome<Sends<'_>> {
        Ok(Sends {
            leaves: bench.lanes.leaving().ok_or("nothing leaves")?.clone(),
            github: &github,
            search: &Finds,
            runner: asked.clone(),
            machine,
            tests: &hears,
        })
    };
    let repo = "acme/tool".parse()?;
    let there = sends(Ok(Machine {
        call: Reach::Program(Vec::new()),
        opens: Duration::ZERO,
        silent: Duration::ZERO,
        kept: 0,
    }))?;
    let look = there.look(&bench.clone, &repo).ok_or("no look")?;
    assert_eq!(there.goes(&what, LATER.parse()?, Some(look)), Goes::There);
    assert_eq!(asked.seen(), 1);
    assert_eq!(there.goes(&what, LATER.parse()?, None), Goes::There);
    assert_eq!(asked.seen(), 2);

    let nowhere = sends(Err(Stays::Here("there is no other machine".to_owned())))?;
    assert!(nowhere.look(&bench.clone, &repo).is_none());
    Ok(())
}

/// Break: look for the branches that hold a commit where one of them ends at it.
#[test]
fn the_branches_are_listed_once_for_a_branch_s_last_commit() -> Outcome {
    let bench = Bench::open()?;
    bench.git(&["checkout", "-q", "-b", "work", "trunk"])?;
    bench.commit(&[("src/a.rs", "fn f() {}\n")])?;
    let (last, added) = (bench.run(&TEST)?, LATER.parse::<At>()?);
    let lists = Calls::of("for-each-ref");
    bench.asks(&Finds, &lists, |away| away.goes(&last, added))?;
    assert_eq!(lists.seen(), 1);

    bench.commit(&[("src/b.rs", "fn g() {}\n")])?;
    let lists = Calls::of("for-each-ref");
    bench.asks(&Finds, &lists, |away| away.goes(&last, added))?;
    assert_eq!(
        lists.seen(),
        2,
        "a commit behind the last one is looked for"
    );
    Ok(())
}

/// Break: start one git for each file, or for each branch that nobody may see.
#[test]
fn as_many_programs_start_for_many_files_as_for_two() -> Outcome {
    let started = |many: usize, command: &[&str]| -> Outcome<usize> {
        let bench = Bench::open()?;
        for at in 0..many {
            bench.git(&["checkout", "-q", "-b", &format!("private-{at}"), "trunk"])?;
            bench.commit(&[(&format!("hidden{at}"), &format!("{at}\n"))])?;
        }
        bench.git(&["checkout", "-q", "-b", "work", "trunk"])?;
        for at in 0..many {
            let test = format!("{MAC}#[test]\nfn on_mac_{at}() {{}}\n");
            bench.commit(&[
                (&format!("tests/mac{at}.rs"), &test),
                (&format!("src/s{at}.rs"), "fn f() {}\n"),
            ])?;
        }
        let what = bench.run(command)?;
        let counts = Counts::default();
        let added: At = LATER.parse()?;
        bench.asks(&Finds, &counts, |away| away.goes(&what, added))?;
        Ok(counts.0.into_inner())
    };
    for command in [&TEST[..], &["cargo", "check"]] {
        assert_eq!(started(12, command)?, started(2, command)?, "{command:?}");
    }
    Ok(())
}

#[test]
fn a_run_of_a_commit_that_github_shows_goes_as_it_is() -> Outcome {
    let bench = Bench::open()?;
    let what = bench.run(&TEST)?;
    let job = bench.job(&what)?;
    assert_eq!(Some(&job.commit), what.commit.as_ref());
    assert_eq!(
        (job.repo.as_str(), &job.command),
        ("acme/tool", &what.command)
    );
    assert_eq!(bench.goes(&what)?, Goes::There);
    Ok(())
}

/// Breaks: leave out the check of `mac`, of `front`, or of the words; or keep every run in front.
#[test]
fn a_run_for_this_machine_and_words_that_a_shell_reads_stay() -> Outcome {
    let bench = Bench::open()?;
    let what = bench.run(&TEST)?;
    let mac = Some("it asks launchd".to_owned());
    bench.stays(
        "for this machine",
        &What {
            mac,
            ..what.clone()
        },
    )?;
    let front = |front: &str| What {
        front: Some(front.to_owned()),
        ..what.clone()
    };
    for reason in ["logs", "measurement"] {
        bench.stays("needs this machine", &front(reason))?;
    }
    for reason in ["next", "pin"] {
        bench.job(&front(reason))?;
    }
    for word in [
        "/opt/a/b",
        "--manifest-path=/opt/a",
        "../other",
        "$HOME",
        "a b",
        "x;y",
        "~/x",
        "-L/opt/a/b",
        "-Lb/c",
        "x:/opt/a",
        "x,/opt/a",
        "",
        "a\nb",
        "ä",
    ] {
        bench.stays("plain words", &bench.run(&["cargo", "test", word])?)?;
    }
    for word in ["a/b", "crates/co-run", "--test=a/b", "a::b", "co_run@0.1.0"] {
        bench.job(&bench.run(&["cargo", "test", word])?)?;
    }
    let quoted = bench.stays(
        "each word by itself",
        &bench.run(&["cargo", "test", "--test store numbers"])?,
    )?;
    assert!(matches!(quoted, Stays::Amiss(_)));
    Ok(())
}

/// Break: leave out the check of the program.
#[test]
fn a_command_that_is_asked_for_more_than_its_text_stays() -> Outcome {
    let bench = Bench::open()?;
    for command in [
        &["cargo", "build", "--release"][..],
        &["all-tests"],
        &["cargo"],
        &["npx", "playwright", "install"],
        &["npx", "x", "test"],
    ] {
        bench.stays("does not answer", &bench.run(command)?)?;
    }
    Ok(())
}

/// Break: take each error of the call for GitHub's no.
#[test]
fn a_hidden_repository_never_goes_and_a_lost_network_passes() -> Outcome {
    let bench = Bench::open()?;
    let what = bench.run(&TEST)?;
    let added: At = LATER.parse()?;
    let said =
        |says| bench.asks(&Finds, &Says(says), |away| away.job(&what, added, None));
    let hidden = said(
        "fatal: could not read Username for 'https://github.com': terminal prompts disabled",
    )?;
    assert!(matches!(hidden, Err(Stays::Here(why)) if why.contains("no stranger")));
    let lost =
        said("fatal: unable to access 'https://github.com/': Could not resolve host")?;
    assert!(matches!(lost, Err(Stays::Shut(why)) if why.contains("does not answer")));
    Ok(())
}

/// Break: take `main` for the default branch of a project that calls another one so.
#[test]
fn a_project_whose_default_branch_has_another_name_goes() -> Outcome {
    let bench = Bench::open()?;
    let github = bench.shown();
    Bench::git_in(&github, &["branch", "-m", "trunk", "line"])?;
    // A branch of that name is one like the others.
    bench.git(&["commit", "-q", "--allow-empty", "-m", "aside"])?;
    bench.git(&[
        "push",
        "-q",
        "--no-verify",
        &github.display().to_string(),
        "HEAD:refs/heads/main",
    ])?;
    bench.git(&["reset", "-q", "--hard", "HEAD^"])?;
    let what = bench.run(&TEST)?;
    let job = bench.job(&what)?;
    assert_eq!(Some(&job.commit), what.commit.as_ref());
    assert_eq!(job.shown, what.commit);

    Bench::git_in(&github, &["symbolic-ref", "HEAD", "refs/heads/none"])?;
    bench.stays("no default branch", &what)?;
    Ok(())
}

/// Break: leave the scheme open, or let git read the clone's word for GitHub's address.
#[test]
fn github_is_asked_by_its_address_s_scheme_alone() -> Outcome {
    let bench = Bench::open()?;
    let ran = bench.folder.path().join("ran");
    let other = bench.folder.path().join("other");
    Bench::git_in(
        bench.folder.path(),
        &["clone", "-q", &bench.shown().display().to_string(), "other"],
    )?;
    let words = [
        "-c",
        "user.name=Lin",
        "-c",
        "user.email=lin@example.com",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "next",
    ];
    Bench::git_in(&other, &words)?;
    Bench::git_in(
        &other,
        &["push", "-q", "--no-verify", "origin", "HEAD:trunk"],
    )?;
    let github = format!("file://{}", bench.folder.path().join("github").display());
    bench.git(&[
        "config",
        &format!("url.ext::sh -c touch% {} #.insteadOf", ran.display()),
        &github,
    ])?;
    bench.git(&["config", "protocol.ext.allow", "always"])?;
    let shut = bench.stays("does not hand out its main", &bench.run(&TEST)?)?;
    assert!(matches!(shut, Stays::Shut(_)));
    assert!(!ran.exists());
    Ok(())
}

/// Break: name each head that GitHub shows to git, and a clone that fetches what it lacks fetches them one after another.
#[test]
fn a_clone_that_fetches_on_demand_fetches_no_head_it_lacks() -> Outcome {
    let bench = Bench::open()?;
    let github = bench.shown();
    for key in ["uploadpack.allowFilter", "uploadpack.allowAnySHA1InWant"] {
        Bench::git_in(&github, &["config", key, "true"])?;
    }
    let from = format!("file://{}", github.display());
    Bench::git_in(
        bench.folder.path(),
        &["clone", "-q", "--filter=blob:none", &from, "partial"],
    )?;
    let theirs = bench.commit(&[("theirs.txt", "of another branch\n")])?;
    bench.push("theirs")?;
    let partial = Bench {
        clone: bench.folder.path().join("partial"),
        ..bench
    };
    assert_eq!(partial.job(&partial.run(&TEST)?)?.commit, partial.head()?);
    let holds = Command::new("git")
        .env("GIT_NO_LAZY_FETCH", "1")
        .arg("-C")
        .arg(&partial.clone)
        .args(["cat-file", "-e", theirs.as_str()])
        .output()?;
    assert!(!holds.status.success(), "it fetched {theirs}");
    Ok(())
}

/// Break: leave out the fetch, and the clone's newest commit of `main` counts as the run's own change.
#[test]
fn a_clone_behind_main_still_sends_its_run_from_the_main_it_has() -> Outcome {
    let bench = Bench::open()?;
    let has = bench.commit(&[("src/disk.rs", &format!("{MAC}fn file_of() {{}}\n"))])?;
    bench.push("trunk")?;
    bench.fetched()?;
    let other = bench.folder.path().join("other");
    Bench::git_in(
        bench.folder.path(),
        &["clone", "-q", &bench.shown().display().to_string(), "other"],
    )?;
    let words = [
        "-c",
        "user.name=Lin",
        "-c",
        "user.email=lin@example.com",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "next",
    ];
    Bench::git_in(&other, &words)?;
    Bench::git_in(
        &other,
        &["push", "-q", "--no-verify", "origin", "HEAD:trunk"],
    )?;
    let refs = bench.git(&["for-each-ref"])?;
    let what = What {
        tree: Some(bench.edited("kept.txt", "edited\n")?),
        ..bench.run(&["cargo", "check"])?
    };
    let goes = bench.job(&what)?.commit;
    assert_eq!(
        bench.git(&["rev-parse", &format!("{goes}^")])?,
        has.as_str()
    );
    assert_eq!(bench.git(&["for-each-ref"])?, refs);
    Ok(())
}

/// Breaks: end each run with one answer; or give an ordinary one the answer that ends it.
#[test]
fn whoever_adds_a_run_hears_why_it_stays_and_what_to_mend() -> Outcome {
    let bench = Bench::open()?;
    let what = bench.run(&TEST)?;
    let alone = |what: &What| What {
        server: Some("its code is another's".to_owned()),
        ..what.clone()
    };
    let logs = What {
        front: Some("logs".to_owned()),
        ..what.clone()
    };
    assert!(matches!(bench.goes(&logs)?, Goes::Here(_)));
    assert!(matches!(bench.goes(&alone(&logs))?, Goes::Not(_)));
    let none = What {
        repo: Some("acme/none".parse()?),
        ..alone(&what)
    };
    assert!(
        matches!(bench.goes(&none)?, Goes::Here(_)),
        "it waits for GitHub"
    );
    let local = bench.commit(&[("src/plain.rs", "fn local() {}\n")])?;
    bench.git(&["checkout", "-q", "--detach", local.as_str()])?;
    bench.git(&["branch", "-q", "-f", "trunk", "HEAD^"])?;
    let Goes::Not(why) = bench.goes(&bench.run(&TEST)?)? else {
        return Err("a commit on no branch goes".into());
    };
    assert!(
        why.contains("no branch holds it: --mac unpublished")
            && why.contains("else git switch -c"),
        "{why}"
    );
    Ok(())
}

/// Breaks: leave out the names a run picks tests by, or those in a module for macOS as a whole; count a function that is no
/// test, a test of another program, or a part of
/// a name where a whole one stands; keep a test or a check of such a file here; miss it among the files left unbuilt; or
/// count what `cfg!` alone tells apart. Keep a run whose name picks a test of every system too; let one go for a test that
/// macOS alone runs, or for another name's sake; count a test's name without its
/// module; or count the tests of a crate that the run does not name.
#[test]
fn a_test_goes_beside_code_for_macos_unless_macos_alone_runs_it() -> Outcome {
    let bench = Bench::open()?;
    bench.commit(&[
        ("tests/main.rs", &format!("{MAC}mod launch;\nmod plain;\n")),
        (
            "tests/launch.rs",
            "fn helps() {}\n\n#[test]\nfn starts() {}\n",
        ),
        ("tests/plain.rs", "fn adds() {}\n"),
        (
            "tests/power.rs",
            &format!("{MAC}#[test]\nfn a_lid_closes() {{}}\n"),
        ),
    ])?;
    bench.commit(&[
        ("src/lib.rs", &format!("{MAC}mod kernel;\n")),
        ("src/kernel.rs", "fn file() {}\n"),
        ("src/disk.rs", &format!("{MAC}fn file_of() {{}}\n")),
        (
            "src/asks.rs",
            "fn asks() -> bool {\n    cfg!(target_os = \"macos\")\n}\n",
        ),
    ])?;
    for command in [
        &["cargo", "test"][..],
        &["cargo", "test", "--test", "launch", "adds"],
        &["cargo", "test", "--test", "launch", "helps"],
        &["cargo", "test", "file"],
        &["cargo", "test", "-p=launch", "--test=launch", "adds"],
        &["cargo", "test", "--test", "main", "lid"],
        &["cargo", "test", "--test", "power", "lid::"],
        &["cargo", "test", "--test", "power", "plain::lid"],
        &["cargo", "test", "--test", "power", "plain::lid::adds"],
    ] {
        bench.job(&bench.run(command)?)?;
    }
    for command in [
        &["cargo", "test", "--workspace", "launch"][..],
        &["cargo", "test", "--workspace", "launch::starts"],
        &["cargo", "test", "--test", "launch", "starts"],
        &["cargo", "test", "--workspace", "lid"],
        &["cargo", "test", "--test", "power", "lid"],
        &["cargo", "test", "--test", "power", "a_lid"],
    ] {
        bench.stays("picks tests for macOS", &bench.run(command)?)?;
    }
    bench.commit(&[
        ("tests/launch/rest.rs", "#[test]\nfn a_place_starts() {}\n"),
        ("tests/main/rest.rs", "#[test]\nfn adds() {}\n"),
        (
            "crates/lamp/tests/bulb.rs",
            &format!("{MAC}#[test]\nfn it_dims() {{}}\n"),
        ),
        ("crates/desk/tests/bulb.rs", "#[test]\nfn one_dims() {}\n"),
        (
            "tests/power.rs",
            &format!(
                "#[test]\nfn a_lid_opens() {{}}\n\n{MAC}#[test]\nfn a_lid_closes() {{}}\n\n{MAC}#[test]\nfn it_restarts() {{}}\n"
            ),
        ),
    ])?;
    let left_out = |command: &[&str]| -> Outcome<Vec<String>> {
        let what = bench.run(command)?;
        let job = bench.job(&what)?;
        let left = job.left_out(&what.command, &bench.clone, &System::default())?;
        Ok(left.into_iter().collect())
    };
    assert_eq!(left_out(&["cargo", "test", "rest"])?, ["it_restarts"]);
    let closes = ["a_lid_closes"];
    assert_eq!(
        left_out(&["cargo", "test", "--test", "power", "lid"])?,
        closes
    );
    assert_eq!(
        left_out(&["cargo", "test", "--test", "power", "lid", "a_lid_opens"])?,
        closes
    );
    assert_eq!(
        left_out(&["cargo", "test", "--test", "power"])?,
        ["a_lid_closes", "it_restarts"]
    );
    assert_eq!(
        left_out(&["cargo", "test", "--test", "power", "opens"])?,
        [""; 0]
    );
    for command in [
        &["cargo", "test", "--test", "power", "lid_closes"][..],
        &["cargo", "test", "--test", "power", "opens", "closes"],
        &["cargo", "test", "--workspace", "launch"],
        &["cargo", "test", "-p", "lamp", "--test", "bulb", "dims"],
    ] {
        bench.stays("picks tests for macOS", &bench.run(command)?)?;
    }
    for verb in ["check", "clippy"] {
        let files = bench.unbuilt(&bench.run(&["cargo", verb])?)?;
        assert!(files.contains("src/disk.rs"), "{files:?}");
    }
    bench.fetched()?;
    bench.push("trunk")?;
    assert!(
        bench.unbuilt(&bench.run(&["cargo", "check"])?)?.is_empty(),
        "main holds it"
    );
    Ok(())
}

/// A check goes after each change of `text`, and its job says where another machine leaves code for macOS unbuilt.
fn checks(text: &str, changes: &[(&str, &str, bool)]) -> Outcome<Bench> {
    let bench = Bench::open()?;
    bench.commit(&[("src/lib.rs", text), ("src/kernel.rs", "fn file() {}\n")])?;
    bench.push("trunk")?;
    bench.fetched()?;
    for (before, after, unbuilt) in changes {
        assert!(text.contains(before), "{before}");
        bench.commit(&[("src/lib.rs", &text.replace(before, after))])?;
        let what = bench.run(&["cargo", "check"])?;
        let files = bench.unbuilt(&what)?;
        assert_eq!(
            files.contains("src/lib.rs"),
            *unbuilt,
            "{before:?} to {after:?}: {files:?}"
        );
    }
    bench.commit(&[("src/lib.rs", text), ("src/kernel.rs", "fn file() { }\n")])?;
    Ok(bench)
}

/// Breaks: ask whether the file holds such code; end an item at its arguments; leave out a module's own file; or leave out
/// what the change takes out.
#[test]
fn a_job_says_where_the_changed_lines_are_for_macos() -> Outcome {
    let text = format!(
        "fn one() {{}}\n\n{MAC}#[allow(dead_code)]\nfn two(\n    a: u8,\n) -> u8 {{\n    a\n}}\n\n\
         #[cfg(not(target_os = \"macos\"))]\nfn three() {{}}\n\nfn five() -> bool {{\n    cfg!(target_os = \"macos\")\n}}\n\n\
         {MAC}mod kernel;\n\nfn four() {{}}\n"
    );
    let module = format!("{MAC}mod kernel;\n\n");
    let allowed = format!("{MAC}#[allow");
    let bench = checks(
        &text,
        &[
            ("one() {}", "one() { }", false),
            ("four() {}", "four() { }", false),
            ("three() {}", "three() { }", false),
            ("    cfg!", "    !cfg!", false),
            ("    a\n", "    a + 1\n", true),
            ("a: u8", "a: u16", true),
            ("mod kernel", "pub mod kernel", true),
            ("    a\n", "", true),
            (&module, "", true),
            (&allowed, "#[allow", true),
            ("fn one() {}\n\n", "", false),
        ],
    )?;
    let files = bench.unbuilt(&bench.run(&["cargo", "clippy"])?)?;
    assert!(files.contains("src/kernel.rs"), "{files:?}");
    Ok(())
}

/// Breaks: ask for the changed lines alone; or leave out an item's arguments and fields, the end of its arguments, an import,
/// an attribute over one line or many, or what the change takes out.
#[test]
fn a_job_says_where_code_for_macos_names_what_changes_beside_it() -> Outcome {
    let text = format!(
        "use std::fs;\nuse std::path::{{\n    Path,\n    PathBuf,\n}};\n\npub const fn helper(\n    a: u32,\n) -> u32 {{\n    \
         let own = a;\n    own\n}}\n\n#[derive(\n    Clone,\n    Debug,\n)]\n#[repr(C)]\nstruct Entry {{\n    size: u64,\n}}\n\n\
         #[must_use]\nfn other() {{}}\n\n{MAC}fn mac(path: &Path, own: Entry) {{\n    fs::read(helper(1));\n}}\n"
    );
    checks(
        &text,
        &[
            ("const fn helper", "fn helper", true),
            ("    a: u32,\n", "    a: u32,\n    b: u32,\n", true),
            (") -> u32 {", ") -> u64 {", true),
            ("    size: u64", "    large: u64", true),
            ("use std::fs;\n", "", true),
            ("    Path,\n", "", true),
            ("    PathBuf,\n", "", false),
            ("    Debug,\n", "", true),
            ("#[repr(C)]\n", "", true),
            ("#[must_use]\n", "", false),
            ("let own = a", "let own = a + 1", false),
            ("fn other() {}", "fn others() {}", false),
        ],
    )
    .map(drop)
}

/// Breaks: leave a new file out; name one that git ignores or that browser tests left behind; or tell git of it, by which
/// the next `git restore .` empties it.
#[test]
fn a_new_file_goes_and_the_clone_s_index_stays() -> Outcome {
    let bench = Bench::open()?;
    fs::write(bench.clone.join(".git/info/exclude"), "*.log\n")?;
    fs::create_dir_all(bench.clone.join("web/test-results"))?;
    for file in ["loose.txt", "own.log", "web/test-results/last.json"] {
        fs::write(bench.clone.join(file), "new\n")?;
    }
    let what = bench.of(Files::of(&bench.clone)?.tree)?;
    assert_eq!(what.new_files()?, ["loose.txt"]);
    let goes = bench.job(&what)?.commit;
    let files = bench.git(&["ls-tree", "-r", "--name-only", goes.as_str()])?;
    assert_eq!(files, "kept.txt\nloose.txt");
    assert_eq!(bench.git(&["ls-files"])?, "kept.txt");
    bench.git(&["restore", "."])?;
    assert_eq!(fs::read_to_string(bench.clone.join("loose.txt"))?, "new\n");
    Ok(())
}

/// Breaks: let it go; or leave out a file of such a folder that git knows.
#[test]
fn what_browser_tests_left_behind_does_not_go() -> Outcome {
    let bench = Bench::open()?;
    let left = bench.edited("kept.txt", "edited\n")?;
    let tree = bench.loose("web/test-results/.last-run.json", "{}\n")?;
    let goes = bench.job(&bench.of(tree)?)?.commit;
    assert_eq!(
        bench.git(&["rev-parse", &format!("{goes}^{{tree}}")])?,
        left.as_str()
    );
    let known = bench.edited("web/test-results/kept.md", "kept\n")?;
    let goes = bench.job(&bench.of(known)?)?.commit;
    let files = bench.git(&["ls-tree", "-r", "--name-only", goes.as_str()])?;
    assert!(files.contains("web/test-results/kept.md"), "{files}");
    Ok(())
}

/// Break: let git read a replacement.
#[test]
fn the_files_are_the_commit_s_own() -> Outcome {
    let bench = Bench::open()?;
    let what = bench.run(&TEST)?;
    let published = what.commit.clone().ok_or("no commit")?;
    let other = bench.commit(&[("src/plain.rs", "fn local() {}\n")])?;
    bench.git(&["replace", published.as_str(), other.as_str()])?;
    assert_eq!(bench.job(&what)?.commit, published);
    Ok(())
}

/// Breaks: take a commit of the clone's own for a public one, or the clone's word for what GitHub has.
#[test]
fn changes_go_on_the_newest_commit_that_github_shows() -> Outcome {
    let bench = Bench::open()?;
    let first = bench.head()?;
    let local = bench.commit(&[("src/plain.rs", "fn local() {}\n")])?;
    bench.fetched()?;
    let tree = bench.edited("kept.txt", "edited\n")?;
    let index = fs::read(bench.clone.join(".git/index"))?;
    let goes = bench.job(&bench.of(tree.clone())?)?.commit;
    let made = bench.git(&[
        "rev-parse",
        &format!("{goes}^"),
        &format!("{goes}^{{tree}}"),
    ])?;
    assert_eq!(made, format!("{first}\n{tree}"));
    assert_eq!(bench.head()?, local);
    assert_eq!(fs::read(bench.clone.join(".git/index"))?, index);
    assert_eq!(
        bench.git(&["for-each-ref", "--contains", goes.as_str()])?,
        ""
    );
    bench.push("trunk")?;
    assert_eq!(bench.job(&bench.run(&TEST)?)?.commit, local);
    bench.git(&["checkout", "-q", "--orphan", "other"])?;
    bench.commit(&[("src/other.rs", "fn other() {}\n")])?;
    bench.stays("no commit that it stands on", &bench.run(&TEST)?)?;
    Ok(())
}

/// Breaks: leave out the search, the check of the text, or the one of the mode.
#[test]
fn changes_that_the_search_stops_or_cannot_read_stay() -> Outcome {
    let bench = Bench::open()?;
    let named = bench.of(bench.edited("kept.txt", "our-secret-name\n")?)?;
    bench.stays("stops its changes: kept.txt:1", &named)?;
    for held in [&b"a\0b\n"[..], b"\xff\xfe\n"] {
        bench.stays("does not read", &bench.of(bench.edited("kept.txt", held)?)?)?;
    }
    bench.git(&["reset", "-q", "--hard"])?;
    let first = bench.head()?;
    let commit = bench.commit(&[("src/added.rs", "fn added() {}\n")])?;
    let added = bench.run(&TEST)?;
    // The clone stands on another commit by now, and git knew the file.
    bench.git(&["checkout", "-q", "-b", "next", first.as_str()])?;
    bench.job(&added)?;
    bench.git(&["reset", "-q", "--hard", commit.as_str()])?;
    symlink("kept.txt", bench.clone.join("link"))?;
    bench.git(&["add", "link"])?;
    let linked = bench.git(&["write-tree"])?.parse()?;
    bench.stays("does not read", &bench.of(linked)?)?;
    Ok(())
}

/// Break: take a search without an answer for one that found nothing.
#[test]
fn a_search_that_does_not_run_keeps_the_changes_here() -> Outcome {
    let bench = Bench::open()?;
    let what = bench.of(bench.edited("kept.txt", "edited\n")?)?;
    let added: At = LATER.parse()?;
    let stays = bench.asks(&Broken, &System::default(), |away| {
        away.job(&what, added, None)
    })?;
    assert!(
        matches!(stays, Err(Stays::Shut(why)) if why.contains("did not run: no words"))
    );
    Ok(())
}

/// Breaks: leave out the branch the clone stands on, the one it left, or how old that is.
#[test]
fn a_branch_that_nobody_may_see_yet_stays() -> Outcome {
    let bench = Bench::open()?;
    bench.git(&["checkout", "-q", "-b", "fix-sec/one"])?;
    let what = bench.of(bench.edited("kept.txt", "edited\n")?)?;
    bench.stays("the branch fix-sec/one", &what)?;
    bench.git(&["checkout", "-q", "-f", "trunk"])?;
    bench.stays_since("the branch fix-sec/one", &what, LONG_AGO)?;
    bench.job(&bench.run(&TEST)?)?;
    Ok(())
}

/// Breaks: let a commit go that no branch holds; ask the clone's own branches alone; leave out the branch of a rebase that goes
/// on; or let a file go that such a branch alone holds, or a commit fetched from one.
#[test]
fn what_github_does_not_show_and_nobody_released_stays() -> Outcome {
    let bench = Bench::open()?;
    let shown = bench.head()?;
    let fix = bench.commit(&[("src/plain.rs", "fn local() {}\n")])?;
    bench.git(&["reset", "-q", "--hard", "HEAD^"])?;
    bench.git(&["checkout", "-q", "--detach", fix.as_str()])?;
    bench.stays("no branch holds it", &bench.run(&TEST)?)?;
    bench.git(&["update-ref", "refs/remotes/dev/fix-sec-one", fix.as_str()])?;
    bench.stays(
        "dev/fix-sec-one yet, and its commit holds",
        &bench.run(&TEST)?,
    )?;
    bench.git(&["checkout", "-q", "-b", "work", "trunk"])?;
    bench.commit(&[("src/other.rs", "fn other() {}\n")])?;
    bench.job(&bench.run(&TEST)?)?;
    bench.git(&["checkout", "-q", fix.as_str(), "--", "src/plain.rs"])?;
    let taken = bench.git(&["write-tree"])?.parse()?;
    bench.stays(
        "dev/fix-sec-one yet, and src/plain.rs is as it is there",
        &bench.of(taken)?,
    )?;
    bench.git(&["commit", "-q", "--no-verify", "-m", "taken over"])?;
    bench.stays("src/plain.rs is as it is there", &bench.run(&TEST)?)?;
    bench.git(&["reset", "-q", "--hard", "HEAD^"])?;
    let what = bench.run(&TEST)?;
    bench.job(&what)?;
    let fetched = |commit: &Sha| {
        let line = format!("{commit}\t\tbranch 'fix-sec-two' of ../other\n");
        fs::write(bench.clone.join(".git/FETCH_HEAD"), line)
    };
    fetched(&bench.head()?)?;
    bench.stays("the branch fix-sec-two yet", &what)?;
    fetched(&shown)?;
    bench.job(&what)?;
    for rebase in ["rebase-merge", "rebase-apply"] {
        let state = bench.clone.join(".git").join(rebase);
        fs::create_dir(&state)?;
        fs::write(state.join("head-name"), "refs/heads/private-two\n")?;
        bench.stays("the branch refs/heads/private-two yet", &what)?;
        fs::remove_dir_all(&state)?;
    }
    Ok(())
}

/// Break: let git put a file through a filter on its way.
#[test]
fn a_file_goes_as_the_search_read_it() -> Outcome {
    let bench = Bench::open()?;
    bench.git(&["config", "filter.other.smudge", "tr a-z A-Z"])?;
    bench.put(".git/info/attributes", "kept.txt filter=other\n")?;
    bench.stays(
        "writes kept.txt otherwise than it holds it",
        &bench.run(&TEST)?,
    )?;
    Ok(())
}

/// Breaks: ask no other branch; ask only those above the commit; or count one that holds public commits alone.
#[test]
fn a_commit_that_holds_work_of_such_a_branch_stays() -> Outcome {
    let bench = Bench::open()?;
    bench.git(&["branch", "private-idle"])?;
    bench.git(&["checkout", "-q", "-b", "private-two"])?;
    bench.commit(&[("src/plain.rs", "fn local() {}\n")])?;
    bench.git(&["checkout", "-q", "--detach"])?;
    bench.stays("holds work of it", &bench.run(&TEST)?)?;
    bench.git(&["checkout", "-q", "-b", "above"])?;
    bench.commit(&[("src/plain.rs", "fn more() {}\n")])?;
    bench.stays("private-two yet, and its commit holds", &bench.run(&TEST)?)?;
    bench.git(&["checkout", "-q", "-b", "merges", "trunk"])?;
    bench.commit(&[("src/other.rs", "fn other() {}\n")])?;
    bench.git(&["merge", "-q", "--no-verify", "-m", "both", "private-two"])?;
    bench.stays("private-two yet, and its commit holds", &bench.run(&TEST)?)?;
    bench.git(&["checkout", "-q", "trunk"])?;
    bench.job(&bench.run(&TEST)?)?;
    Ok(())
}

/// Break: ask of its changes only what is asked of the others'.
#[test]
fn a_repository_whose_changes_may_not_go_sends_its_pushed_commits_alone() -> Outcome {
    let bench = Bench::with(&SETTINGS.replace("unpushed = [\"acme/tool\"]\n", ""))?;
    bench.job(&bench.run(&TEST)?)?;
    bench.stays(
        "no pushed commit",
        &bench.of(bench.edited("kept.txt", "edited\n")?)?,
    )?;
    Ok(())
}

/// Breaks: let the changes of a guarded role go, or those of an adder without a known role; take a `server` that nobody typed
/// for the adder's word; keep the changes of every role, of every repository or a commit that GitHub shows.
#[test]
fn changes_of_a_guarded_role_stay_until_they_are_pushed_or_sent() -> Outcome {
    let guards = |repo: &str| {
        let guarded = format!(
            "guarded = {{ roles = [\"reviewer\"], repositories = [\"{repo}\"] }}\n"
        );
        Bench::with(&format!("{SETTINGS}{guarded}"))
    };
    let by = |role: Option<&str>, sends, what: &What| What {
        adder: Adder {
            role: role.map(RoleKey::from),
            sends,
        },
        ..what.clone()
    };
    let bench = guards("acme/tool")?;
    let auditor = Some("reviewer");
    let pushed = bench.run(&TEST)?;
    let changed = bench.of(bench.edited("kept.txt", "edited\n")?)?;

    let kept = by(auditor, false, &changed);
    bench.stays("changes of the role reviewer in acme/tool stay", &kept)?;
    bench.stays("nobody whose role is known", &by(None, false, &changed))?;
    let foreign = What {
        server: Some("the code is joan's".to_owned()),
        ..kept
    };
    assert!(matches!(bench.goes(&foreign)?, Goes::Not(why) if why.contains("--server")));
    bench.job(&by(auditor, true, &changed))?;
    bench.job(&by(Some("developer"), false, &changed))?;
    bench.job(&by(auditor, false, &pushed))?;

    bench.git(&["commit", "-q", "--no-verify", "-m", "edited"])?;
    let committed = by(auditor, false, &bench.run(&TEST)?);
    bench.stays("reviewer", &committed)?;
    bench.push("work")?;
    bench.job(&committed)?;

    let other = guards("acme/other")?;
    let changed = other.of(other.edited("kept.txt", "edited\n")?)?;
    other.job(&by(auditor, false, &changed))?;
    Ok(())
}

/// Break: take the first public commit on the branch's own line, and all that came with the merge counts as a change.
#[test]
fn after_a_merge_the_changes_are_those_of_the_branch() -> Outcome {
    let bench = Bench::open()?;
    bench.git(&["checkout", "-q", "-b", "work"])?;
    bench.commit(&[("work.txt", "work\n")])?;
    bench.git(&["checkout", "-q", "trunk"])?;
    let shown = bench.commit(&[("picture", "\0\u{1}")])?;
    bench.push("trunk")?;
    bench.git(&["checkout", "-q", "work"])?;
    bench.git(&["merge", "-q", "--no-verify", "-m", "main", "trunk"])?;
    let goes = bench.job(&bench.run(&TEST)?)?.commit;
    assert_eq!(
        bench.git(&["rev-parse", &format!("{goes}^")])?,
        shown.as_str()
    );
    let changed = bench.git(&[
        "diff-tree",
        "-r",
        "--name-only",
        shown.as_str(),
        goes.as_str(),
    ])?;
    assert_eq!(changed, "work.txt");
    Ok(())
}

/// Breaks: leave the folder out, or take any name for one.
#[test]
fn a_run_of_a_folder_goes_with_it() -> Outcome {
    let bench = Bench::open()?;
    let within = |folder: &str| -> Outcome<What> {
        Ok(What {
            folder: folder.into(),
            ..bench.run(&["forge", "test"])?
        })
    };
    assert_eq!(
        bench.job(&within("solidity")?)?.command,
        ["env", "-C", "solidity", "forge", "test"]
    );
    for folder in ["../other", "a b"] {
        bench.stays("not the folder", &within(folder)?)?;
    }
    Ok(())
}

/// The forge of a project with one test that fails anyway: guard 1 has a test, guard 2 none, and without guard 3 nothing
/// ends as it should.
const FORGE: &str = r#"#!/bin/sh
for last in "$@"; do :; done
case $last in
  0 | 2) echo '[PASS] pays() (gas: 1)' ;;
  1) echo '[FAIL: went [so] far] pays() (gas: 1)' ;;
  *) echo 'error: broke'; exit 1 ;;
esac
echo '[FAIL: known] old() (gas: 2)'
echo '1 tests passed, 1 failed, 0 skipped'
echo 'in turn: 9'
exit 1
"#;

/// Breaks: send the commit's own files; name the commit GitHub shows, whose files it is not; read what a test prints as
/// the end; count a test that fails anyway as one that noticed; take a run without an end for a test that noticed; or go
/// on until the machine ends the job, and all is lost.
#[test]
fn a_run_in_turn_lays_its_files_and_tells_which_words_no_test_noticed() -> Outcome {
    let bench = Bench::open()?;
    let run = bench.run(&["forge", "test"])?;
    let laid = [("forge".to_owned(), FORGE.to_owned())].into();
    let (tree, laid) =
        InTurn::trees(&System::default(), &bench.clone, &bench.head()?, &laid)?;
    assert_eq!(Some(tree), run.tree);
    let turn = InTurn {
        tree: laid,
        option: "--word".to_owned(),
        first: "0".to_owned(),
        words: ["1", "2", "3"].map(str::to_owned).into(),
    };
    let command = |job: &Job| job.command.join(" ");
    let run = What {
        in_turn: Some(turn.clone()),
        ..run
    };
    let job = bench.job(&run)?;
    assert_eq!(job.shown, None);
    assert!(command(&job).ends_with("in-turn --word 0 1 2 3 -- forge test"));
    let forge = format!("{}:forge", job.commit);
    assert_eq!(bench.git(&["show", &forge])?, FORGE.trim());

    let folder = tempfile::tempdir()?;
    let forge = folder.path().join("forge");
    fs::write(&forge, FORGE)?;
    fs::set_permissions(&forge, fs::Permissions::from_mode(0o755))?;
    let (program, words) = job.command.split_first().ok_or("a command")?;
    let path = format!("{}:/usr/bin:/bin", folder.path().display());
    // For how long the script runs already, as bash reads it.
    let heard = |seconds: &str| -> Outcome<_> {
        let mut command = Command::new(program);
        command
            .args(words)
            .env("PATH", &path)
            .env("SECONDS", seconds);
        let log = String::from_utf8(command.output()?.stdout)?;
        assert_eq!(InTurn::left_out(&log), ["old"]);
        Ok(turn.heard(&log))
    };
    assert_eq!(
        heard("0")?,
        Some(vec![Heard::Noticed, Heard::Missed, Heard::Unsure])
    );
    let log = "\nin turn: 9\nleft out mine\n\nin turn: 2\nleft out old|setUp\n1 missed\n";
    assert_eq!(InTurn::left_out(log), ["old", "setUp"]);
    let ran = "\nRan 1 test for test/a.t.sol:A\n[SKIP: no node] old() (gas: 0)\nRan 2 tests for test/b.t.sol:B\n\
               [SKIP] one() (gas: 0)\n[PASS] two() (gas: 1)\n\nin turn: 2\n1 missed\n";
    let ran = ["test/a.t.sol", "test/b.t.sol", "test/c.t.sol"]
        .map(|file| InTurn::may_have_run(ran, file));
    assert_eq!(ran, [false, true, true]);
    assert!(InTurn::left_out("\nleft out it\nin turn: 1\n1 missed\n").is_empty());
    assert_eq!(heard("1500")?, Some(vec![Heard::Unsure; 3]));
    assert_eq!(turn.heard("error: it does not build"), None);

    let within = What {
        folder: "solidity".into(),
        ..run
    };
    assert!(command(&bench.job(&within)?).starts_with("env -C solidity bash -c "));
    Ok(())
}

/// Breaks: leave out the submodules, or the files that name packages; or compare with the `main` that the clone has.
#[test]
fn a_commit_that_names_other_packages_than_main_stays() -> Outcome {
    let bench = Bench::open()?;
    let entry = format!("160000,{},lib", bench.head()?);
    bench.git(&["update-index", "--add", "--cacheinfo", &entry])?;
    bench.commit(&[])?;
    bench.push("topic")?;
    bench.stays("other packages or submodules", &bench.run(&TEST)?)?;
    bench.push("trunk")?;
    bench.job(&bench.run(&TEST)?)?;
    bench.commit(&[("web/pnpm-lock.yaml", "new\n")])?;
    bench.push("topic")?;
    let browsers = bench.run(&["npx", "playwright", "test"])?;
    bench.stays("other packages or submodules", &browsers)?;
    bench.job(&bench.run(&TEST)?)?;
    Ok(())
}

/// Breaks: take a package of the repository's own for one from outside; compare the files as they stand; or read one
/// `Cargo.lock` alone.
#[test]
fn a_run_stays_that_needs_a_package_which_main_lacks() -> Outcome {
    let lock = |packages: &[(&str, &str)]| -> String {
        let outside = packages.iter().map(|(name, version)| {
            format!(
                "[[package]]\nname = \"{name}\"\nversion = \"{version}\"\nsource = \"registry\"\n\n"
            )
        });
        format!("version = 4\n\n{}", outside.collect::<String>())
    };
    let bench = Bench::open()?;
    bench.commit(&[
        (
            "Cargo.lock",
            &lock(&[("sha2", "0.10.9"), ("toml", "0.9.8")]),
        ),
        ("lints/Cargo.lock", &lock(&[("regex", "1.12.2")])),
    ])?;
    bench.push("trunk")?;
    let own = "[[package]]\nname = \"acme\"\nversion = \"0.2.0\"\n";
    let known = lock(&[("regex", "1.12.2"), ("sha2", "0.10.9")]) + own;
    bench.commit(&[("Cargo.lock", &known)])?;
    bench.job(&bench.run(&TEST)?)?;
    for (file, name, version) in [
        ("Cargo.lock", "serde", "1.0.228"),
        ("Cargo.lock", "sha2", "0.11.0"),
        ("lints/Cargo.lock", "syn", "2.0.111"),
    ] {
        bench.commit(&[
            ("Cargo.lock", &known),
            ("lints/Cargo.lock", &lock(&[])),
            (file, &lock(&[(name, version)])),
        ])?;
        bench.stays(&format!("it needs {name} {version}"), &bench.run(&TEST)?)?;
    }
    Ok(())
}

/// Breaks: ask of a name what is asked of other words; or take any word behind any option for a name.
#[test]
fn the_name_of_a_browser_test_goes_as_one_word() -> Outcome {
    let bench = Bench::open()?;
    let browsers =
        |words: &[&str]| bench.run(&[&["npx", "playwright", "test"], words].concat());
    for name in [
        "a card opens|a card closes",
        "it's (his|hers) $",
        "^x; touch y",
        "and/or",
    ] {
        let behind = format!("--grep={name}");
        for words in [
            &["-g", name][..],
            &["--grep", name],
            &["--grep-invert", name],
            &[&behind],
        ] {
            let what = browsers(words)?;
            assert_eq!(bench.job(&what)?.command, what.command);
        }
    }
    for words in [
        &["-g", "/opt/a"][..],
        &["-g", "in /opt/a"],
        &["-g", "~/x"],
        &["-g", "a\nb"],
        &["--project", "a b"],
        &["--project=a b"],
        &["a b"],
    ] {
        bench.stays("plain words", &browsers(words)?)?;
    }
    bench.stays("plain words", &bench.run(&["cargo", "test", "-g", "a b"])?)?;
    Ok(())
}

/// Break: take any number, as `--workers=24`.
#[test]
fn a_browser_run_asks_for_no_more_workers_than_a_place_has_threads() -> Outcome {
    let bench = Bench::open()?;
    let browsers =
        |words: &[&str]| bench.run(&[&["npx", "playwright", "test"], words].concat());
    for words in [
        &["--workers=5"][..],
        &["--workers", "5"],
        &["-j", "5"],
        &["-j5"],
        &["--workers=99999999999999999999"],
    ] {
        let stays = bench.stays("write --workers=4 or fewer", &browsers(words)?)?;
        assert!(matches!(stays, Stays::Amiss(_)));
    }
    bench.job(&browsers(&["--workers=4"])?)?;
    bench.job(&browsers(&["--retries", "5"])?)?;
    bench.job(&bench.run(&["cargo", "test", "-j", "5"])?)?;
    Ok(())
}

/// The settings by which GitHub's macOS machines run the tests of a file that shows a word.
const HOSTED: &str = r#"
[leaves.hosted."acme/tool"]
starts = ["sandbox-exec", "BOX"]
branch = "macos/"
jobs = ["Tests on macOS"]
"#;

/// A bench with tests that start a sandbox: a module for macOS alone, and one test beside others.
pub(crate) fn sandboxes() -> Outcome<Bench> {
    let bench = Bench::with(&format!("{SETTINGS}{HOSTED}"))?;
    let starts = "#[test]\nfn a_door_stays_shut() {\n    starts(\"sandbox-exec\");\n}\n";
    bench.commit(&[
        ("tests/command/main.rs", &format!("{MAC}mod sandbox;\n")),
        ("tests/command/sandbox.rs", starts),
        (
            "tests/cli.rs",
            &format!(
                "#[test]\nfn lists() {{}}\n\n{MAC}#[test]\nfn a_run_is_boxed() {{ BOX; }}\n"
            ),
        ),
        (
            "tests/power.rs",
            &format!("{MAC}#[test]\nfn a_lid_closes() {{}}\n"),
        ),
        (
            "tests/trial.rs",
            &format!(
                "#[test]\nfn reads_the_word() {{ BOX; }}\n\n{MAC}#[test]\nfn a_trial_is_shut_in() {{\n    BOX;\n}}\n"
            ),
        ),
    ])?;
    bench.push("trunk")?;
    Ok(bench)
}

/// A test that starts a sandbox is known by a word of its file, one new to the settings too.
/// Breaks: leave the words out of the choice; count a test that every system runs; count a whole
/// suite.
#[test]
fn a_test_that_starts_a_sandbox_goes_to_github_s_mac() -> Outcome {
    let bench = sandboxes()?;
    let hosted = |words: &[&str]| -> Outcome<bool> {
        Ok(bench.job(&bench.run(words)?)?.hosted == Some(Host::Mac))
    };
    for words in [
        &["cargo", "test", "--test", "command", "sandbox"][..],
        &["cargo", "test", "--test", "command", "a_door_stays_shut"],
        &["cargo", "test", "--workspace", "sandbox::a_door"],
        &["cargo", "test", "--test", "cli", "boxed"],
        &["cargo", "test", "--test", "trial", "shut_in"],
    ] {
        assert!(hosted(words)?, "{words:?}");
    }
    for words in [
        &["cargo", "test", "--test", "command"][..],
        &["cargo", "test", "--test", "cli", "lists"],
        &["cargo", "test", "--test", "trial", "reads"],
        &["cargo", "test", "--test", "other", "sandbox"],
        &["cargo", "clippy"],
    ] {
        assert!(!hosted(words)?, "{words:?}");
    }
    // One of another file stays on this machine, as before.
    bench.stays(
        "picks tests for macOS",
        &bench.run(&["cargo", "test", "--test", "power", "lid"])?,
    )?;
    Ok(())
}

/// The commit of such a run holds its files, those not pushed yet too once their owner says so, and the tests that its
/// words pick. Breaks: leave the list out; push the clone's commit alone; ask nobody.
#[test]
fn what_is_pushed_for_github_s_mac_is_the_run_s_files_and_its_tests() -> Outcome {
    let bench = sandboxes()?;
    let tree = bench.edited("src/lib.rs", "fn new() {}\n")?;
    let what = What {
        tree: Some(tree),
        ..bench.run(&["cargo", "test", "--test", "cli", "boxed", "lid"])?
    };
    let Goes::Not(why) = bench.goes(&what)? else {
        return Err("nobody said that they may be public".into());
    };
    assert!(why.contains("`--public` lets everybody read them"), "{why}");
    let what = What {
        public: true,
        ..what
    };
    let job = bench.job(&what)?;
    let show = |file: &str| bench.git(&["show", &format!("{}:{file}", job.commit)]);
    assert_eq!(show("src/lib.rs")?, "fn new() {}");
    assert_eq!(show("macos-tests.txt")?, "suite cli\nname boxed\nname lid");
    Ok(())
}

/// Nothing that strangers may not read goes to a public branch, nothing that changes what GitHub's machines do, and whoever
/// adds the run hears who can run it. Breaks: run it here all the same; leave out the look at `.github/`; compare it with the commit
/// that main and the run share.
#[test]
fn a_test_for_github_s_mac_that_may_not_be_public_names_who_runs_it() -> Outcome {
    let bench = sandboxes()?;
    let words = ["cargo", "test", "--test", "cli", "boxed"];
    bench.git(&["switch", "-q", "-c", "private-door"])?;
    bench.commit(&[("src/lib.rs", "fn door() {}\n")])?;
    let added = |public| -> Outcome<What> {
        Ok(What {
            public,
            ..bench.run(&words)?
        })
    };
    // The word of whoever adds the run opens no hidden branch.
    let private = bench.goes(&added(true)?)?;
    let Goes::Not(why) = private else {
        return Err(format!("{private:?}").into());
    };
    assert!(
        why.contains("nobody outside may see the branch private-door yet"),
        "{why}"
    );
    assert!(
        why.contains("ask a team lead, who runs it with `--mac unpublished`"),
        "{why}"
    );

    bench.git(&["switch", "-q", "trunk"])?;
    bench.commit(&[(".github/workflows/ci.yml", "on: push\n")])?;
    bench.push("known")?;
    let changed = bench.goes(&bench.run(&words)?)?;
    assert!(
        matches!(&changed, Goes::Not(why) if why.contains("its .github/workflows/ci.yml is not that of main")),
        "{changed:?}"
    );
    // Nor does an older copy than that of main.
    bench.push("trunk")?;
    bench.git(&["switch", "-q", "-c", "older", "HEAD~1"])?;
    let older = bench.goes(&bench.run(&words)?)?;
    assert!(
        matches!(&older, Goes::Not(why) if why.contains("is not that of main")),
        "{older:?}"
    );
    Ok(())
}

/// The settings by which the runs of the repository leave this machine; they go below `[leaves]`.
const LISTED: &str = "repositories = [\"acme/tool\"]\n";
/// The settings by which GitHub's Linux machines run every test.
const SHARED: &str = r#"
[leaves.whole."acme/tool"]
branch = "linux/"
tests = "Tests"
"#;

/// The settings by which the other machine keeps a build folder for each branch.
const KEPT: &str = "folders = [\"acme/tool\"]\n";

/// A bench whose branches have a build folder on the other machine.
pub(crate) fn kept() -> Outcome<Bench> {
    Bench::with(&format!("{SETTINGS}{KEPT}"))
}

/// Breaks: give a folder to a run of every test, to one in turn, to origin's default branch, to a commit by itself, to an outside author's code, or without the
/// setting; let two clones, two members, or the lints and the tests share one; or name it by what anybody can guess.
#[test]
fn a_branch_has_a_build_folder_for_each_clone_and_kind() -> Outcome {
    let bench = kept()?;
    bench.git(&["switch", "-q", "-c", "work"])?;
    bench.commit(&[("kept.txt", "changed\n")])?;
    let on = |branch: &str, words: &[&str]| -> Outcome<What> {
        Ok(What {
            branch: Some(branch.to_owned()),
            ..bench.run(words)?
        })
    };
    let folder = |what: &What| -> Outcome<Option<Folder>> { Ok(bench.job(what)?.folder) };
    let run = on("work", &TEST)?;
    let tests = folder(&run)?.ok_or("no folder")?;
    assert_eq!(
        (tests.branch.as_str(), tests.kind, &tests.head),
        ("work", Built::Tests, &bench.head()?)
    );
    let lints = folder(&on("work", &["cargo", "clippy", "--workspace"])?)?;
    assert_eq!(
        lints,
        Some(Folder {
            kind: Built::Lints,
            ..tests.clone()
        })
    );
    let of_another = folder(&What {
        owner: "grace".to_owned(),
        ..run.clone()
    })?;
    assert_ne!(of_another.ok_or("no folder")?.who, tests.who);
    let copy = bench.folder().join("copy");
    let to = copy.display().to_string();
    bench.git(&["worktree", "add", "-q", "--detach", &to, "HEAD"])?;
    let in_another = folder(&What {
        clone: copy,
        ..run.clone()
    })?;
    assert_ne!(in_another.ok_or("no folder")?.who, tests.who);
    // The server's jobs may guess every other word of it.
    let word = bench.clone.join(".git/co-build-folder");
    assert_eq!(folder(&run)?.ok_or("no folder")?.who, tests.who);
    fs::remove_file(word)?;
    assert_ne!(folder(&run)?.ok_or("no folder")?.who, tests.who);
    for without in [
        on("trunk", &TEST)?,
        on("work", &["cargo", "test", "--workspace"])?,
        on("work", &["cargo", "check"])?,
        bench.run(&TEST)?,
        What {
            server: Some("another author's".to_owned()),
            ..run.clone()
        },
        What {
            in_turn: Some(InTurn {
                tree: run.tree.clone().ok_or("no tree")?,
                option: "--word".to_owned(),
                first: "0".to_owned(),
                words: vec!["1".to_owned()],
            }),
            ..run.clone()
        },
    ] {
        assert_eq!(folder(&without)?, None, "{without:?}");
    }
    bench.calls_default("line")?;
    assert_eq!(folder(&on("line", &TEST)?)?, None);
    assert!(folder(&on("trunk", &TEST)?)?.is_some());
    let elsewhere = Bench::open()?;
    let elsewhere = elsewhere.job(&What {
        branch: run.branch,
        ..elsewhere.run(&TEST)?
    })?;
    assert_eq!(elsewhere.folder, None);
    Ok(())
}

/// The words of a run of every test.
pub(crate) const EVERY: [&str; 4] = ["cargo", "test", "--workspace", "--no-fail-fast"];

/// A bench whose whole runs GitHub's Linux machines share.
pub(crate) fn shared() -> Outcome<Bench> {
    Bench::with(&format!("{SETTINGS}{LISTED}{SHARED}"))
}

/// Breaks: share out tests that somebody named, a run with options of its own, or one that is bound to a machine of ours; or share
/// out those of a repository without the settings.
#[test]
fn only_a_run_of_every_test_is_shared_out() -> Outcome {
    let bench = shared()?;
    let whole = bench.run(&EVERY)?;
    assert!(bench.lanes.shares_out(&whole));
    for words in [
        &["cargo", "test", "--workspace", "--locked"][..],
        &["cargo", "nextest", "run", "--workspace"],
    ] {
        assert!(bench.lanes.shares_out(&bench.run(words)?), "{words:?}");
    }
    for words in [
        &["cargo", "test"][..],
        &["cargo", "test", "--workspace", "a_name"],
        &["cargo", "test", "--workspace", "--test", "cli"],
        &["cargo", "test", "--workspace", "--release"],
        &["cargo", "test", "-p", "tool"],
        &["cargo", "nextest", "list", "--workspace"],
        &["cargo", "clippy", "--workspace"],
    ] {
        assert!(!bench.lanes.shares_out(&bench.run(words)?), "{words:?}");
    }
    let bound = [
        What {
            server: Some("a stranger's code".to_owned()),
            ..whole.clone()
        },
        What {
            mac: Some("its own files".to_owned()),
            ..whole.clone()
        },
        What {
            alone: true,
            ..whole.clone()
        },
        What {
            picked: PickedTests::of(["reads_one".to_owned()].into(), 2),
            ..whole
        },
    ];
    for what in bound {
        assert!(!bench.lanes.shares_out(&what), "{what:?}");
    }
    let unset = Bench::with(&format!("{SETTINGS}{LISTED}"))?;
    assert!(!unset.lanes.shares_out(&unset.run(&EVERY)?));
    Ok(())
}

/// What is pushed holds the run's files as they are, in a commit that no request has. Breaks: push the commit that GitHub
/// shows, and the run's jobs stand among a request's checks; push files that nobody released; or have GitHub act on a
/// workflow that is not that of main.
#[test]
fn a_whole_run_is_pushed_in_a_commit_of_its_own_and_only_where_it_may_be_public()
-> Outcome {
    let bench = shared()?;
    let whole = |what| What {
        github: Some(Host::Linux),
        ..what
    };
    let known = whole(bench.run(&EVERY)?);
    let job = bench.job(&known)?;
    assert_eq!(job.hosted, Some(Host::Linux));
    assert_ne!(Some(&job.commit), known.commit.as_ref());
    let tree = bench.git(&["rev-parse", &format!("{}^{{tree}}", job.commit)])?;
    assert_eq!(Some(tree.parse()?), known.tree);

    let edited = whole(What {
        tree: Some(bench.edited("src/lib.rs", "fn new() {}\n")?),
        ..bench.run(&EVERY)?
    });
    bench.stays("`--public` lets everybody read them", &edited)?;
    let released = What {
        public: true,
        ..edited
    };
    assert_eq!(bench.job(&released)?.hosted, Some(Host::Linux));

    bench.commit(&[(".github/workflows/ci.yml", "on: push\n")])?;
    bench.push("known")?;
    bench.stays(
        "its .github/workflows/ci.yml is not that of main",
        &whole(bench.run(&EVERY)?),
    )?;
    Ok(())
}
