//! One test's world: a product clone and a knowledge repository, the records and checks the cases write.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use co_core::{Approvals, Build, Config};
use co_fixtures::github::Repo as _;
use co_fixtures::{Prepared, Suite};
use co_roles::knowledge::{
    Check, Checkout, Checkouts, Finding, Gate, Knowledge, Level, Outside, Playbook, PrVerdicts, Sentence, State,
    Verdict,
};
use serde::Serialize;

pub(crate) type Outcome<T = ()> = Result<T, Box<dyn Error>>;

pub(crate) const REPO: &str = "acme/station";
pub(crate) const OTHER: &str = "acme/gateway";
pub(crate) const LIB: &str = include_str!("../fixtures/knowledge/lib.rs.txt");
pub(crate) const BOOK: &str = include_str!("../fixtures/knowledge/playbook.md");
pub(crate) const README: &str = "# Station\n\nAll report books open by a red ribbon; numbers are refused with a 400.\n";

pub(crate) const READS: &str =
    "The station follows the weather by reading the dial every READ_INTERVAL and writing notes for new hours.";
pub(crate) const READS_AGAIN: &str =
    "The station follows the weather by reading the dial each READ_INTERVAL, writing notes for new hours.";
pub(crate) const LISTENS: &str = "The station follows new dials from a radio broadcast and writes each hour's notes.";
pub(crate) const PAGES: &str = "Every report book opens by a red ribbon over its middle page, never by number.";
pub(crate) const GATEWAY_BOOK: &str =
    "# acme/gateway\n\nServes the gateway.\n\n## Style\n\n- **Quiet:** no logs [LT-15].\n";

/// The credential patterns of the fixture build's `approvals.toml`, which a playbook may not hold.
pub(crate) static APPROVALS: LazyLock<Approvals> = LazyLock::new(|| {
    let build = Build::at(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/build"));
    Config::load(&build).expect("the fixture build loads").approvals
});

/// A git repository a test writes and commits in.
pub(crate) struct Repo<'a>(pub(crate) &'a Path);

impl Repo<'_> {
    /// git's trimmed standard output; a failing git fails the test.
    pub(crate) fn git(&self, args: &[&str]) -> Outcome<String> {
        let done = Command::new("git").arg("-C").arg(self.0).args(args).output()?;
        if !done.status.success() {
            return Err(format!("git {args:?}: {}", String::from_utf8_lossy(&done.stderr)).into());
        }
        Ok(String::from_utf8(done.stdout)?.trim().to_owned())
    }

    /// Everything committed; the new commit.
    pub(crate) fn commit_all(&self, message: &str) -> Outcome<String> {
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
        self.git(&["rev-parse", "HEAD"])
    }
}

/// A record file as a writer puts it.
#[derive(Clone, Serialize)]
pub(crate) struct Body {
    pub(crate) key: String,
    pub(crate) statement: String,
    pub(crate) why: String,
    pub(crate) citations: Vec<Cite>,
    pub(crate) rules: Vec<String>,
    pub(crate) date: String,
    pub(crate) author: String,
    pub(crate) supersedes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) v: Option<u32>,
}

/// One citation of a record file, each field as written.
#[derive(Clone, Default, Serialize)]
pub(crate) struct Cite {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) repo: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) line: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) quote: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) pr: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) commit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) issue: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) note: Option<String>,
}

impl Cite {
    pub(crate) fn file(quote: &str, line: i64) -> Cite {
        Cite {
            kind: Some("file".to_owned()),
            repo: Some(REPO.to_owned()),
            path: Some("src/lib.rs".to_owned()),
            line: Some(line),
            quote: Some(quote.to_owned()),
            ..Cite::default()
        }
    }

    pub(crate) fn pr(link: &str) -> Cite {
        Cite {
            kind: Some("pr".to_owned()),
            pr: Some(link.to_owned()),
            ..Cite::default()
        }
    }
}

/// A record of `statement` on `station/heat-source`, citing the reading comment and one PR.
pub(crate) fn record(statement: &str) -> Body {
    Body {
        key: "station/heat-source".to_owned(),
        statement: statement.to_owned(),
        why: "reading costs half of a broadcast".to_owned(),
        citations: vec![
            Cite::file("Read the dial every interval", 3),
            Cite::pr("https://github.com/acme/station/pull/6"),
        ],
        rules: Vec::new(),
        date: "2026-10-20".to_owned(),
        author: "developer".to_owned(),
        supersedes: Vec::new(),
        v: None,
    }
}

impl Body {
    pub(crate) fn key(mut self, key: &str) -> Body {
        self.key = key.to_owned();
        self
    }

    pub(crate) fn quote(mut self, quote: &str, line: i64) -> Body {
        self.citations[0] = Cite::file(quote, line);
        self
    }

    pub(crate) fn date(mut self, date: &str) -> Body {
        self.date = date.to_owned();
        self
    }

    pub(crate) fn supersedes(mut self, ids: &[&str]) -> Body {
        self.supersedes = ids.iter().map(|id| (*id).to_owned()).collect();
        self
    }
}

/// How strict a check is and what it compares with; the defaults are the Python suite's.
#[derive(Default)]
pub(crate) struct Opts<'a> {
    pub(crate) at: Option<&'a str>,
    pub(crate) outside: Vec<Sentence>,
    pub(crate) ids: &'a [&'a str],
    pub(crate) require_checkouts: bool,
    pub(crate) private: &'a [&'a str],
    pub(crate) online: Option<&'a PrVerdicts>,
}

/// One test's world: a product repository with one commit and an empty knowledge repository.
pub(crate) struct World {
    suite: Suite,
    pub(crate) first: String,
}

impl World {
    pub(crate) fn new() -> Outcome<World> {
        static STATION: Prepared = Prepared::new("station", |product| {
            product.init("main");
            fs::create_dir(product.join("src"))?;
            fs::write(product.join("src/lib.rs"), LIB)?;
            fs::write(product.join("README.md"), README)?;
            Repo(product).commit_all("init")?;
            Ok(())
        });
        let suite = Suite::open()?;
        let product = suite.root().join("station");
        STATION.copy(&product)?;
        let first = Repo(&product).git(&["rev-parse", "HEAD"])?;
        suite.root().join("knowledge").init("main");
        Ok(World { suite, first })
    }

    /// The suite's folder.
    pub(crate) fn base(&self) -> &Path {
        self.suite.root()
    }

    /// The clone of `acme/station`.
    pub(crate) fn product(&self) -> PathBuf {
        self.base().join("station")
    }

    /// The knowledge repository.
    pub(crate) fn root(&self) -> PathBuf {
        self.base().join("knowledge")
    }

    pub(crate) fn put(&self, rel: &str, body: &Body) -> Outcome {
        let file = self.root().join(format!("{rel}.json"));
        fs::create_dir_all(file.parent().ok_or("a record has a folder")?)?;
        fs::write(file, serde_json::to_string_pretty(body)?)?;
        Ok(())
    }

    pub(crate) fn project(&self) -> Outcome {
        #[derive(Serialize)]
        struct Project<'a> {
            repos: [&'a str; 2],
        }
        fs::create_dir_all(self.root().join("projects/acme"))?;
        let project = Project { repos: [REPO, OTHER] };
        fs::write(
            self.root().join("projects/acme/project.json"),
            serde_json::to_string(&project)?,
        )?;
        Ok(())
    }

    pub(crate) fn page(&self, text: &str, repo: &str) -> Outcome {
        let file = self.root().join("repos").join(repo).join("playbook.md");
        fs::create_dir_all(file.parent().ok_or("a playbook has a folder")?)?;
        fs::write(file, text)?;
        Ok(())
    }

    pub(crate) fn load(&self) -> Outcome<Knowledge> {
        Ok(Knowledge::load(&self.root())?)
    }

    pub(crate) fn checkouts(&self, at: Option<&str>) -> Checkouts {
        let checkout = at.map_or_else(
            || Checkout::on_disk(self.product()),
            |at| Checkout::at(self.product(), at),
        );
        Checkouts::from([(REPO.to_owned(), checkout)])
    }

    pub(crate) fn check(&self, opts: Opts<'_>) -> Outcome<Vec<Finding>> {
        let checkouts = self.checkouts(opts.at);
        let gate = Gate {
            checkouts: &checkouts,
            outside: &opts.outside,
            approvals: &APPROVALS,
            online: opts.online,
            require_checkouts: opts.require_checkouts,
            ids: opts.ids.iter().map(|id| (*id).to_owned()).collect(),
            private: opts.private.iter().map(|repo| (*repo).to_owned()).collect(),
        };
        Ok(self.load()?.check(&gate))
    }

    /// The playbook errors of a check that knows one rule's and one decision's id, each `subject: message`.
    pub(crate) fn book_errors(&self, opts: Opts<'_>) -> Outcome<Vec<String>> {
        let found = self.check(Opts {
            ids: &["LT-15", "D-122"],
            ..opts
        })?;
        Ok(found
            .errors(Check::Playbook)
            .iter()
            .map(|f| format!("{}: {}", f.subject, f.message))
            .collect())
    }

    /// The status of the record `id` against the product's working tree.
    pub(crate) fn status(&self, id: &str) -> Outcome<(State, Vec<Verdict>)> {
        let knowledge = self.load()?;
        let statuses = knowledge.statuses(&self.checkouts(None), None);
        let status = statuses.get(id).ok_or("the record has a status")?;
        Ok((status.state.clone(), status.verdicts.clone()))
    }
}

/// What a test reads from a check's findings.
pub(crate) trait Findings {
    /// The errors `check` found.
    fn errors(&self, check: Check) -> Vec<&Finding>;
    /// The messages of the errors `check` found, joined.
    fn said(&self, check: Check) -> String;
    /// Every error, as printed.
    fn failing(&self) -> Vec<String>;
}

impl Findings for [Finding] {
    fn errors(&self, check: Check) -> Vec<&Finding> {
        self.iter()
            .filter(|f| f.level == Level::Error && f.check == check)
            .collect()
    }

    fn said(&self, check: Check) -> String {
        let said: Vec<&str> = self.errors(check).iter().map(|f| f.message.as_str()).collect();
        said.join(" | ")
    }

    fn failing(&self) -> Vec<String> {
        self.iter().filter(|f| f.fails()).map(Finding::to_string).collect()
    }
}

/// How `text` breaks the playbook shape, each `line: why`.
pub(crate) fn problems(text: &str) -> Vec<String> {
    Playbook::of(REPO, text)
        .problems()
        .iter()
        .map(|p| format!("{}: {}", p.line, p.why))
        .collect()
}

/// The outside text of the rule files `rules` and the texts `texts`.
pub(crate) fn outside(rules: &[&Path], texts: &[&Path]) -> Outcome<Outside> {
    let names = |paths: &[&Path]| {
        paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
    };
    Ok(Outside::load(&names(rules), &names(texts))?)
}

/// One rule file line.
#[derive(Serialize)]
pub(crate) struct RuleLine<'a> {
    pub(crate) id: &'a str,
    pub(crate) statement: &'a str,
}
