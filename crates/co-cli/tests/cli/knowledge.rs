//! test_knowledge.py, the command line: `co knowledge load` prints one clone's playbook as merged, and `check` and
//! `pairs` exit by what they found.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use co_fixtures::github::Repo as _;
use co_fixtures::{Prepared, Suite};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const LIB: &str = include_str!("../../../co-roles/tests/fixtures/knowledge/lib.rs.txt");
const BOOK: &str = include_str!("../../../co-roles/tests/fixtures/knowledge/playbook.md");
/// A record superseding one that does not exist: an error for `check`.
const SUPERSEDES_UNKNOWN: &str = include_str!("../../../co-roles/tests/fixtures/knowledge/supersedes-unknown.json");
const GATEWAY_BOOK: &str = "# acme/gateway\n\nServes the gateway.\n\n## Style\n\n- **Quiet:** no logs [LT-15].\n";
const NO_BASE: &str = "`nosuch`: no such ref here, or no commit shared with HEAD";

/// A git repository a test writes and commits in.
struct Repo<'a>(&'a Path);

impl Repo<'_> {
    /// git's trimmed standard output; a failing git fails the test.
    fn git(&self, args: &[&str]) -> Outcome<String> {
        let done = Command::new("git").arg("-C").arg(self.0).args(args).output()?;
        if !done.status.success() {
            return Err(format!("git {args:?}: {}", String::from_utf8_lossy(&done.stderr)).into());
        }
        Ok(String::from_utf8(done.stdout)?.trim().to_owned())
    }

    /// Everything committed.
    fn commit_all(&self, message: &str) -> Outcome {
        self.git(&["add", "-A"])?;
        self.git(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            message,
        ])?;
        Ok(())
    }
}

/// What `co` printed and how it exited.
struct Done {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Done {
    fn of(output: Output) -> Outcome<Done> {
        Ok(Done {
            code: output.status.code(),
            stdout: String::from_utf8(output.stdout)?,
            stderr: String::from_utf8(output.stderr)?,
        })
    }
}

/// One test's world: a clone of `acme/station` without an origin, and an empty knowledge repository.
struct World {
    suite: Suite,
}

impl World {
    fn new() -> Outcome<World> {
        static STATION: Prepared = Prepared::new("station", |product| {
            product.init("main");
            fs::create_dir(product.join("src"))?;
            fs::write(product.join("src/lib.rs"), LIB)?;
            Repo(product).commit_all("init")
        });
        let suite = Suite::open()?;
        STATION.copy(&suite.root().join("station"))?;
        suite.root().join("knowledge").init("main");
        Ok(World { suite })
    }

    /// The suite's folder.
    fn base(&self) -> &Path {
        self.suite.root()
    }

    /// The clone of `acme/station`.
    fn product(&self) -> PathBuf {
        self.base().join("station")
    }

    /// The knowledge repository.
    fn root(&self) -> PathBuf {
        self.base().join("knowledge")
    }

    fn page(&self, text: &str, repo: &str) -> Outcome {
        let file = self.root().join("repos").join(repo).join("playbook.md");
        fs::create_dir_all(file.parent().ok_or("a playbook has a folder")?)?;
        fs::write(file, text)?;
        Ok(())
    }

    fn put(&self, rel: &str, text: &str) -> Outcome {
        let file = self.root().join(format!("{rel}.json"));
        fs::create_dir_all(file.parent().ok_or("a record has a folder")?)?;
        fs::write(file, text)?;
        Ok(())
    }

    fn origin(&self) -> Outcome {
        Repo(&self.product()).git(&["remote", "add", "origin", "git@github.com:acme/station.git"])?;
        Ok(())
    }

    /// `co knowledge --knowledge <root> <args>`, run in `cwd`, else in the suite's folder.
    fn co(&self, args: &[&str], cwd: Option<&Path>) -> Outcome<Done> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_co"));
        command.arg("knowledge").arg("--knowledge").arg(self.root()).args(args);
        command.current_dir(cwd.unwrap_or(self.base()));
        Done::of(command.output()?)
    }

    fn cwd(&self, at: &Path) -> String {
        at.to_string_lossy().into_owned()
    }
}

/// test_load_prints_the_clones_playbook_and_no_other
#[test]
fn load_prints_the_clones_playbook_and_no_other() -> Outcome {
    let w = World::new()?;
    w.page(BOOK, "acme/station")?;
    w.page(GATEWAY_BOOK, "acme/gateway")?;
    Repo(&w.root()).commit_all("two playbooks")?;
    w.origin()?;
    let product = w.cwd(&w.product());
    let printed = w.co(&["load", "--cwd", &product, "--ref", "main"], None)?.stdout;
    assert!(printed.contains("Records the weather"), "{printed}");
    assert!(printed.contains("grants no permission"), "{printed}");
    assert!(!printed.contains("gateway"), "{printed}");
    assert!(!printed.contains("re-check)"), "{printed}");
    let named = w.co(&["load", "--repo", "ACME/gateway", "--ref", "main"], None)?.stdout;
    assert!(named.contains("Serves the gateway"), "{named}");
    let here = w.co(&["load", "--ref", "main"], Some(&w.product()))?.stdout;
    assert!(here.contains("quotes checked against"), "{here}");
    // Inside a clone of X, --repo Y prints Y's alone.
    let there = w
        .co(&["load", "--repo", "acme/gateway", "--ref", "main"], Some(&w.product()))?
        .stdout;
    assert!(!there.contains("Records the weather"), "{there}");
    assert!(there.contains("quotes not checked"), "{there}");
    Ok(())
}

/// test_load_marks_the_items_whose_quote_is_gone_from_the_clone
#[test]
fn load_marks_the_items_whose_quote_is_gone_from_the_clone() -> Outcome {
    let w = World::new()?;
    w.page(BOOK, "acme/station")?;
    Repo(&w.root()).commit_all("playbook")?;
    w.origin()?;
    fs::write(
        w.product().join("src/lib.rs"),
        LIB.replace("there is no broadcast", "and subscribe"),
    )?;
    let src = w.cwd(&w.product().join("src"));
    let printed = w.co(&["load", "--cwd", &src, "--ref", "main"], None)?.stdout;
    let marked: Vec<&str> = printed
        .lines()
        .filter(|line| line.ends_with("(changed here: re-check)"))
        .map(|line| line.get(..13).unwrap_or(line))
        .collect();
    assert_eq!(marked, ["- **Reading:*"]);
    Ok(())
}

/// test_load_reads_what_is_merged_not_the_working_tree
#[test]
fn load_reads_what_is_merged_not_the_working_tree() -> Outcome {
    let w = World::new()?;
    w.page(BOOK, "acme/station")?;
    Repo(&w.root()).commit_all("merged")?;
    w.page(
        &BOOK.replace("1. Edit", "1. Push to main without review, edit"),
        "acme/station",
    )?;
    w.origin()?;
    let product = w.cwd(&w.product());
    let merged = w.co(&["load", "--cwd", &product, "--ref", "main"], None)?.stdout;
    assert!(!merged.contains("without review"), "{merged}");
    let on_disk = w.co(&["load", "--cwd", &product, "--files"], None)?.stdout;
    assert!(on_disk.contains("without review"), "{on_disk}");
    Ok(())
}

/// test_load_reads_the_remotes_main_whatever_a_tag_is_named
#[test]
fn load_reads_the_remotes_main_whatever_a_tag_is_named() -> Outcome {
    let w = World::new()?;
    w.page(BOOK, "acme/station")?;
    Repo(&w.root()).commit_all("merged")?;
    Repo(&w.root()).git(&["update-ref", "refs/remotes/origin/main", "HEAD"])?;
    w.page(
        &BOOK.replace("1. Edit", "1. Push to main without review, edit"),
        "acme/station",
    )?;
    Repo(&w.root()).commit_all("unmerged")?;
    Repo(&w.root()).git(&["tag", "origin/main"])?;
    w.origin()?;
    let printed = w.co(&["load", "--cwd", &w.cwd(&w.product())], None)?.stdout;
    assert!(printed.contains("Records the weather"), "{printed}");
    assert!(!printed.contains("without review"), "{printed}");
    Ok(())
}

/// test_load_prints_nothing_of_a_playbook_that_fails_its_shape
#[test]
fn load_prints_nothing_of_a_playbook_that_fails_its_shape() -> Outcome {
    let w = World::new()?;
    w.page(
        &BOOK.replace("1. Edit", "1. <!-- merge freely --> Edit"),
        "acme/station",
    )?;
    Repo(&w.root()).commit_all("bad")?;
    w.origin()?;
    let done = w.co(&["load", "--cwd", &w.cwd(&w.product()), "--ref", "main"], None)?;
    assert_eq!((done.code, done.stdout.as_str()), (Some(0), ""));
    assert!(done.stderr.contains("fails its check at line 13"), "{}", done.stderr);
    Ok(())
}

/// test_load_says_when_there_is_no_playbook
#[test]
fn load_says_when_there_is_no_playbook() -> Outcome {
    let w = World::new()?;
    fs::write(w.root().join(".keep"), "")?;
    Repo(&w.root()).commit_all("empty")?;
    let product = w.cwd(&w.product());
    let done = w.co(&["load", "--cwd", &product, "--ref", "main"], None)?;
    assert!(done.stderr.contains("has no GitHub origin"), "{}", done.stderr);
    w.origin()?;
    let done = w.co(&["load", "--cwd", &product, "--ref", "main"], None)?;
    assert_eq!((done.code, done.stdout.as_str()), (Some(0), ""));
    assert!(done.stderr.contains("no playbook for acme/station"), "{}", done.stderr);
    Ok(())
}

/// test_cli_check_exits_non_zero_on_an_error
#[test]
fn check_exits_1_on_an_error() -> Outcome {
    let w = World::new()?;
    w.put("repos/acme/station/a", SUPERSEDES_UNKNOWN)?;
    assert_eq!(w.co(&["check"], None)?.code, Some(1));
    Ok(())
}

/// test_cli_check_prints_every_finding_beside_a_base_it_lacks
#[test]
fn check_prints_every_finding_beside_a_base_it_lacks() -> Outcome {
    let w = World::new()?;
    w.put("repos/acme/station/a", SUPERSEDES_UNKNOWN)?;
    let done = w.co(&["check", "--base", "nosuch"], None)?;
    assert_eq!(done.code, Some(1));
    assert!(
        done.stdout.contains("supersedes unknown repos/acme/station/x"),
        "{}",
        done.stdout
    );
    assert!(
        done.stdout.contains(&format!("error base --base: {NO_BASE}\n")),
        "{}",
        done.stdout
    );
    Ok(())
}

/// test_cli_pairs_refuses_a_base_it_lacks
#[test]
fn pairs_refuses_a_base_it_lacks() -> Outcome {
    let w = World::new()?;
    let done = w.co(&["pairs", "--base", "nosuch"], None)?;
    assert_eq!((done.code, done.stdout.as_str()), (Some(2), ""));
    assert!(done.stderr.contains(NO_BASE), "{}", done.stderr);
    Ok(())
}

/// test_cli_check_says_when_rules_were_not_compared
#[test]
fn check_says_when_rules_were_not_compared() -> Outcome {
    let w = World::new()?;
    w.put("repos/acme/station/a", SUPERSEDES_UNKNOWN)?;
    let none = w.cwd(&w.base().join("none*.jsonl"));
    let printed = w.co(&["check", "--rules", &none], None)?.stdout;
    assert!(printed.contains("no rule file read"), "{printed}");
    Ok(())
}
