//! A commit that another machine reads for the lints: what goes there, how its answer comes, and how the program that reads it
//! gets there. The machine is the real one behind a stand-in for ssh.

use std::{
    collections::BTreeMap,
    fs::{
        self,
        File,
    },
    io::{
        BufRead as _,
        BufReader,
    },
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    thread,
    time::{
        Duration,
        SystemTime,
    },
};

use co_core::{
    CommandRunner,
    Sha,
    System,
};
use co_fixtures::Program as _;
use co_run::{
    Calls,
    Held,
    Install,
    Reads,
    Stays,
    Wanted,
};

use crate::{
    away::{
        Bench,
        Finds,
        Hides,
        Outcome,
        SETTINGS,
    },
    server::{
        CO,
        World,
    },
};

/// The most bytes of an answer here.
const MOST: u64 = 1000;

/// A clone, and the machine that reads its commit.
struct There {
    bench: Bench,
    world: World,
    /// The call to its program.
    program: Vec<String>,
    main: Sha,
    head: Sha,
}

impl There {
    /// That of a clone whose `head` puts `text` into `file`, by these settings.
    fn of(settings: &str, (file, text): (&str, &[u8])) -> Outcome<There> {
        let bench = Bench::with(settings)?;
        let main = bench.head()?;
        bench.edited(file, text)?;
        let head = bench.commit(&[])?;
        let world = World::new()?;
        Ok(There {
            bench,
            program: world.call()?,
            world,
            main,
            head,
        })
    }

    /// What `asks` gets of the machine for the head by `words`, which changes `base`.
    fn asked<T>(
        &self,
        (runner, base): (&dyn CommandRunner, Option<&Sha>),
        (line, words): (&str, &[&str]),
        asks: impl FnOnce(&Reads<'_>, &Wanted<'_>) -> T,
    ) -> Outcome<T> {
        let (repo, co) = ("acme/tool".parse()?, CO.parse()?);
        let words: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
        self.bench.asks(&Finds, runner, |away| {
            let reads = Reads {
                away: away.clone(),
                program: self.program.clone(),
            };
            let wanted = Wanted {
                of: Held {
                    repo: &repo,
                    git_dir: &self.bench.clone,
                    commit: &self.head,
                    base,
                },
                co: &co,
                line,
                words: &words,
            };
            asks(&reads, &wanted)
        })
    }

    /// How the head is read in the folder of `line` by `words`.
    fn reads(&self, line: &str, words: &[&str]) -> Outcome<Result<(), Stays>> {
        let on = (&System::default() as &dyn CommandRunner, Some(&self.main));
        self.reads_by(on, (line, words))
    }

    fn reads_by(
        &self,
        on: (&dyn CommandRunner, Option<&Sha>),
        by: (&str, &[&str]),
    ) -> Outcome<Result<(), Stays>> {
        self.asked(on, by, |reads, wanted| {
            reads.read(wanted, || Err(Stays::Here("it is there".to_owned())))
        })
    }

    /// The answer that `words` made.
    fn given(&self, words: &[&str]) -> Outcome<Result<Option<String>, Stays>> {
        let on = (&System::default() as &dyn CommandRunner, None);
        let given = self.asked(on, ("main", words), |reads, wanted| {
            reads.given(wanted, MOST)
        })?;
        Ok(given.map(|given| given.map(|given| String::from_utf8_lossy(&given).into())))
    }

    /// The folder of the readings there, or what stands in it.
    fn readings(&self, name: &str) -> PathBuf {
        self.world.at("home/work/.lints").join(name)
    }
}

/// Breaks: read a commit anew that was read by the same words; take the answer of one set of words for another's; let a run
/// write what the lints read, or give it anything of its caller; or call an answer none that is there.
#[test]
fn a_commit_is_read_once_by_the_same_words() -> Outcome {
    let there = There::of(SETTINGS, (".gitignore", b"built\n"))?;
    let part = ["--part=30m"];
    assert_eq!(there.given(&part)?, Ok(None));
    let forge = there.world.at("tools/foundry");
    for version in ["1.9.0", "1.10.0"] {
        let programs = forge.join(version).join("bin");
        fs::create_dir_all(&programs)?;
        programs.join("forge").script("#!/bin/bash\n")?;
    }
    there.reads("main", &part)??;
    let answer = there.given(&part)??.ok_or("no answer")?;
    let home = there.world.server.home.display().to_string();
    let made = format!("{home}/work/.lints/acme.tool/main.made");
    let begins = format!("callers make {home}/reading/build ");
    let ends = format!(
        " {made}/answer --in-a-fence --answers acme/tool@{} --part=30m --starts={}/1.10.0/bin\n",
        there.head,
        forge.display()
    );
    assert!(
        answer.starts_with(&begins) && answer.ends_with(&ends),
        "{answer}"
    );
    let fenced = fs::read_to_string(there.world.at("fenced"))?;
    for says in [
        format!("--ro-bind {home}/programs {home}/programs "),
        format!("--ro-bind {home}/answers {home}/answers "),
        format!(
            "--tmpfs {home}/reading --bind {made}/lints {home}/reading/build --ro-bind {home}/programs/{CO} \
             {home}/reading/0123abcd --clearenv --setenv HOME {home} --setenv LANG C.UTF-8 "
        ),
        format!("--setenv PATH {home}/.cargo/bin:/usr/local/bin:/usr/bin:/bin "),
    ] {
        assert!(fenced.contains(&says), "{says}: {fenced}");
    }

    let built = || fs::read_to_string(there.readings("acme.tool/main/built"));
    there.reads("main", &part)??;
    assert_eq!(built()?, "read\n");
    for words in [&["--part=30m", "--feature=e2e"][..], &["--part=1h"]] {
        assert_eq!(there.given(words)?, Ok(None), "{words:?}");
        there.reads("main", words)??;
        let other = there.given(words)??.ok_or("no answer")?;
        assert!(other.contains(&words.join(" ")), "{other}");
    }
    assert_eq!(built()?, "read\n".repeat(3));

    let on = (&System::default() as &dyn CommandRunner, None);
    there.asked(on, ("main", &part), |reads, wanted| reads.forgets(wanted))??;
    assert_eq!(there.given(&part)?, Ok(None));
    assert!(there.given(&["--part=1h"])??.is_some());
    Ok(())
}

/// Breaks: read a commit in the folder of its branch's tests; or begin a new branch with nothing.
#[test]
fn the_readings_have_folders_of_their_own() -> Outcome {
    let there = There::of(SETTINGS, (".gitignore", b"built\n"))?;
    there.reads("main", &["--part=1h"])??;
    there.reads("one", &["--part=2h"])??;
    let built = fs::read_to_string(there.readings("acme.tool/one/built"))?;
    assert_eq!(built, "read\nread\n");
    assert!(!there.world.at("home/work/acme").exists());
    Ok(())
}

/// Break: take what a build has another file stand for.
#[test]
fn a_link_in_the_place_of_an_answer_is_none() -> Outcome {
    let there = There::of(SETTINGS, ("a.txt", b"a\n"))?;
    let own = there.world.server.program.join("co");
    own.script("#!/bin/bash\nln -s /etc/hosts \"$5\"\n")?;
    there.reads("main", &[])??;
    assert_eq!(there.given(&[])?, Ok(None));
    Ok(())
}

/// Breaks: give what a link stands for, or the files beside another answer; give more bytes than were asked for; let a name lead
/// elsewhere; leave the files there when the answer goes; or keep those that nobody took.
#[test]
fn the_files_beside_an_answer_come_by_their_names() -> Outcome {
    let there = There::of(SETTINGS, ("a.txt", b"a\n"))?;
    let own = there.world.server.program.join("co");
    let [one, linked, absent] =
        ["0", "1", "2"].map(|sign| format!("{}.flow-1", sign.repeat(64)));
    own.script(&format!(
        "#!/bin/bash\ntouch \"$5\"\n[ ! -e \"$5.flows\" ] || exit 1\n[[ \"$*\" != *1h* ]] || exit 0\n\
         mkdir \"$5.flows\"\ncd \"$5.flows\"\nprintf a > {one}\nln -s /etc/hosts {linked}\n"
    ))?;
    let on = (&System::default() as &dyn CommandRunner, None);
    let given = |words: &[&str], names: &[&String], most| {
        let names: Vec<String> = names.iter().map(|name| (*name).clone()).collect();
        there.asked(on, ("main", words), |reads, wanted| {
            reads.code(wanted, &names, most)
        })
    };
    there.reads("main", &[])??;
    let all = [&one, &linked, &absent];
    let first = BTreeMap::from([(one.clone(), b"a".to_vec())]);
    assert_eq!(given(&[], &all, 1)?, Ok(first));
    assert!(given(&[], &all, 0)?.is_err());
    assert!(given(&[], &[&"../answer".to_owned()], MOST)?.is_err());

    let others = there.world.server.home.join("answers/acme/tool/another");
    let [old, new] = ["old.flows", "new.flows"].map(|name| others.join(name));
    for folder in [&old, &new] {
        fs::create_dir_all(folder)?;
        fs::write(folder.join(&one), "a")?;
    }
    let before = SystemTime::now() - Duration::from_secs(2 * 60 * 60);
    File::open(&old)?.set_modified(before)?;
    there.reads("main", &["--part=1h"])??;
    assert!(!old.exists() && new.join(&one).exists());
    assert_eq!(given(&["--part=1h"], &all, MOST)?, Ok(BTreeMap::new()));
    there.asked(on, ("main", &[]), |reads, wanted| reads.forgets(wanted))??;
    assert_eq!(given(&[], &all, MOST)?, Ok(BTreeMap::new()));
    Ok(())
}

/// Break: move them by their name alone, which no system does from one disk to another.
#[cfg(target_os = "linux")]
#[test]
fn the_files_beside_an_answer_go_to_another_disk() -> Outcome {
    use std::{
        os::unix::fs::{
            MetadataExt as _,
            symlink,
        },
        slice,
    };

    use tempfile::TempDir;

    let there = There::of(SETTINGS, ("a.txt", b"a\n"))?;
    let disk = TempDir::new_in("/dev/shm")?;
    let home = &there.world.server.home;
    assert_ne!(disk.path().metadata()?.dev(), home.metadata()?.dev());
    symlink(disk.path(), home.join("answers"))?;
    let name = format!("{}.flow-1", "0".repeat(64));
    let own = there.world.server.program.join("co");
    own.script(&format!(
        "#!/bin/bash\ntouch \"$5\"\nmkdir \"$5.flows\"\nprintf a > \"$5.flows/{name}\"\n"
    ))?;
    there.reads("main", &[])??;
    let on = (&System::default() as &dyn CommandRunner, None);
    let given = there.asked(on, ("main", &[]), |reads, wanted| {
        reads.code(wanted, slice::from_ref(&name), MOST)
    })?;
    assert_eq!(given, Ok(BTreeMap::from([(name.clone(), b"a".to_vec())])));
    let left = there
        .readings("acme.tool/main.made/answer.flows")
        .join(name);
    assert!(!left.exists());
    Ok(())
}

/// Breaks: call a reading lost without the machine's reason; or keep that reason there.
#[test]
fn a_lost_reading_says_why() -> Outcome {
    let there = There::of(SETTINGS, ("a.txt", b"a\n"))?;
    let answers = there.world.server.home.join("answers");
    let own = there.world.server.program.join("co");
    own.script(&format!(
        "#!/bin/bash\ntouch \"$5\"\nrm -rf '{0}'\ntouch '{0}'\n",
        answers.display()
    ))?;
    let lost = there.reads("main", &[])?.map_err(|why| why.to_string());
    let why = lost.err().ok_or("it was read")?;
    let says = format!(
        "the other machine was lost before the end; its last lines: {}/",
        answers.display()
    );
    assert!(why.starts_with(&says), "{why}");
    Ok(())
}

/// Breaks: read more than four commits at once; or have the fourth one wait.
#[test]
fn four_commits_are_read_at_a_time() -> Outcome {
    let mut there = There::of(SETTINGS, ("a.txt", b"a\n"))?;
    fs::create_dir_all(there.readings(""))?;
    let holds = |one: u8| -> Outcome<File> {
        let lock = File::create(there.readings(&format!("lock.{one}")))?;
        lock.lock()?;
        Ok(lock)
    };
    let mut held = [1, 2, 3]
        .map(holds)
        .into_iter()
        .collect::<Outcome<Vec<_>>>()?;
    there.reads("main", &["--part=1h"])??;
    held.push(holds(4)?);
    let said = there.world.at("said");
    assert!(Command::new("mkfifo").arg(&said).status()?.success());
    let call = there.program.join("' '");
    let tells = format!("set -o pipefail; '{call}' | tee '{}'", said.display());
    there.program = ["/bin/bash", "-c", &tells].map(str::to_owned).into();
    let second = ["--part=2h"];
    thread::scope(|scope| {
        let fifth = scope.spawn(|| {
            let read = there.reads("two", &second);
            read.map_err(|error| error.to_string())
        });
        let mut lines = BufReader::new(File::open(&said).expect("a pipe")).lines();
        let waits = lines.any(|line| line.is_ok_and(|line| line == "waits 1"));
        assert!(waits, "it did not wait for a place");
        assert!(!there.readings("acme.tool/two.made/begun").exists());
        held.swap_remove(1);
        lines.for_each(drop);
        assert_eq!(fifth.join().expect("no panic"), Ok(Ok(())));
    });
    Ok(())
}

/// Breaks: bring the program there for each commit; read a commit elsewhere where it did not come; or try again and again.
#[test]
fn a_machine_that_lacks_the_program_gets_it_once() -> Outcome {
    let mut there = There::of(SETTINGS, ("a.txt", b"a\n"))?;
    let stands = there.world.at("stands");
    let call = there.program.join("' '");
    let lacks = format!(
        "[ -e '{}' ] || {{ echo 'lacks the program'; exit 3; }}; exec '{call}'",
        stands.display()
    );
    there.program = ["/bin/bash", "-c", &lacks].map(str::to_owned).into();
    assert_eq!(there.given(&[])?, Ok(None));
    let on = (&System::default() as &dyn CommandRunner, None);
    let brought = |came, brings: bool| {
        let laid = brings.then(|| fs::write(&stands, ""));
        laid.transpose().expect("a file");
        came
    };
    let reads = |came: Result<(), Stays>, brings: bool| {
        there.asked(on, ("main", &[]), |reads, wanted| {
            reads.read(wanted, || brought(came, brings))
        })
    };
    let full = Err(Stays::Here("no space is left".to_owned()));
    assert_eq!(reads(full.clone(), false)?, full);
    let still = "the other machine still lacks this version".to_owned();
    assert_eq!(reads(Ok(()), false)?, Err(Stays::Shut(still)));
    assert_eq!(reads(Ok(()), true)?, Ok(()));
    assert!(there.given(&[])??.is_some());
    assert_eq!(reads(full, false)?, Ok(()));
    Ok(())
}

/// Breaks: send what GitHub may not know without the search; a file that it does not read; a private repository whose files
/// were not all searched; or one that the settings keep here.
#[test]
fn nothing_goes_to_be_read_that_the_search_stops() -> Outcome {
    let private = format!("{SETTINGS}here = [\"acme/other\"]\n");
    let kept = format!("{SETTINGS}here = [\"acme/tool\"]\n");
    let secret: (&str, &[u8]) = ("kept.txt", b"our-secret-name\n");
    let public = &System::default() as &dyn CommandRunner;
    for (settings, change, runner, is_pushed, why) in [
        (SETTINGS, secret, public, false, "our-secret-name"),
        (
            SETTINGS,
            ("a.png", b"\0".as_slice()),
            public,
            false,
            "a.png",
        ),
        (&private, secret, &Hides, false, "our-secret-name"),
        (&private, secret, &Hides, true, "our-secret-name"),
        (
            &kept,
            ("a.txt", b"a\n".as_slice()),
            public,
            false,
            "keep acme/tool",
        ),
    ] {
        let there = There::of(settings, change)?;
        let base = (!is_pushed).then_some(&there.main);
        let stays = there
            .reads_by((runner, base), ("main", &[]))?
            .expect_err(why);
        assert!(stays.to_string().contains(why), "{why}: {stays}");
        assert!(!there.world.at("home/work").exists(), "{why}");
    }
    // GitHub shows it to strangers already.
    let there = There::of(SETTINGS, secret)?;
    there.reads_by((public, None), ("main", &[]))??;
    Ok(())
}

/// Breaks: hold more of an answer than was asked for; or take a call that was lost for a commit that was not read.
#[test]
fn a_call_for_an_answer_that_fails_says_so() -> Outcome {
    let mut there = There::of(SETTINGS, ("a.txt", b"a\n"))?;
    for (does, why) in [
        ("head -c 10000 /dev/zero", "gives no answer"),
        ("exit 255", "closed or silent"),
        ("printf a; exit 1", "ends with 1"),
    ] {
        there.program = ["/bin/bash", "-c", does].map(str::to_owned).into();
        let stays = there.given(&[])?.expect_err(does);
        assert!(stays.to_string().contains(why), "{does}: {stays}");
    }
    Ok(())
}

/// The stand-ins of the server where a `co` is built: the limit, the fence, and a cargo that builds what `src` says.
const BUILDS: [(&str, &str); 6] = [
    ("rustup", "exit 0\n"),
    // macOS has neither of the two.
    ("flock", "exit 0\n"),
    ("sha256sum", "exec shasum -a 256 \"$@\"\n"),
    (
        "systemd-run",
        "echo \"$*\" > \"$HOME/limits\"\nwhile [[ $1 == -* ]]; do [ \"$1\" != -p ] || shift; shift; done\nexec \"$@\"\n",
    ),
    (
        "bwrap",
        "echo \"$*\" > \"$HOME/fenced\"\nwhile [ \"$1\" != -- ]; do [[ \"$1 $3\" != '--bind '*/checkout ]] || at=$2; shift; done\n\
         shift 4\ncd \"$at\" && exec \"$@\"\n",
    ),
    (
        "cargo",
        "echo \"$*\" >> \"$HOME/built\"\nread -r does < src\n[ \"$does\" != fails ] || { echo 'no space is left'; exit 101; }\n\
         mkdir -p target/release\ncp src target/release/co\nchmod +x target/release/co\n\
         for commit in clippy/*/commit; do\n  built=${commit%/commit}/target/release\n  mkdir -p \"$built\"\n  cp \"$commit\" \
         \"$built/co-clippy\"\ndone\n",
    ),
];

/// A clone whose commits are versions of a `co`, and the home of a server that builds them.
struct Builds {
    bench: Bench,
    home: PathBuf,
}

impl Builds {
    fn new() -> Outcome<Builds> {
        let bench = Bench::open()?;
        let home = bench.folder().join("server's home");
        fs::create_dir_all(home.join("bin"))?;
        for (name, script) in BUILDS {
            home.join("bin")
                .join(name)
                .script(&format!("#!/bin/bash\n{script}"))?;
        }
        Ok(Builds { bench, home })
    }

    /// How the version `commit` comes there, by the words that ssh would hand to the server's shell.
    fn installs(&self, commit: &Sha) -> Outcome<Result<(), Stays>> {
        let folder = self.bench.folder().join("machine");
        fs::create_dir_all(&folder)?;
        fs::write(folder.join("address"), "192.0.2.7\n")?;
        let words = Install::call(&folder, commit)?;
        let words = words.last().ok_or("no words")?;
        let home = format!("HOME={}", self.home.display());
        let path = format!("PATH={}:/usr/bin:/bin", self.home.join("bin").display());
        let call = ["/usr/bin/env", &home, &path, "/bin/sh", "-c", words];
        let repo = "acme/tool".parse()?;
        self.bench.asks(&Finds, &System::default(), |away| {
            let install = Install {
                away: away.clone(),
                of: Held {
                    repo: &repo,
                    git_dir: &self.bench.clone,
                    commit,
                    base: None,
                },
            };
            install.goes(&call.map(str::to_owned))
        })
    }

    fn built(&self) -> Outcome<usize> {
        Ok(fs::read_to_string(self.home.join("built"))?.lines().count())
    }
}

/// Breaks: build a version that is there; lay one into the folder of an older build that lost its `co`; build all anew for the next one, or take away the source of a clippy that a build brought; let the build raise its limit, or write a program or an
/// answer; leave a clippy without the digest by which its readings lie, or keep one that the version lacks; or leave half a version where a build failed.
#[test]
fn a_version_is_built_there_once_from_the_files_of_its_commit() -> Outcome {
    let builds = Builds::new()?;
    let clippy = "clippy/1.2.3/commit";
    let build = ("clippy/build.sh", "");
    let first = [
        ("src", "first\n"),
        ("same", "same\n"),
        (clippy, "a\n"),
        build,
    ];
    let first = builds.bench.commit(&first)?;
    let program = |commit: &Sha| builds.home.join("programs").join(commit.as_str());
    builds.installs(&first)??;
    builds.installs(&first)??;
    assert_eq!(builds.built()?, 1);
    assert_eq!(fs::read_to_string(program(&first).join("co"))?, "first\n");
    // Who cleaned files by their age left the folder.
    fs::remove_file(program(&first).join("co"))?;
    builds.installs(&first)??;
    assert_eq!(builds.built()?, 2);
    assert_eq!(fs::read_to_string(program(&first).join("co"))?, "first\n");
    assert!(program(&first).join("co-clippy-1.2.3").exists());
    let digest = fs::read_to_string(program(&first).join("clippy"))?;
    assert_eq!(digest.trim().len(), 16, "{digest}");
    let limits = fs::read_to_string(builds.home.join("limits"))?;
    let within = "--user --scope --quiet -p MemoryMax=40% -p MemorySwapMax=0 -p OOMPolicy=continue bash -c ";
    assert!(limits.starts_with(within), "{limits}");
    let fenced = fs::read_to_string(builds.home.join("fenced"))?;
    let home = builds.home.display();
    for says in [
        format!(
            "--ro-bind {home}/programs {home}/programs --ro-bind {home}/answers {home}/answers "
        ),
        "--ro-bind /sys /sys --tmpfs /run/user ".to_owned(),
        "timeout --kill-after=10 1800 bash -ec umask 022".to_owned(),
    ] {
        assert!(fenced.contains(&says), "{says}: {fenced}");
    }

    let folder = builds.home.join("work/xgreenx/co/program");
    let written = |file: &Path| fs::metadata(folder.join(file))?.modified();
    let before = written(Path::new("same"))?;
    // It is of another clippy, and the old one's build stands there still.
    builds.bench.git(&["rm", "--quiet", clippy])?;
    let second = [("src", "second\n"), ("clippy/1.2.4/commit", "b\n")];
    let second = builds.bench.commit(&second)?;
    builds.installs(&second)??;
    assert!(!program(&second).join("co-clippy-1.2.3").exists());
    assert!(program(&second).join("co-clippy-1.2.4").exists());
    assert_eq!(written(Path::new("same"))?, before);
    assert_eq!(fs::read_to_string(program(&second).join("co"))?, "second\n");
    assert_eq!(fs::read_to_string(program(&first).join("co"))?, "first\n");

    let brought = folder.join("clippy/1.2.4/source/lib.rs");
    fs::create_dir_all(folder.join("clippy/1.2.4/source"))?;
    fs::write(&brought, "clippy's\n")?;
    let third = builds.bench.commit(&[("src", "fails\n")])?;
    let Err(Stays::Here(why)) = builds.installs(&third)? else {
        return Err("a build that failed brought a version".into());
    };
    assert!(
        why.starts_with("the other machine did not build this version: "),
        "{why}"
    );
    assert!(why.ends_with("no space is left"), "{why}");
    assert!(!program(&third).exists());
    assert!(brought.exists());
    Ok(())
}

/// Breaks: a script or a fence that the tools of a build server refuse, though the stand-ins here take it.
#[test]
#[ignore = "builds co by the tools of a build server, on which it is started"]
fn the_tools_of_a_build_server_do_it() -> Outcome {
    let top = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let script = ["bash", "server/try.sh"];
    let status = Command::new(script[0])
        .arg(script[1])
        .current_dir(top)
        .status()?;
    assert!(status.success(), "{status}");
    Ok(())
}

/// Break: call for an answer at another address, with another key, or trust another host's.
#[test]
fn a_call_for_an_answer_trusts_the_pinned_key_alone() -> Outcome {
    let folder = tempfile::tempdir()?;
    fs::write(folder.path().join("address"), "192.0.2.7\n")?;
    // Ssh names no key that is not there.
    fs::write(folder.path().join("run-key"), "")?;
    let co = CO.parse()?;
    let Calls { program, .. } = Calls::of(folder.path(), &co)?;
    let done = Command::new(&program[0])
        .arg("-G")
        .args(&program[1..])
        .output()?;
    let told = String::from_utf8(done.stdout)?;
    let at = folder.path().display();
    for line in [
        "user dev".to_owned(),
        "hostname 192.0.2.7".to_owned(),
        "stricthostkeychecking true".to_owned(),
        "batchmode yes".to_owned(),
        "identitiesonly yes".to_owned(),
        "hostkeyalias build-server".to_owned(),
        format!("identityfile {at}/run-key"),
        format!("userknownhostsfile {at}/known_hosts"),
    ] {
        assert!(told.lines().any(|one| one == line), "{line}: {told}");
    }
    let starts = format!("exec programs/{CO}/co server run --memory 40");
    assert!(program.last().is_some_and(|words| words.ends_with(&starts)));
    Ok(())
}
