//! Which run may leave: clones with a GitHub of the test's own, a folder that shows what was pushed there.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    error::Error,
    ffi::OsString,
    fs,
    io::Write,
    os::unix::fs::symlink,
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
        mpsc,
    },
    thread,
    time::Duration,
};

use co_core::{
    At,
    Build,
    CommandRunner,
    Done,
    Home,
    RunError,
    Sha,
    System,
};
use co_run::{
    Away,
    Files,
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
    Readers,
    RepositoryRow,
    Rows,
    Runners,
    Runs,
    Search,
    Sends,
    Stays,
    Tested,
    Tests,
    What,
};
use tempfile::TempDir;

pub(crate) type Outcome<T = ()> = Result<T, Box<dyn Error>>;

pub(crate) const SETTINGS: &str = r#"
programs = ["cargo test"]

[leaves]
unseen = ["private-", "fix-sec"]
front = ["next", "pin"]
threads = 4
"#;
pub(crate) const TEST: [&str; 6] =
    ["cargo", "test", "--workspace", "--test", "cli", "layers"];

use crate::report::Programs;

/// A line over code that macOS alone compiles.
const MAC: &str = "#[cfg(target_os = \"macos\")]\n";
const LONG_AGO: &str = "2000-01-01T00:00:00+00:00";
const LATER: &str = "2100-01-01T00:00:00+00:00";

/// A search that finds one word, and for a run that GitHub shows another one too.
pub(crate) struct Finds;

impl Search for Finds {
    fn finds(
        &self,
        clone: &Path,
        base: &Sha,
        commit: &Sha,
        readers: Readers,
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
        let told = Command::new("git")
            .arg("-C")
            .arg(clone)
            .args(["log", "--format=%B", &format!("{base}..{commit}")])
            .output()
            .map_err(|error| error.to_string())?;
        let changes = [changes.stdout, told.stdout].concat();
        let changes = String::from_utf8_lossy(&changes);
        let mut stops = vec!["our-secret-name"];
        stops.extend((readers == Readers::Anybody).then_some("our-known-name"));
        stops.extend((readers != Readers::Within).then_some("our-name"));
        let found = stops.into_iter().find(|name| changes.contains(name));
        Ok(found.map(|name| format!("kept.txt:1: {name}\n")))
    }
}

/// A search that does not run.
struct Broken;

impl Search for Broken {
    fn finds(
        &self,
        _: &Path,
        _: &Sha,
        _: &Sha,
        _: Readers,
    ) -> Result<Option<String>, String> {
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
    pub(crate) clone: PathBuf,
    lanes: Lanes,
}

/// The rows in the file `rows` of the folder `there`, the usual one by that name; none without the file.
pub(crate) fn rows(there: &Path) -> Option<Rows> {
    let rows = fs::read_to_string(there.join("rows")).ok()?;
    let mut rows: BTreeMap<String, RepositoryRow> =
        toml::from_str(&rows).expect("the rows");
    let usual = rows.remove("usual").unwrap_or_default();
    let each = rows
        .into_iter()
        .map(|(repo, row)| (repo.parse().expect("a repository"), row));
    Some(Rows {
        usual,
        each: each.collect(),
    })
}

impl Bench {
    pub(crate) fn open() -> Outcome<Bench> {
        Bench::with(SETTINGS)
    }

    pub(crate) fn with(settings: &str) -> Outcome<Bench> {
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
            repo: Some("acme/tool".parse()?),
            commit: Some(self.head()?),
            branch: self.git(&["symbolic-ref", "--short", "HEAD"]).ok(),
            tree: Some(self.git(&["rev-parse", "HEAD^{tree}"])?.parse()?),
            lane: Lane::Away,
            ..What::of("dev-1", &self.clone, command.iter().copied())
        })
    }

    /// The same, whose files everybody may read while it runs.
    fn for_all(&self, command: &[&str]) -> Outcome<What> {
        Ok(What {
            public: true,
            ..self.run(command)?
        })
    }

    /// A run of tests on the files `tree`.
    pub(crate) fn of(&self, tree: Sha) -> Outcome<What> {
        Ok(What {
            tree: Some(tree),
            ..self.run(&TEST)?
        })
    }

    pub(crate) fn asks<T>(
        &self,
        search: &dyn Search,
        runner: &dyn CommandRunner,
        ask: impl FnOnce(&Away<'_>) -> T,
    ) -> Outcome<T> {
        let github = format!("file://{}", self.folder.path().join("github").display());
        Ok(ask(&Away {
            leaves: self.lanes.leaving().ok_or("nothing leaves")?,
            runners: &Runners::default(),
            github: &github,
            search,
            runner,
            searched: &self.folder.path().join("searched"),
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
    pub(crate) fn stays(&self, why: &str, what: &What) -> Outcome<Stays> {
        self.stays_since(why, what, LATER)
    }

    /// `what` stays where anybody could read it, for `why`, and goes to our own machine.
    fn hides(&self, why: &str, what: &What) -> Outcome {
        self.hides_since(why, what, LATER)
    }

    fn hides_since(&self, why: &str, what: &What, added: &str) -> Outcome {
        self.since(what, added)??;
        let shown = What {
            public: true,
            ..what.clone()
        };
        self.stays_since(why, &shown, added).map(drop)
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
        writeln!(log, "{holds} runs every test").map_err(|error| odd(error.into()))?;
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

/// The system's programs, of which the look at GitHub waits for the call to the other machine.
pub(crate) struct AfterCall(Option<PathBuf>);

impl AfterCall {
    /// With the pipe on which the call says that it began; none where nothing waits.
    pub(crate) fn of(pipe: Option<OsString>) -> AfterCall {
        AfterCall(pipe.map(PathBuf::from))
    }
}

impl CommandRunner for AfterCall {
    fn run(&self, command: &co_core::Command) -> Result<Done, RunError> {
        let looks = command.argv().iter().any(|word| word == "ls-remote");
        if let Some(pipe) = self.0.clone().filter(|_| looks) {
            let (told, called) = mpsc::channel();
            thread::spawn(move || told.send(fs::read(pipe)));
            let called = called.recv_timeout(Duration::from_secs(20));
            called
                .expect("the call began before GitHub was asked")
                .expect("a word");
        }
        System::default().run(command)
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

/// Breaks: ask GitHub again what the look has asked, or ask it for a run that no machine takes; leave out a request that is
/// closed; take a commit that a branch of the repository holds, at its head or below, for a stranger's where a request lists it
/// too; or take a stranger's on top of it for one of ours.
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
            rows: None,
            runners: Runners::default(),
            github: &github,
            search: &Finds,
            runner: asked.clone(),
            machine,
            searched: bench.folder().join("searched"),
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

    // A request that was closed keeps its ref.
    let to = bench.shown().display().to_string();
    let asks = |number: u64| {
        let head = format!("HEAD:refs/pull/{number}/head");
        bench.git(&["push", "-q", "--no-verify", &to, &head])
    };
    let own = || -> Outcome<(BTreeSet<Sha>, Vec<u64>)> {
        let look = there.look(&bench.clone, &repo).ok_or("no look")?;
        let own = look.beyond_branches(&bench.clone, &bench.head()?)?;
        let requests = look.requests(&own)?;
        Ok((own, requests))
    };
    let first = bench.commit(&[("more.txt", "first\n")])?;
    asks(7)?;
    assert_eq!(own()?, ([first].into(), vec![7]));
    bench.push("work/one")?;
    assert_eq!(own()?, ([].into(), vec![]), "the head of a branch");
    let second = bench.commit(&[("more.txt", "second\n")])?;
    assert_eq!(own()?, ([second].into(), vec![]), "on top of the branch");
    bench.push("work/one")?;
    let third = bench.commit(&[("more.txt", "third\n")])?;
    assert_eq!(own()?, ([third.clone()].into(), vec![]), "below its head");
    asks(8)?;
    let fourth = bench.commit(&[("more.txt", "fourth\n")])?;
    assert_eq!(own()?, ([third, fourth].into(), vec![8]), "a stranger's");

    // A colleague pushed one more commit to the branch, which the clone lacks.
    bench.push("work/two")?;
    let (tree, at) = (bench.git(&["rev-parse", "HEAD^{tree}"])?, bench.head()?);
    let far = bench.shown();
    let who = ["-c", "user.name=a", "-c", "user.email=a@a.example"];
    let ahead = ["commit-tree", &tree, "-p", at.as_str(), "-m", "ahead"];
    let ahead = Bench::git_in(&far, &[&who[..], &ahead[..]].concat())?;
    Bench::git_in(&far, &["update-ref", "refs/heads/work/two", &ahead])?;
    let look = there.look(&bench.clone, &repo).ok_or("no look")?;
    assert!(!look.beyond_branches(&bench.clone, &at)?.is_empty());
    let refs = bench.git(&["for-each-ref"])?;
    assert_eq!(look.beyond_every_branch(&bench.clone, &at)?, [].into());
    assert_eq!(
        bench.git(&["for-each-ref"])?,
        refs,
        "no ref of the clone moves"
    );
    Ok(())
}

/// Break: look for the branches that hold a commit where one of them ends at it.
#[test]
fn the_branches_are_listed_once_for_a_branch_s_last_commit() -> Outcome {
    let bench = Bench::open()?;
    bench.git(&["checkout", "-q", "-b", "work", "trunk"])?;
    bench.commit(&[("src/a.rs", "fn f() {}\n")])?;
    let (last, added) = (bench.for_all(&TEST)?, LATER.parse::<At>()?);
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

/// Breaks: ask for the files of a commit and of its tree, which are the same; or start one git for each of its own files.
#[test]
fn the_files_of_a_run_are_listed_once() -> Outcome {
    let bench = Bench::open()?;
    bench.git(&["checkout", "-q", "-b", "work", "trunk"])?;
    bench.commit(&[("src/a.rs", "fn f() {}\n")])?;
    let (what, added) = (bench.for_all(&["cargo", "check"])?, LATER.parse::<At>()?);
    for word in ["ls-tree", "--git-path"] {
        let calls = Calls::of(word);
        let goes = bench.asks(&Finds, &calls, |away| away.goes(&what, added))?;
        assert_eq!((goes, calls.seen()), (Goes::There, 1), "{word}");
    }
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

/// Breaks: read the log of a clone that never stood on a commit, such as a bare one made empty and fetched into.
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

    fs::remove_file(bench.clone.join(".git/logs/HEAD"))?;
    bench.git(&["symbolic-ref", "HEAD", "refs/heads/none"])?;
    assert_eq!(bench.goes(&what)?, Goes::There);
    Ok(())
}

/// Breaks: leave out the check of `mac`, of `front`, or of the words; or keep every run in front.
#[test]
fn a_run_for_this_machine_and_one_that_names_a_place_on_it_stay() -> Outcome {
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
        "--root=../other",
        "~/x",
        "-L/opt/a/b",
        "x:/opt/a",
        "x,/opt/a",
        "in /opt/a",
    ] {
        bench.stays(
            "is a place on this machine",
            &bench.run(&["cargo", "test", word])?,
        )?;
    }
    Ok(())
}

/// Breaks: name the commands that may go; or keep a word that a shell would read, though none does.
#[test]
fn any_command_goes_with_its_words_as_they_are() -> Outcome {
    let bench = Bench::open()?;
    for command in [
        &["cargo", "test", "--test=a/b"][..],
        &["cargo", "test", "$name", "a b", "x;y", "", "a\nb", "ä"],
        &["cargo", "build", "-Lb/c", "co_run@0.1.0"],
        &[
            "forge",
            "snapshot",
            "--match-path",
            "contracts/{a,b}/**/*.t.sol",
        ],
        &["forge", "test", "--match-contract", "First|Second", "0..5"],
        &["npx", "playwright", "test", "--grep=it's (his|hers) $"],
        &["just", "sim"],
    ] {
        assert_eq!(bench.job(&bench.run(command)?)?.command, command);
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
    assert!(matches!(hidden, Err(Stays::Private(why)) if why.contains("no stranger")));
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
    let shut = bench.stays("does not hand out its branches", &bench.run(&TEST)?)?;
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
    let shown = What {
        public: true,
        ..bench.run(&TEST)?
    };
    let Goes::Not(why) = bench.goes(&shown)? else {
        return Err("a commit on no branch goes where anybody reads it".into());
    };
    assert!(why.contains("no branch holds it: git switch -c"), "{why}");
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
    let what = bench.of(Files::of(&bench.clone, &Home::at("/nowhere"))?.tree)?;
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

/// Runs on the same files share one job, however long after each other they are read. Breaks: give their commit the time at
/// which it is made; or give the one that GitHub tests another time than that, by which each such run has its own.
#[test]
fn the_same_files_make_the_same_commit_but_for_a_run_of_github() -> Outcome {
    const OLD: &str = "1000000000";
    let bench = shared()?;
    let date = format!("@{OLD} +0000");
    let words = ["commit", "-q", "--no-verify", "--allow-empty", "-m", "old"];
    let done = Command::new("git")
        .arg("-C")
        .arg(&bench.clone)
        .args(words)
        .env("GIT_COMMITTER_DATE", &date)
        .status()?;
    assert!(done.success());
    bench.push("trunk")?;
    let edited = bench.of(bench.edited("kept.txt", "edited\n")?)?;
    let dates = |what: &What| -> Outcome<String> {
        let made = bench.job(what)?.commit;
        bench.git(&["show", "-s", "--format=%at %ct", made.as_str()])
    };
    assert_eq!(dates(&edited)?, format!("{OLD} {OLD}"));
    let turn = InTurn {
        tree: edited.tree.ok_or("no files")?,
        option: "--word".to_owned(),
        first: "0".to_owned(),
        words: vec!["1".to_owned()],
        names: Vec::new(),
        sets: Vec::new(),
    };
    let in_turn = What {
        in_turn: Some(turn),
        ..bench.run(&["forge", "test"])?
    };
    assert_eq!(dates(&in_turn)?, format!("{OLD} {OLD}"));
    let whole = What {
        github: Some(Host::Linux),
        ..bench.run(&EVERY)?
    };
    assert!(!dates(&whole)?.contains(OLD));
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

/// Break: tell the search of our own machine for every run.
#[test]
fn the_search_hears_who_can_read_the_files() -> Outcome {
    let bench = sandboxes()?;
    let what = bench.of(bench.edited("kept.txt", "our-known-name\n")?)?;
    bench.job(&what)?;
    for shown in [
        What {
            github: Some(Host::Linux),
            ..what.clone()
        },
        what,
    ] {
        let shown = What {
            public: true,
            ..shown
        };
        bench.stays("stops its changes: kept.txt:1: our-known-name", &shown)?;
    }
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
fn a_branch_that_nobody_may_see_yet_goes_to_our_machine_alone() -> Outcome {
    let bench = Bench::open()?;
    bench.git(&["checkout", "-q", "-b", "fix-sec/one"])?;
    let what = bench.of(bench.edited("kept.txt", "edited\n")?)?;
    bench.hides("the branch fix-sec/one", &what)?;
    bench.git(&["checkout", "-q", "-f", "trunk"])?;
    bench.hides_since("the branch fix-sec/one", &what, LONG_AGO)?;
    bench.job(&bench.run(&TEST)?)?;
    Ok(())
}

/// Breaks: let a commit go that no branch holds; ask the clone's own branches alone; leave out the branch of a rebase that goes
/// on; or let a file go that such a branch alone holds, or a commit fetched from one.
#[test]
fn what_nobody_released_goes_to_our_machine_alone() -> Outcome {
    let bench = Bench::open()?;
    let shown = bench.head()?;
    let fix = bench.commit(&[("src/plain.rs", "fn local() {}\n")])?;
    bench.git(&["reset", "-q", "--hard", "HEAD^"])?;
    bench.git(&["checkout", "-q", "--detach", fix.as_str()])?;
    bench.hides("no branch holds it", &bench.run(&TEST)?)?;
    bench.git(&["update-ref", "refs/remotes/dev/fix-sec-one", fix.as_str()])?;
    bench.hides(
        "dev/fix-sec-one yet, and its commit holds",
        &bench.run(&TEST)?,
    )?;
    bench.git(&["checkout", "-q", "-b", "work", "trunk"])?;
    bench.commit(&[("src/other.rs", "fn other() {}\n")])?;
    bench.job(&bench.run(&TEST)?)?;
    bench.git(&["checkout", "-q", fix.as_str(), "--", "src/plain.rs"])?;
    let taken = bench.git(&["write-tree"])?.parse()?;
    bench.hides(
        "dev/fix-sec-one yet, and src/plain.rs is as it is there",
        &bench.of(taken)?,
    )?;
    bench.git(&["commit", "-q", "--no-verify", "-m", "taken over"])?;
    bench.hides("src/plain.rs is as it is there", &bench.run(&TEST)?)?;
    bench.git(&["reset", "-q", "--hard", "HEAD^"])?;
    let what = bench.run(&TEST)?;
    bench.job(&what)?;
    let fetched = |commit: &Sha| {
        let line = format!("{commit}\t\tbranch 'fix-sec-two' of ../other\n");
        fs::write(bench.clone.join(".git/FETCH_HEAD"), line)
    };
    fetched(&bench.head()?)?;
    bench.hides("the branch fix-sec-two yet", &what)?;
    fetched(&shown)?;
    bench.job(&what)?;
    for rebase in ["rebase-merge", "rebase-apply"] {
        let state = bench.clone.join(".git").join(rebase);
        fs::create_dir(&state)?;
        fs::write(state.join("head-name"), "refs/heads/private-two\n")?;
        bench.hides("the branch refs/heads/private-two yet", &what)?;
        fs::remove_dir_all(&state)?;
    }
    Ok(())
}

/// Breaks: ask no other branch; ask only those above the commit; or count one that holds public commits alone.
#[test]
fn a_commit_that_holds_work_of_such_a_branch_goes_to_our_machine_alone() -> Outcome {
    let bench = Bench::open()?;
    bench.git(&["branch", "private-idle"])?;
    bench.git(&["checkout", "-q", "-b", "private-two"])?;
    bench.commit(&[("src/plain.rs", "fn local() {}\n")])?;
    bench.git(&["checkout", "-q", "--detach"])?;
    bench.hides("holds work of it", &bench.run(&TEST)?)?;
    bench.git(&["checkout", "-q", "-b", "above"])?;
    bench.commit(&[("src/plain.rs", "fn more() {}\n")])?;
    bench.hides("private-two yet, and its commit holds", &bench.run(&TEST)?)?;
    bench.git(&["checkout", "-q", "-b", "merges", "trunk"])?;
    bench.commit(&[("src/other.rs", "fn other() {}\n")])?;
    bench.git(&["merge", "-q", "--no-verify", "-m", "both", "private-two"])?;
    bench.hides("private-two yet, and its commit holds", &bench.run(&TEST)?)?;
    bench.git(&["checkout", "-q", "trunk"])?;
    bench.job(&bench.run(&TEST)?)?;
    Ok(())
}

/// GitHub, which tells a private repository to whoever signs in alone: git without a sign-in is the one of `/usr/bin`.
pub(crate) struct Hides;

impl CommandRunner for Hides {
    fn run(&self, command: &co_core::Command) -> Result<Done, RunError> {
        match command
            .argv()
            .first()
            .is_some_and(|git| git == "/usr/bin/git")
        {
            true => Says("fatal: could not read Username for 'https://github.com'")
                .run(command),
            false => System::default().run(command),
        }
    }
}

/// GitHub, which hides a repository from a stranger and says this to the clone's own git.
pub(crate) struct SignsIn(pub(crate) &'static str);

/// What the clone's git says of a repository out of reach of the program that signs in, which speaks first.
pub(crate) const NO_ACCESS: &str = "helper: 422, the repository is not accessible\nfatal: could not read Username for 'https://github.com'";

impl CommandRunner for SignsIn {
    fn run(&self, command: &co_core::Command) -> Result<Done, RunError> {
        match command
            .argv()
            .first()
            .is_some_and(|git| git == "/usr/bin/git")
        {
            true => Hides.run(command),
            false => Says(self.0).run(command),
        }
    }
}

/// Breaks: ask as a stranger alone; let the clone's settings name another place for GitHub; send a private repository without a list of those that stay, or one that it names; let
/// GitHub's machines or anybody have one; or search what a branch changes only where no branch holds it at GitHub.
#[test]
fn a_private_repository_goes_to_our_machine_and_nowhere_else() -> Outcome {
    let bench = Bench::with(&format!("{SETTINGS}here = [\"acme/other\"]\n"))?;
    let main = bench.head()?;
    bench.git(&["checkout", "-q", "-b", "work"])?;
    bench.commit(&[("src/plain.rs", "fn local() {}\n")])?;
    bench.push("work")?;
    // What the clone last heard of `main` is no word of GitHub's.
    bench.git(&["update-ref", "-d", "refs/remotes/origin/trunk"])?;
    let added: At = LATER.parse()?;
    let asks = |bench: &Bench, what: &What| {
        bench.asks(&Finds, &Hides, |away| away.job(what, added, None))
    };
    let what = bench.run(&TEST)?;
    let job = asks(&bench, &what)??;
    assert_eq!(Some(&job.commit), what.commit.as_ref());
    // All of its `main` was searched, which a public one needs not.
    let passed = bench.folder().join("searched").join(main.as_str());
    assert!(passed.exists());
    fs::remove_file(&passed)?;
    bench.job(&what)?;
    assert!(!passed.exists());

    let at = bench.folder.path().display();
    let other = format!("url.file://{at}/other.insteadOf");
    bench.git(&["config", &other, &format!("file://{at}/github")])?;
    asks(&bench, &what)??;
    assert!(passed.exists());

    let unread = what.clone();
    let changed = bench.of(bench.edited("kept.txt", "our-name\n")?)?;
    assert!(asks(&bench, &changed)?.is_ok(), "only a secret stops it");
    bench.stays("stops its changes: kept.txt:1: our-name", &changed)?;
    for shown in [
        What {
            public: true,
            ..changed
        },
        What {
            github: Some(Host::Linux),
            public: true,
            ..what
        },
    ] {
        let stays = asks(&bench, &shown)?;
        assert!(matches!(stays, Err(Stays::Private(why)) if why.contains("no stranger")));
    }

    for (said, reason) in [
        (
            "fatal: could not read Username for 'https://github.com'",
            "no sign-in for https",
        ),
        (
            "remote: Repository not found.",
            "does not read its repository",
        ),
        (
            "fatal: Authentication failed for 'https://github.com'",
            "does not read its repository",
        ),
    ] {
        let stays = bench.asks(&Finds, &SignsIn(said), |away| {
            away.job(&unread, added, None)
        })?;
        assert!(
            matches!(&stays, Err(Stays::Private(why)) if why.contains(reason)),
            "{stays:?}"
        );
    }
    let stays = bench.asks(&Finds, &SignsIn(NO_ACCESS), |away| {
        away.job(&unread, added, None)
    })?;
    assert!(
        matches!(&stays, Err(Stays::Unsigned(why)) if why == "helper: 422, the repository is not accessible"),
        "{stays:?}"
    );

    bench.git(&["reset", "-q", "--hard"])?;
    bench.commit(&[("kept.txt", "our-secret-name\n")])?;
    bench.push("work")?;
    let stays = asks(&bench, &bench.run(&TEST)?)?;
    assert!(
        matches!(&stays, Err(Stays::Here(why)) if why.contains("stops its changes")),
        "{stays:?}"
    );

    let kept = Bench::with(&format!("{SETTINGS}here = [\"acme/tool\"]\n"))?;
    let what = kept.run(&TEST)?;
    let stays = asks(&kept, &what)?;
    assert!(
        matches!(stays, Err(Stays::Here(why)) if why.contains("the settings keep acme/tool"))
    );
    kept.stays("the settings keep acme/tool", &what)?;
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

/// Breaks: leave the folder out, or have a shell read its name.
#[test]
fn a_run_of_a_folder_goes_with_it() -> Outcome {
    let bench = Bench::open()?;
    let within = |folder: &str| -> Outcome<What> {
        Ok(What {
            folder: folder.into(),
            ..bench.run(&["forge", "test"])?
        })
    };
    for folder in ["solidity", "a b"] {
        assert_eq!(
            bench.job(&within(folder)?)?.command,
            ["env", "-C", folder, "forge", "test"]
        );
    }
    Ok(())
}

/// The forge of a project with one test that fails anyway: guard 1 has a test, whose name another contract's failing one has
/// too, guard 2 none, and without guard 3 nothing ends as it should.
const FORGE: &str = r#"#!/bin/sh
pays=Success word= before=
for next in "$@"; do
  [ "$before" != --word ] || word=$next
  [ "$next" != --fail-fast ] || exit 1
  before=$next
done
case $word in
  0 | 2) ;;
  1) pays=Failure ;;
  *) echo 'error: broke'; exit 1 ;;
esac
[ "$before" = --json ] || exit 1
printf 'it warns' >&2
cat <<END
{"test/a.t.sol:A": {"test_results": {
  "old()": {"status": "Failure", "reason": "known\\nin turn: 9"},
  "pays(uint256)": {"status": "Success", "reason": null}}},
"test/b.t.sol:B": {"test_results": {"far()": {"status": "Skipped", "reason": null}}},
"test/c.t.sol:C": {"test_results": {"old()": {"status": "$pays", "reason": null}}}}
END
exit 1
"#;

/// Breaks: send the commit's own files; name the commit GitHub shows, whose files it is not; read what a test prints as
/// the end; count a test that fails anyway as one that noticed; take a run without an end for a test that noticed; or go
/// on until the machine ends the job, and all is lost; or begin the script's line where that of forge did not end.
#[test]
fn a_run_in_turn_lays_its_files_and_tells_which_words_no_test_noticed() -> Outcome {
    let bench = Bench::open()?;
    let run = bench.run(&["forge", "test"])?;
    let laid_files = [("forge".to_owned(), FORGE.to_owned())].into();
    let (tree, laid) = InTurn::trees(
        &System::default(),
        &bench.clone,
        &bench.head()?,
        &laid_files,
    )?;
    assert_eq!(Some(tree), run.tree);
    let turn = InTurn {
        tree: laid,
        option: "--word".to_owned(),
        first: "0".to_owned(),
        words: ["1", "2", "3"].map(str::to_owned).into(),
        names: Vec::new(),
        sets: Vec::new(),
    };
    let command = |job: &Job| job.command.join(" ");
    let run = What {
        in_turn: Some(turn.clone()),
        ..run
    };
    let job = bench.job(&run)?;
    assert_eq!(Some(job.tree.as_str()), Some(turn.tree.as_str()));
    assert!(command(&job).ends_with("in-turn --word 0 1 2 3 -- forge test"));
    let forge = format!("{}:forge", job.commit);
    assert_eq!(bench.git(&["show", &forge])?, FORGE.trim());
    // The daemon adds such a run from a copy without files, which names no other repository.
    let bare = bench.folder.path().join("bare.git");
    let bare_text = bare.to_string_lossy();
    bench.git(&["clone", "-q", "--bare", ".", &bare_text])?;
    bench.git(&["-C", &bare_text, "remote", "remove", "origin"])?;
    let (_, laid_there) =
        InTurn::trees(&System::default(), &bare, &bench.head()?, &laid_files)?;
    assert_eq!(laid_there, turn.tree);
    let there = What {
        clone: bare,
        ..run.clone()
    };
    assert_eq!(bench.job(&there)?.command, job.command);

    let there = Programs::of(&[("forge", FORGE)])?;
    // For how long the script runs already, as bash reads it.
    let heard = |seconds: &str| -> Outcome<_> {
        let command = ["forge", "test"];
        let (end, log) = there.runs_after(seconds, &command, job.command.clone())?;
        assert_eq!(
            end.map(|end| (end.code, end.tested)),
            Ok((0, Some(Tested::Ran(3))))
        );
        assert_eq!(InTurn::left_out(&log), ["old"]);
        assert!(
            log.contains("\ntest/a.t.sol:A old() failed: known in turn: 9\n"),
            "{log}"
        );
        let ran = ["test/a.t.sol", "test/b.t.sol", "test/c.t.sol"]
            .map(|file| InTurn::may_have_run(&log, file));
        assert_eq!(ran, [true, false, true]);
        Ok(turn.heard(&log))
    };
    assert_eq!(
        heard("0")?,
        Some(vec![Heard::Noticed, Heard::Missed, Heard::Unsure])
    );
    let log = "\nin turn: 9\nleft out mine\n\nin turn: 2\nleft out old|setUp\n1 missed\n";
    assert_eq!(InTurn::left_out(log), ["old", "setUp"]);
    let ran = "\nran test/a.t.sol\n\nin turn: 2\nran test/b.t.sol\n1 missed\n";
    let ran =
        ["test/a.t.sol", "test/b.t.sol"].map(|file| InTurn::may_have_run(ran, file));
    assert_eq!(ran, [false, true]);
    // A version before told no file.
    assert!(InTurn::may_have_run(
        "\nin turn: 2\n1 missed\n",
        "test/a.t.sol"
    ));
    assert!(InTurn::left_out("\nleft out it\nin turn: 1\n1 missed\n").is_empty());
    assert_eq!(heard("1500")?, Some(vec![Heard::Unsure; 3]));
    assert_eq!(turn.heard("error: it does not build"), None);
    let broken = Programs::of(&[("forge", "echo 'error: it does not build'; exit 1")])?;
    let (end, log) = broken.runs(&["forge", "test"], job.command.clone())?;
    assert_eq!(
        (end.map(|end| end.code), turn.heard(&log)),
        (Ok(1), None),
        "{log}"
    );
    // Where nothing fails anyway, the first failure tells.
    let passes = r#"case "$*" in *'--word 0 --json') status=Success ;; *--fail-fast*) status=Failure ;; *) exit 1 ;; esac
        echo "{\"a.t.sol:A\": {\"test_results\": {\"one()\": {\"status\": \"$status\"}}}}""#;
    let passes = Programs::of(&[("forge", passes)])?;
    let (_, log) = passes.runs(&["forge", "test"], job.command.clone())?;
    assert_eq!(turn.heard(&log), Some(vec![Heard::Noticed; 3]), "{log}");

    let within = What {
        folder: "solidity".into(),
        ..run
    };
    assert!(command(&bench.job(&within)?).starts_with("env -C solidity bash -c "));
    Ok(())
}

/// Breaks: send a commit whose submodule the clone lacks, which the build misses there; send one that no stranger can read
/// and that the search stops, or that nobody searched; stop one that GitHub shows; or ask twice about the same one.
#[test]
fn a_submodule_goes_where_github_shows_it_or_the_search_passes_it() -> Outcome {
    let bench = Bench::open()?;
    let library = bench.clone.join("lib");
    let shown = bench.folder().join("github/acme/lib");
    fs::create_dir(&library)?;
    let within = |words: &[&str]| Bench::git_in(&library, words);
    let commits = |text: &str| -> Outcome<String> {
        fs::write(library.join("lib.txt"), text)?;
        within(&["add", "lib.txt"])?;
        let named = ["-c", "user.name=Lin", "-c", "user.email=lin@example.com"];
        within(&[&named[..], &["commit", "-q", "--no-verify", "-m", "more"]].concat())?;
        within(&["rev-parse", "HEAD"])
    };
    within(&["init", "-q", "-b", "trunk"])?;
    within(&["remote", "add", "origin", "https://github.com/acme/lib.git"])?;
    let moves = |to: &str| -> Outcome<What> {
        let entry = format!("160000,{to},lib");
        bench.git(&["update-index", "--add", "--cacheinfo", &entry])?;
        bench.commit(&[])?;
        bench.run(&TEST)
    };
    let passed = |commit: &str| bench.folder().join("searched").join(commit).exists();

    commits("open\n")?;
    let to = shown.display().to_string();
    within(&["clone", "-q", "--bare", ".", &to])?;
    let secret = commits("our-secret-name\n")?;
    let what = moves(&secret)?;
    bench.stays("in its submodule lib", &what)?;
    within(&["push", "-q", "--no-verify", &to, "trunk"])?;
    bench.job(&what)?;
    fs::rename(&shown, bench.folder().join("silent"))?;
    bench.job(&what)?;
    fs::rename(bench.folder().join("silent"), &shown)?;

    within(&["checkout", "-q", "--orphan", "own"])?;
    let own = commits("of our own\n")?;
    let what = moves(&own)?;
    bench.job(&what)?;
    assert!(passed(&own));
    // Of a commit that GitHub shows nothing else is searched.
    bench.push("own")?;
    bench.asks(&Broken, &System::default(), |away| -> Outcome {
        away.job(&what, LATER.parse()?, None)?;
        Ok(())
    })??;

    let what = moves(&"3".repeat(40))?;
    bench.stays("lacks the commit of its submodule lib", &what)?;
    fs::remove_dir_all(&library)?;
    bench.stays("lacks the submodule lib", &what)?;
    Ok(())
}

/// Breaks: build each branch in one folder; stop a clone that stands on no branch; build a pushed head, asked for from a bare
/// commit or by its id, in one folder with all others; or give a new branch, which has no commit yet, the folder of main.
#[test]
fn a_run_goes_to_the_folder_of_its_branch() -> Outcome {
    let bench = Bench::open()?;
    let branch = || bench.job(&bench.run(&TEST)?).map(|job| job.branch);
    for name in ["work/one", "main"] {
        bench.git(&["checkout", "-q", "-b", name])?;
        assert_eq!(branch()?, name);
    }
    bench.git(&["checkout", "-q", "--detach"])?;
    assert_eq!(branch()?, "trunk", "GitHub's branch with that head");
    bench.commit(&[("more.txt", "more\n")])?;
    assert_eq!(branch()?, "no-branch");
    let to = bench.shown().display().to_string();
    let head = bench.head()?;
    bench.git(&["push", "-q", "--no-verify", &to, "HEAD:refs/pull/7/head"])?;
    assert_eq!(branch()?, "pull/7");
    bench.push("work/two")?;
    assert_eq!(branch()?, "work/two");

    bench.git(&["checkout", "-q", "main"])?;
    let of_commit = What {
        commit: Some(head.clone()),
        tree: Some(
            bench
                .git(&["rev-parse", &format!("{head}^{{tree}}")])?
                .parse()?,
        ),
        of_commit: true,
        ..bench.run(&TEST)?
    };
    assert_eq!(bench.job(&of_commit)?.branch, "work/two");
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

/// The settings by which a word of a file shows that its tests start a sandbox.
const HOSTED: &str = r#"
[leaves.hosted."acme/tool"]
starts = ["sandbox-exec", "BOX"]
"#;

/// A bench with tests that start a sandbox: a module for macOS alone, and one test beside others.
fn sandboxes() -> Outcome<Bench> {
    let bench = Bench::with(&format!("{SETTINGS}{HOSTED}"))?;
    let starts = "mod node;\n\n#[test]\nfn a_door_stays_shut() {\n    starts(\"sandbox-exec\");\n}\n";
    bench.commit(&[
        ("tests/command/main.rs", &format!("{MAC}mod sandbox;\n")),
        ("tests/command/sandbox.rs", starts),
        (
            "tests/command/sandbox/node.rs",
            "#[test]\nfn a_script_is_read() {}\n",
        ),
        (
            "tests/lid/my_sandbox.rs",
            &format!("{MAC}#[test]\nfn a_lid_stands_open() {{}}\n"),
        ),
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

/// A test that starts a sandbox is known by its module `sandbox`, else by a word of its file, one new to the settings too.
/// Breaks: leave the words or the module out of the choice; go by a part of the module's name; count a test that every
/// system runs; count a whole suite.
#[test]
fn a_test_that_starts_a_sandbox_is_known_by_its_module_or_a_word() -> Outcome {
    let bench = sandboxes()?;
    let hosted = |words: &[&str]| -> Outcome<bool> {
        let what = bench.run(words)?;
        Ok(bench.asks(&Finds, &System::default(), |away| {
            away.leaves.hosts(&what, away.runner)
        })??)
    };
    for words in [
        &["cargo", "test", "--test", "command", "sandbox"][..],
        &["cargo", "test", "--test", "command", "a_door_stays_shut"],
        &["cargo", "test", "--workspace", "sandbox::a_door"],
        &["cargo", "test", "--test", "command", "a_script_is_read"],
        &["cargo", "test", "--test", "command", "sandbox::node"],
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
    // One of another file stays on this machine, also where its module is named alike.
    for [suite, name] in [["power", "lid"], ["lid", "stands_open"]] {
        bench.stays(
            "picks tests for macOS",
            &bench.run(&["cargo", "test", "--test", suite, name])?,
        )?;
    }
    Ok(())
}

/// Break: refuse the table that a company wrote for a version which had GitHub's Mac run such tests.
#[test]
fn a_table_of_an_earlier_version_reads() -> Outcome {
    let earlier = format!("{HOSTED}branch = \"macos/\"\njobs = [\"Tests on macOS\"]\n");
    let bench = Bench::with(&format!("{SETTINGS}{earlier}"))?;
    let leaves = bench.lanes.leaving().ok_or("nothing leaves")?;
    assert!(leaves.hosted(&"acme/tool".parse()?).is_some());
    Ok(())
}

/// The settings by which GitHub's Linux machines run every test.
pub(crate) const SHARED: &str = r#"
[leaves.whole."acme/tool"]
branch = "linux/"
tests = "Tests"
"#;

/// The words of a run of every test.
pub(crate) const EVERY: [&str; 4] = ["cargo", "test", "--workspace", "--no-fail-fast"];

/// A bench whose whole runs GitHub's Linux machines share.
pub(crate) fn shared() -> Outcome<Bench> {
    Bench::with(&format!("{SETTINGS}{SHARED}"))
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
    let unset = Bench::open()?;
    assert!(!unset.lanes.shares_out(&unset.run(&EVERY)?));
    Ok(())
}

/// What is pushed holds the run's files as they are, in a commit that no request has. Breaks: push the commit that GitHub
/// shows, and the run's jobs stand among a request's checks; push files that nobody released; have GitHub act on a workflow
/// that is not that of main; or compare it with the commit that main and the run share.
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
    // Nor does an older copy than that of main.
    bench.push("trunk")?;
    bench.git(&["switch", "-q", "-c", "older", "HEAD~1"])?;
    bench.stays("is not that of main", &whole(bench.run(&EVERY)?))?;
    Ok(())
}
