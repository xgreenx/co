//! A commit that another machine reads for the lints: what goes there, and how its answer comes. Two scripts stand in for the
//! calls.

use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::Mutex,
    time::Duration,
};

use co_core::{
    CommandRunner,
    Sha,
    System,
};
use co_run::{
    Calls,
    Held,
    Machine,
    Reach,
    Reads,
    Stays,
    Wanted,
};

use crate::{
    TAKES,
    away::{
        Bench,
        Finds,
        Hides,
        Outcome,
        SETTINGS,
    },
};

/// The most bytes of an answer here.
const MOST: u64 = 64;

/// The other machine: `order` keeps each order that it gets, has no `co` before it was told to build one, and reads a commit
/// then; `give` prints an answer once one was read.
struct There {
    bench: Bench,
    calls: Calls,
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
        let at = bench.folder().display().to_string();
        let order = format!(
            r#"{TAKES}
head -c "$size" > /dev/null
echo "$order" >> '{at}/orders'
case $order in
  *'|co-lints|make|'*) [ -e '{at}/program' ] || {{ echo 'refused: the server has no co of it'; exit 2; }}; touch '{at}/read' ;;
  *'|co-lints|program|'*) touch '{at}/program' ;;
esac
echo 'started 7 0123456789abcdef0123456789abcdef'
printf '\nended 0123456789abcdef0123456789abcdef 0 1\n'
"#
        );
        let give = format!(
            "tr '\\0' '|' > '{at}/asked'\n[ -e '{at}/read' ] || exit 3\nprintf 'a\\0b\\n'\n"
        );
        fs::write(bench.folder().join("order"), order)?;
        fs::write(bench.folder().join("give"), give)?;
        let by = |script: &str| ["/bin/bash".to_owned(), format!("{at}/{script}")].into();
        Ok(There {
            calls: Calls {
                machine: Machine {
                    call: Reach::Program(by("order")),
                    program: None,
                    opens: Duration::from_secs(20),
                    silent: Duration::from_secs(20),
                    kept: 1000,
                },
                gives: by("give"),
            },
            bench,
            main,
            head,
        })
    }

    /// What `asks` gets of the machine for the head, which changes `base`.
    fn asked<T>(
        &self,
        runner: &dyn CommandRunner,
        base: Option<&Sha>,
        asks: impl FnOnce(&Reads<'_>, &Wanted<'_>) -> T,
    ) -> Outcome<T> {
        let repo = "acme/tool".parse()?;
        self.bench.asks(&Finds, runner, |away| {
            let reads = Reads {
                away: away.clone(),
                calls: self.calls.clone(),
                building: &Mutex::default(),
            };
            let wanted = Wanted {
                of: Held {
                    repo: &repo,
                    git_dir: &self.bench.clone,
                    commit: &self.head,
                    base,
                },
                co: &self.main,
                line: "branch-1",
                words: &["--part=30m".to_owned()],
            };
            asks(&reads, &wanted)
        })
    }

    /// How the head is read there.
    fn reads(
        &self,
        runner: &dyn CommandRunner,
        base: Option<&Sha>,
    ) -> Outcome<Result<(), Stays>> {
        self.asked(runner, base, |reads, wanted| {
            reads.read(wanted, || {
                let repo = "acme/co".parse();
                let repo = repo.map_err(|_| Stays::Here("no name".to_owned()))?;
                Ok((repo, self.bench.clone.clone()))
            })
        })
    }

    fn orders(&self) -> PathBuf {
        self.bench.folder().join("orders")
    }
}

/// Breaks: read a commit before the machine has the `co` that reads it; build that for each commit; ask for an answer by other
/// words than those it is made by; take an answer for text; or
/// call it none where the machine has none yet.
#[test]
fn a_commit_is_read_there_by_the_same_co() -> Outcome {
    let there = There::of(SETTINGS, ("src/plain.rs", b"fn local() {}\n"))?;
    // The source of the `co` is the clone's main here, as GitHub shows it.
    let co = there.bench.folder().join("github/acme/co");
    Bench::git_in(
        &there.bench.clone,
        &["clone", "-q", "--bare", ".", &co.display().to_string()],
    )?;
    let given = || {
        there.asked(&System::default(), Some(&there.main), |reads, wanted| {
            reads.given(wanted, MOST)
        })
    };
    assert_eq!(given()??, None);
    there.reads(&System::default(), Some(&there.main))??;
    assert_eq!(given()??, Some(b"a\0b\n".to_vec()));
    let (main, head) = (&there.main, &there.head);
    let make = format!("acme/tool|branch-1|co-lints|make|{main}|{head}|--part=30m|\n");
    let asked = fs::read_to_string(there.bench.folder().join("asked"))?;
    let give = format!("7\nacme/tool|branch-1|co-lints|give|{main}|{head}|--part=30m|");
    assert_eq!(asked, give);
    let program = format!("acme/co|program|co-lints|program|{main}|\n");
    let orders = fs::read_to_string(there.orders())?;
    assert_eq!(orders, format!("{make}{make}{program}{make}"));

    there.reads(&System::default(), Some(&there.main))??;
    let orders = fs::read_to_string(there.orders())?;
    assert_eq!(orders, format!("{make}{make}{program}{make}{make}"));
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
        let stays = there.reads(runner, base)?.expect_err(why);
        assert!(stays.to_string().contains(why), "{why}: {stays}");
        assert!(!there.orders().exists(), "{why}");
    }
    // GitHub shows it to strangers already.
    let there = There::of(SETTINGS, secret)?;
    fs::write(there.bench.folder().join("program"), "")?;
    there.reads(public, None)??;
    Ok(())
}

/// Breaks: hold more of an answer than was asked for; or take a call that was lost for a commit that was not read.
#[test]
fn a_call_for_an_answer_that_fails_says_so() -> Outcome {
    let there = There::of(SETTINGS, ("a.txt", b"a\n"))?;
    for (does, why) in [
        ("head -c 100 /dev/zero", "gives no answer"),
        ("exit 255", "closed or silent"),
        ("printf a; exit 1", "ends with 1"),
    ] {
        fs::write(there.bench.folder().join("give"), does)?;
        let given = there.asked(&System::default(), None, |reads, wanted| {
            reads.given(wanted, MOST)
        })?;
        let stays = given.expect_err(does);
        assert!(stays.to_string().contains(why), "{does}: {stays}");
    }
    Ok(())
}

/// Break: call for an answer at another address, with another key, or trust another host's.
#[test]
fn a_call_for_an_answer_trusts_the_pinned_key_alone() -> Outcome {
    let folder = tempfile::tempdir()?;
    fs::write(folder.path().join("address"), "192.0.2.7\n")?;
    // Ssh names no key that is not there.
    fs::write(folder.path().join("run-key"), "")?;
    let Calls { gives, .. } = Calls::of(folder.path())?;
    let done = Command::new(&gives[0])
        .arg("-G")
        .args(&gives[1..])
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
    assert_eq!(gives.last().map(String::as_str), Some("build-run"));
    Ok(())
}
