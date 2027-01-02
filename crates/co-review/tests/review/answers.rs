//! The questions a change is asked about its calls to other services: the author's answers, the reviewer's judgements
//! and what an approve and a merge wait for.

use std::{
    cell::Cell,
    path::Path,
    sync::atomic::Ordering,
};

use co_core::{
    Build,
    ChangeId,
    ChangeOpened,
    ChangeShown,
    MANAGER,
    Mend,
    PrOutside,
    PrRow,
    PrSettled,
    PrState,
    PrTagged,
    REVIEWER,
    Repo,
    ReposAdded,
    ScopePlaces,
    Sha,
    ShapeAsked,
    Subject,
    TEAM_LEAD,
    TakeSaid,
    Taken,
    Verdict,
};
use co_fixtures::{
    Suite,
    cost::{
        Cost,
        FEW,
        HoldsCosts as _,
        MANY,
        line,
    },
    github::{
        Asked,
        FakeGitHub,
    },
    pr,
    tasks::{
        BASE_TIP,
        HEAD,
        REPO,
        URL,
        commit_id,
        pull,
        repositories,
        subject,
    },
};
use co_github::{
    Compare,
    FileDiff,
    PR_FILES,
    RollupState,
};
use co_lints::{
    Kept,
    KeptRules,
    Linted,
};
use co_review::{
    answers::{
        AskedAt,
        AskedTask,
        Callers,
        CodeChecks,
        GivenAnswers,
        Looked,
        NoCallers,
        ToReview,
        ToldAuthor,
        Weighed,
    },
    findings::Findings,
    live::{
        Live,
        Reads,
    },
    look::LookWords,
    merge::MergeRequest,
    verdict::Judgment,
};
use co_store::{
    Joint,
    task::{
        NoReviews,
        TaskFile,
        Tasks,
        Voice,
    },
};
use serde::Serialize;

use crate::{
    approvers,
    findings::{
        Doc,
        Found,
        Judged,
        OPEN,
        SMALL,
    },
    fixture::{
        Desk,
        LATER,
        Outcome,
        SECOND_REPO,
    },
    merge,
};

/// One kind of call with two questions; `MODE` is filled in.
const SETTINGS: &str = r#"
mode = "MODE"
author = "Answer each."
reviewer = "Open each place."
skip = ['(^|/)tests/']
[question]
silent = "It never answers?"
refusing = "It refuses?"
[kind.site-read]
what = "a page"
asks = ["silent", "refusing"]
[example]
call = "a read"
question = "silent"
good = "shown: a.rs:1"
bad = "cannot: it answers."
why = "It hopes."
[language.rust]
files = [".rs"]
comment = '^\s*//'
[[language.rust.call]]
kind = "site-read"
find = ['http\.get\(']
"#;
/// Three questions at one time under ten changed lines: of a stored shape, then of any change.
const SETS: &str = r#"
author = "Show each."
asked_at_once = { small = 3, large = 4, lines = 10 }
[[set]]
name = "stored"
scopes = ["stored-shape"]
[[set.question]]
name = "old-reader"
text = "Who reads the old shape?"
card = "cards/developer.md:4"
[[set.question]]
name = "old-rows"
text = "What of the rows there?"
card = "cards/developer.md:5"
[[set]]
name = "general"
any = true
[[set.question]]
name = "simpler"
text = "Which line can go?"
card = "cards/developer.md:6"
"#;
const SCOPES: &str = r#"
comment = '^\s*//'
[[scope]]
name = "stored-shape"
files = ['\.rs$']
added = ['Serialize']
removed = ['Serialize']
"#;
/// Two questions at one time for a developer that reviews, and one for a security auditor.
const ROLES: &str = r#"
author = "Show each."
reviewer = "Before your verdict."
asked_at_once = { small = 3, large = 4, lines = 10, review = 2 }
[[set]]
name = "own-reads"
role = "developer"
scopes = ["stored-shape"]
[[set.question]]
name = "reads"
text = "Who reads it?"
card = "cards/developer.md:4"
[[set.question]]
name = "case"
text = "Which input is untried?"
card = "cards/developer.md:5"
[[set]]
name = "own-general"
role = "developer"
any = true
[[set.question]]
name = "past"
text = "What stands past the limit?"
card = "cards/developer.md:6"
[[set]]
name = "own-guard"
role = "security-auditor"
any = true
[[set.question]]
name = "blank"
text = "The guard is empty?"
card = "cards/auditor.md:4"
"#;
/// The file the change adds, with one call and the line that bounds it.
pub(crate) const ONE: &[&str] = &[
    "fn go() {",
    "    http.get(first);",
    "    within(LIMIT);",
    "}",
];
/// The file with a second call.
const TWO: &[&str] = &[
    "fn go() {",
    "    http.get(first);",
    "    within(LIMIT);",
    "    http.get(second);",
    "}",
];
/// The file without the line that bounds the first call.
const UNBOUND: &[&str] = &[
    "fn go() {",
    "    http.get(first);",
    "    http.get(second);",
    "}",
];

/// An entry of the list, as each side writes it.
#[derive(Clone, Copy, Serialize)]
pub(crate) struct Entry {
    pub(crate) set: &'static str,
    pub(crate) place: Place,
    pub(crate) question: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) shown: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cannot: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) held: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) finding: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) mended: Option<&'static str>,
    /// Of a point: what is built in place of the owner's words, and why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) changed: Option<Changed>,
    /// Of a point: the row that builds it, and why.
    #[serde(rename = "in", skip_serializing_if = "Option::is_none")]
    pub(crate) elsewhere: Option<Elsewhere>,
}

/// A point built otherwise, as its author writes it.
#[derive(Clone, Copy, Serialize)]
pub(crate) struct Changed {
    pub(crate) proposed: &'static str,
    pub(crate) why: &'static str,
}

/// A point left to another row, as its author writes it.
#[derive(Clone, Copy, Serialize)]
pub(crate) struct Elsewhere {
    pub(crate) row: &'static str,
    pub(crate) why: &'static str,
}

/// The calls an entry speaks of, by their numbers.
#[derive(Clone, Copy, Serialize)]
#[serde(untagged)]
pub(crate) enum Place {
    One(usize),
    Several(&'static [usize]),
}

/// A list on its own, as an author writes it.
#[derive(Serialize)]
struct List<'e> {
    answers: &'e [Entry],
}

/// A review with a list, as its reviewer writes it.
#[derive(Serialize)]
struct Review<'e> {
    #[serde(flatten)]
    doc: Doc<'e>,
    answers: &'e [Entry],
}

pub(crate) const SILENT: Entry = Entry {
    set: "calls",
    place: Place::One(1),
    question: "silent",
    shown: None,
    cannot: None,
    held: None,
    finding: None,
    mended: None,
    changed: None,
    elsewhere: None,
};
const REFUSING: Entry = Entry {
    question: "refusing",
    ..SILENT
};
/// The author's answers for the first call.
pub(crate) const ANSWERS: [Entry; 2] = [
    Entry {
        shown: Some("src/net.rs:3"),
        ..SILENT
    },
    Entry {
        cannot: Some("the caller sends nothing"),
        ..REFUSING
    },
];
/// The reviewer's judgements of them.
pub(crate) const HELD: [Entry; 2] = [
    Entry {
        held: Some(true),
        ..SILENT
    },
    Entry {
        held: Some(true),
        ..REFUSING
    },
];

/// A review with the answers to the questions of its reviewer's role.
#[derive(Serialize)]
struct Own<'e> {
    #[serde(flatten)]
    doc: Doc<'e>,
    own: &'e [OwnEntry<'e>],
    traces: &'e [TraceEntry],
}

/// An answer about traces of the change.
#[derive(Clone, Copy, Serialize)]
pub(crate) struct TraceEntry {
    pub(crate) trace: Place,
    pub(crate) cannot: &'static str,
}

/// One of them.
#[derive(Clone, Copy, Serialize)]
pub(crate) struct OwnEntry<'q> {
    pub(crate) question: &'q str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) shown: Option<&'q str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cannot: Option<&'q str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) finding: Option<usize>,
}

const READS: OwnEntry<'static> = OwnEntry {
    question: "reads",
    shown: Some("src/net.rs:1"),
    cannot: None,
    finding: Some(1),
};

/// PR 9, which adds `src/net.rs`, on a desk whose settings ask in a mode.
pub(crate) struct Case {
    pub(crate) desk: Desk,
    pub(crate) github: FakeGitHub,
    nine: Subject,
    pub(crate) head: Sha,
    /// What the lints say of the head.
    pub(crate) linted: Option<Linted>,
    pub(crate) kept: Option<Kept>,
    /// How often a verdict asked for that.
    pub(crate) looks: Cell<usize>,
    suite: Suite,
}

impl Case {
    /// What the lints found in the change, which no kept check read.
    fn lints(&self) -> CodeChecks<'_> {
        CodeChecks {
            linted: self.linted.as_ref(),
            kept: None,
        }
    }

    pub(crate) fn open(mode: &str) -> Outcome<Case> {
        let suite = Suite::open()?;
        let settings = SETTINGS.replace("MODE", mode);
        let at = suite.root().join("build");
        std::fs::create_dir(&at)?;
        let mut case = Case {
            desk: Desk::open()?.with_settings(&at, "outside.toml", &settings)?,
            github: FakeGitHub::new(),
            nine: subject(URL),
            head: commit_id(HEAD),
            linted: None,
            kept: None,
            looks: Cell::default(),
            suite,
        };
        case.push(HEAD, ONE);
        Ok(case)
    }

    /// The same, with sets of questions about the whole change.
    fn with_sets(mode: &str) -> Outcome<Case> {
        let case = Case::open(mode)?;
        case.set("questions.toml", SETS)?;
        case.set("scopes.toml", SCOPES)?;
        Ok(case)
    }

    /// The same with questions for reviewers alone.
    pub(crate) fn by_role() -> Outcome<Case> {
        let mut case = Case::open("told")?;
        case.set("questions.toml", ROLES)?;
        case.set("scopes.toml", SCOPES)?;
        case.push(HEAD, &["#[derive(Serialize)]", "struct Row;"]);
        Ok(case)
    }

    /// Someone outside the staff opened the pull request.
    pub(crate) fn by_outsider(&self) -> Outcome {
        let outside = PrOutside {
            url: pull(URL),
            author: "grace".to_owned(),
        };
        self.desk.write_as("local_lead", outside)
    }

    /// What `co verdict` without a decision prints for `key`.
    pub(crate) fn before(&self, key: &str) -> Outcome<Option<String>> {
        self.before_by(key, &NoCallers)
    }

    /// The same where `callers` follows the change.
    pub(crate) fn before_by(
        &self,
        key: &str,
        callers: &dyn Callers,
    ) -> Outcome<Option<String>> {
        Ok(self.asked_by(key, callers)?.map(|asked| asked.said))
    }

    /// What `key` is asked before its verdict where `callers` follows the change.
    pub(crate) fn asked_by(
        &self,
        key: &str,
        callers: &dyn Callers,
    ) -> Outcome<Option<ToReview>> {
        let at = AskedAt {
            task_id: &self.desk.task,
            pr: &pull(URL),
            sha: &self.head,
            callers,
            linted: self.linted.as_ref(),
            kept: self.kept.as_ref(),
        };
        Ok(self.desk.co(key).ask_reviewer(&self.github, at, None)?)
    }

    /// What the approve of `key` with `findings` prints of `own`, once it is recorded.
    pub(crate) fn own(
        &self,
        key: &str,
        findings: &[Found<'_>],
        own: &[OwnEntry<'_>],
    ) -> Outcome<String> {
        let weighed = self.own_weighed(key, findings, own)?;
        if let Some(refused) = weighed.refused {
            return Err(format!("refused: {refused}").into());
        }
        Ok(weighed.said)
    }

    /// Why the approve with `findings` and the answers `own` is refused.
    pub(crate) fn own_refused(
        &self,
        key: &str,
        findings: &[Found<'_>],
        own: &[OwnEntry<'_>],
    ) -> Outcome<String> {
        let weighed = self.own_weighed(key, findings, own)?;
        Ok(weighed
            .refused
            .ok_or("the verdict went through")?
            .to_string())
    }

    /// What the verdict of `key` with `changes`, `findings` and the answers `own` says, once recorded.
    pub(crate) fn changes(
        &self,
        key: &str,
        findings: &[Found<'_>],
        own: &[OwnEntry<'_>],
    ) -> Outcome<String> {
        let weighed = self.doc_weighed(key, Doc::of("changes", findings), own, &[])?;
        if let Some(refused) = weighed.refused {
            return Err(format!("refused: {refused}").into());
        }
        Ok(weighed.said)
    }

    /// Why that verdict is refused.
    pub(crate) fn changes_refused(
        &self,
        key: &str,
        findings: &[Found<'_>],
        own: &[OwnEntry<'_>],
    ) -> Outcome<String> {
        let weighed = self.doc_weighed(key, Doc::of("changes", findings), own, &[])?;
        Ok(weighed
            .refused
            .ok_or("the verdict went through")?
            .to_string())
    }

    fn own_weighed(
        &self,
        key: &str,
        findings: &[Found<'_>],
        own: &[OwnEntry<'_>],
    ) -> Outcome<Weighed> {
        self.traces_weighed(key, findings, own, &[])
    }

    /// `doc` that leaves open each finding which `key` left open before; an approve says of those for now that they are fixed.
    fn after_its_own<'a>(&self, key: &str, doc: Doc<'a>) -> Outcome<Doc<'a>> {
        let task = self.desk.store().load(&self.desk.task)?;
        let role = match key {
            "peer" | "developer" => "developer",
            role => role,
        };
        let member = format!("local_{key}");
        let voice = match task.self_reviewer(&pull(URL)) == Some(member.as_str()) {
            true => Voice::work(&member),
            false => Voice::review(&member),
        };
        let prior = task.prior(&pull(URL), voice, &role.into());
        let open = prior.iter().flat_map(|one| {
            let findings = (1..).zip(&one.verdict.findings);
            findings.filter(|(number, _)| one.open.contains(number))
        });
        let judged: Vec<Judged> = open
            .map(|(finding, tags)| Judged {
                finding,
                fixed: doc.decision == "approve" && tags.mends() == Some(Mend::Now),
                ..OPEN
            })
            .collect();
        Ok(doc.after(&judged))
    }

    /// The approve of `key` with answers of both kinds, weighed.
    pub(crate) fn traces_weighed(
        &self,
        key: &str,
        findings: &[Found<'_>],
        own: &[OwnEntry<'_>],
        traces: &[TraceEntry],
    ) -> Outcome<Weighed> {
        self.doc_weighed(key, Doc::of("approve", findings), own, traces)
    }

    /// The review `doc` of `key` with answers of both kinds, weighed.
    fn doc_weighed(
        &self,
        key: &str,
        doc: Doc<'_>,
        own: &[OwnEntry<'_>],
        traces: &[TraceEntry],
    ) -> Outcome<Weighed> {
        let review = Own {
            doc: self.after_its_own(key, doc)?,
            own,
            traces,
        };
        let path = self.suite.root().join("review.json");
        std::fs::write(&path, serde_json::to_string(&review)?)?;
        self.weighed(key, &path, &[])
    }

    /// Where the record of the pull request at `URL` lies in its task's folder.
    pub(crate) fn record_path(&self) -> String {
        let pr = pull(URL);
        format!(
            "{}/answers/{}-{}.jsonl",
            self.desk.task,
            pr.repo.as_str().replace('/', "-"),
            pr.number
        )
    }

    /// The record of the pull request at `URL`.
    pub(crate) fn record(&self) -> Outcome<String> {
        Ok(self.desk.store().text_at(&self.record_path())?)
    }

    /// The lines of the record of `kind`.
    pub(crate) fn recorded(&self, kind: &str) -> Outcome<Vec<String>> {
        let record = self.record()?;
        let of_kind = record.lines().filter(|line| line.contains(kind));
        Ok(of_kind.map(str::to_owned).collect())
    }

    /// The settings file `name` holds `text`, in place of the example's.
    pub(crate) fn set(&self, name: &str, text: &str) -> Outcome {
        let file = self.suite.root().join("build").join(name);
        std::fs::remove_file(&file)?;
        std::fs::write(file, text)?;
        Ok(())
    }

    /// Its repository keeps the check `name` of this text and strength alone. Answers what it keeps.
    pub(crate) fn keeps(
        &self,
        name: &str,
        text: &str,
        strength: &str,
    ) -> Outcome<KeptRules> {
        let build = self.suite.root().join("build");
        let folder = build.join("intents").join(REPO);
        std::fs::create_dir_all(&folder)?;
        let head =
            "because https://github.com/o/r/pull/3\nsaid no at 0a1b2c3 src/net.rs:4\n";
        std::fs::write(folder.join(format!("{name}.txt")), format!("{head}{text}"))?;
        let strengths = format!("[\"{REPO}\"]\n{name} = \"{strength}\"\n");
        std::fs::write(build.join(KeptRules::FILE), strengths)?;
        Ok(KeptRules::of(&Build::at(&build))?)
    }

    /// The change at `head` adds `src/net.rs` with `lines`.
    pub(crate) fn push(&mut self, head: &str, lines: &[&str]) {
        self.head = commit_id(head);
        self.github.add(URL, head, &["src/net.rs"]);
        let added: String = lines.iter().map(|line| format!("+{line}\n")).collect();
        let patch = format!("@@ -0,0 +1,{} @@\n{added}", lines.len());
        self.github.patches.insert("src/net.rs".to_owned(), patch);
        let key = (REPO.to_owned(), "src/net.rs".to_owned(), head.to_owned());
        self.github.texts.insert(key, lines.join("\n"));
    }

    /// The change at `head` adds `count` files of one line.
    fn push_files(&mut self, head: &str, count: usize) {
        self.head = commit_id(head);
        let names: Vec<String> = (0..count).map(|n| format!("src/part{n}.rs")).collect();
        self.github.add(
            URL,
            head,
            &names.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        for name in names {
            let key = (REPO.to_owned(), name.clone(), head.to_owned());
            self.github.texts.insert(key, "struct Part;".to_owned());
            self.github
                .patches
                .insert(name, "@@ -0,0 +1,1 @@\n+struct Part;\n".to_owned());
        }
    }

    /// What `co pr link` prints for `key`, once `answers` are recorded.
    pub(crate) fn link(&self, key: &str, answers: Option<&[Entry]>) -> Outcome<String> {
        self.linked(key, answers, false)
    }

    /// The same, with the questions past the limit where `all`.
    pub(crate) fn linked(
        &self,
        key: &str,
        answers: Option<&[Entry]>,
        all: bool,
    ) -> Outcome<String> {
        Ok(self.author_told(key, answers, all)?.text)
    }

    /// All that it tells `key`.
    pub(crate) fn author_told(
        &self,
        key: &str,
        answers: Option<&[Entry]>,
        all: bool,
    ) -> Outcome<ToldAuthor> {
        let answers = answers
            .map(|answers| serde_json::to_string(&List { answers }))
            .transpose()?;
        let given: Option<GivenAnswers> = answers.map(|text| text.parse()).transpose()?;
        let at = AskedAt {
            task_id: &self.desk.task,
            pr: &pull(URL),
            sha: &self.head,
            callers: &NoCallers,
            linted: self.linted.as_ref(),
            kept: self.kept.as_ref(),
        };
        Ok(self.desk.co(key).ask_author(
            &self.github,
            at,
            self.desk.answering(given.as_ref()),
            all,
        )?)
    }

    /// An approve of `key` with `findings` and `answers`, weighed.
    pub(crate) fn weigh(
        &self,
        key: &str,
        findings: &[Found<'_>],
        answers: &[Entry],
    ) -> Outcome<Weighed> {
        let review = Review {
            doc: self.after_its_own(key, Doc::of("approve", findings))?,
            answers,
        };
        let path = self.suite.root().join("review.json");
        std::fs::write(&path, serde_json::to_string(&review)?)?;
        self.weighed(key, &path, &[])
    }

    /// The verdict of `review` weighed, and recorded where it judges an answer and nothing refuses it.
    pub(crate) fn weighed(
        &self,
        key: &str,
        review: &Path,
        checks: &[String],
    ) -> Outcome<Weighed> {
        self.weighed_typed(key, &Findings::load(review)?, checks)
    }

    /// The review `typed` of `key` weighed, and recorded where nothing is refused and something is judged.
    pub(crate) fn weighed_typed(
        &self,
        key: &str,
        typed: &Findings,
        checks: &[String],
    ) -> Outcome<Weighed> {
        let reads = Reads {
            github: &self.github,
            config: self.desk.config(),
            approvals: &NoReviews,
        };
        let live = Live::read(&reads, &pull(URL), Some(&self.head));
        let judgment = Judgment {
            task_id: &self.desk.task,
            subject: &self.nine,
            decision: None,
            sha: Some(&self.head),
            checks,
            note: "",
            on_behalf: None,
            name: "",
            text: None,
            live: live.as_ref(),
            typed: Some(typed),
            words: &[],
            judged: &[],
            kept: &[],
            answers: &[],
            clone: None,
            taken: None,
            rounds: &[],
            reading: &[],
            tasks: None,
        };
        let looks = || {
            self.looks.update(|looks| looks + 1);
            Looked {
                linted: self.linted.clone(),
                kept: self.kept.clone(),
            }
        };
        let weighed = self.desk.co(key).weigh(&self.github, &judgment, looks)?;
        let judges = !weighed.judged.is_empty() || !weighed.kept.is_empty();
        if weighed.refused.is_none() && judges {
            self.desk.co(key).verdict(&Judgment {
                judged: &weighed.judged,
                kept: &weighed.kept,
                ..judgment
            })?;
        }
        Ok(weighed)
    }

    /// Why the peer's approve with `answers` is refused; empty where it goes through.
    pub(crate) fn refused(&self, answers: &[Entry]) -> Outcome<String> {
        let weighed = self.weigh("peer", &[], answers)?;
        Ok(weighed
            .refused
            .map(|why| why.to_string())
            .unwrap_or_default())
    }
}

/// The lines of `text` that number a place.
pub(crate) fn places(text: &str) -> Vec<&str> {
    let numbered = |line: &&str| {
        line.split_once(". ")
            .is_some_and(|(n, _)| n.parse::<usize>().is_ok())
    };
    text.lines().filter(numbered).collect()
}

/// Breaks: let an approve through with an answer unjudged; judge without the questions' texts; ask at a later head for
/// what is judged already; keep an answer whose shown line is gone.
#[test]
fn an_approve_waits_for_the_answers_and_a_later_head_asks_for_what_is_new() -> Outcome {
    let mut case = Case::open("held")?;
    let first = "1. src/net.rs:2 `http.get(first);` (site-read): silent, refusing";
    let asked = case.link("developer", None)?;
    assert_eq!(places(&asked), [first], "{asked}");
    assert!(asked.contains("silent: It never answers?"), "{asked}");

    let waits = case.weigh("peer", &[], &[])?;
    let why = waits
        .refused
        .ok_or("an approve without answers")?
        .to_string();
    assert_eq!(places(&why), [first], "{why}");
    let rung = waits.rings.ok_or("nobody is rung")?;
    assert!(rung.contains("waits for its author's answers"), "{rung}");

    let done = case.link("developer", Some(&ANSWERS))?;
    assert_eq!(done, format!("each question on {URL} is answered.\n"));
    let why = case.refused(&[])?;
    assert!(
        why.contains("silent of calls: shown at src/net.rs:3 `within(LIMIT);`"),
        "{why}"
    );
    assert!(
        why.contains("refusing of calls: cannot: \"the caller sends nothing\""),
        "{why}"
    );
    assert!(why.contains("silent: It never answers?"), "{why}");
    let entry = serde_json::to_string(&HELD[0])?;
    assert!(
        why.contains(&format!("An entry of \"answers\": {entry}")),
        "{why}"
    );
    assert_eq!(case.refused(&HELD)?, "");
    assert_eq!(case.refused(&[])?, "", "the judgements stand");

    let second = "2. src/net.rs:4 `http.get(second);` (site-read): silent, refusing";
    case.push(&"b".repeat(40), TWO);
    assert_eq!(places(&case.refused(&[])?), [second]);
    assert_eq!(places(&case.link("developer", None)?), [second]);

    case.push(&"c".repeat(40), UNBOUND);
    let asked = case.link("developer", None)?;
    assert_eq!(
        places(&asked),
        [
            "1. src/net.rs:2 `http.get(first);` (site-read): silent",
            "2. src/net.rs:3 `http.get(second);` (site-read): silent, refusing"
        ]
    );
    Ok(())
}

/// Break: leave [`Company::unjudged`] out of what a round lacks, and a reviewer gives the approval at GitHub while the
/// author owes an answer.
///
/// [`Company::unjudged`]: co_review::company::Company
#[test]
fn an_answer_that_is_due_keeps_the_approval() -> Outcome {
    let mut case = Case::open("held")?;
    case.github = approvers::unapproved()?;
    case.push(HEAD, ONE);
    case.desk = case.desk.approved(URL)?;
    let why = case.desk.refuses_approval(&case.github, "team-lead")?;
    assert!(why.contains("wait for the author's answers"), "{why}");
    Ok(())
}

/// The author has the questions before a reviewer has the pull request, once a head. Breaks: hold back a request whose
/// questions are answered; record what is only looked at; ask at a later head for what is answered; let one pass that no
/// task links; or hold a repository back in which the caller has no task.
#[test]
fn a_pull_request_stays_a_draft_until_its_author_answered() -> Outcome {
    let mut case = Case::open("told")?;
    let stays = |case: &Case, key: &str| -> Outcome<String> {
        let pr = case.github.prs.get(URL).ok_or("the request")?;
        Ok(case
            .desk
            .co(key)
            .stays_draft(&case.github, pr, &NoCallers, case.lints())?
            .unwrap_or_default())
    };
    let first = "1. src/net.rs:2 `http.get(first);` (site-read): silent, refusing";
    for key in ["developer", "team-lead"] {
        let why = stays(&case, key)?;
        assert!(
            why.starts_with("its author answers these first.\n"),
            "{why}"
        );
        assert_eq!(places(&why), [first], "{why}");
    }
    assert_eq!(case.recorded("asked")?, [""; 0], "a look records nothing");
    case.link("developer", Some(&ANSWERS))?;
    assert_eq!(stays(&case, "developer")?, "");

    case.push(&"b".repeat(40), TWO);
    let second = "2. src/net.rs:4 `http.get(second);` (site-read): silent, refusing";
    assert_eq!(places(&stays(&case, "developer")?), [second]);

    let mut other = case.github.prs.get(URL).ok_or("the request")?.clone();
    other.reference = format!("https://github.com/{REPO}/pull/71").parse()?;
    let why = case.desk.co("developer").stays_draft(
        &case.github,
        &other,
        &NoCallers,
        case.lints(),
    )?;
    let why = why.ok_or("a request of no task is held back")?;
    assert!(why.starts_with("no open task links https://"), "{why}");

    let asked_in =
        |key: &str, repo: &str| case.desk.co(key).asked_in(repositories(&[repo]).first());
    let one = |id: &str| Some(AskedTask::One(id.to_owned()));
    assert_eq!(asked_in("developer", REPO)?, one(&case.desk.task));
    assert_eq!(asked_in("developer", "acme/elsewhere")?, None);
    assert_eq!(asked_in("nobody", REPO)?, None);
    let anywhere = |key: &str| case.desk.co(key).asked_in(None);
    assert_eq!(anywhere("developer")?, one(&case.desk.task));
    assert_eq!(anywhere("nobody")?, None);
    Ok(())
}

/// Of several tasks the one where the author took an open row in the repository is named, and none where that tells no
/// one. Breaks: name the first task; count a row that is done; or read where a taken row works from its files cell, which
/// may be edited after the take.
#[test]
fn the_task_of_a_new_pull_request_is_that_of_the_row_its_author_took() -> Outcome {
    let case = Case::open("told")?;
    let second = case.desk.fresh(&[])?;
    let here = &repositories(&[REPO])[0];
    let asked = |repo: Option<&Repo>| case.desk.co("developer").asked_in(repo);
    assert_eq!(asked(Some(here))?, Some(AskedTask::OneOf));
    assert_eq!(AskedTask::OneOf.to_string(), "<task>");
    let plan = |state: &str| {
        let row = format!(
            "| A. work | dry-developer (took; was free (developer)) | {REPO} | {state} |"
        );
        let text = format!(
            "| task | owner | files it owns | state |\n|---|---|---|---|\n{row}\n"
        );
        std::fs::write(case.desk.store().root().join(&second).join("plan.md"), text)
    };
    plan("open")?;
    let one = Some(AskedTask::One(second.clone()));
    assert_eq!(asked(Some(here))?, one);
    assert_eq!(asked(None)?, one);
    plan("done")?;
    assert_eq!(asked(Some(here))?, Some(AskedTask::OneOf));

    plan("open")?;
    let more = ReposAdded {
        repos: vec![SECOND_REPO.to_owned()],
    };
    case.desk.write_to(&second, "manager", more)?;
    let elsewhere = Taken {
        role: "developer".to_owned(),
        member: "local_developer".to_owned(),
        name: "dry-developer".to_owned(),
        row: "A".to_owned(),
        repos: vec![SECOND_REPO.to_owned()],
        word: None,
        leaves: None,
        said: TakeSaid::default(),
    };
    case.desk.write_to(&second, "developer", elsewhere)?;
    assert_eq!(asked(Some(here))?, Some(AskedTask::OneOf));
    Ok(())
}

/// A finding answers for its question at its own head alone, and a new answer takes the judgement of the old one away.
///
/// Breaks: carry a finding to a later head; keep a judgement under a new answer.
#[test]
fn a_judgement_ends_with_its_answer_and_a_finding_with_its_head() -> Outcome {
    let mut case = Case::open("held")?;
    case.link("developer", Some(&ANSWERS))?;
    let found = [
        Entry {
            finding: Some(1),
            ..SILENT
        },
        HELD[1],
    ];
    let dropped = Found {
        place: "src/net.rs:1",
        ..SMALL
    };
    let weighed = case.weigh("peer", &[dropped], &found)?;
    assert!(weighed.refused.is_none(), "{weighed:?}");
    case.push(&"b".repeat(40), ONE);
    let why = case.refused(&[])?;
    assert!(
        why.contains("silent of calls") && !why.contains("refusing of calls"),
        "{why}"
    );
    assert_eq!(case.refused(&HELD[..1])?, "");
    case.link("developer", Some(&ANSWERS[1..]))?;
    let why = case.refused(&[])?;
    assert!(
        why.contains("refusing of calls") && !why.contains("silent of calls"),
        "{why}"
    );
    Ok(())
}

/// Break: refuse in `told`, or ask in `off`.
#[test]
fn a_mode_that_tells_refuses_nothing_and_off_asks_nothing() -> Outcome {
    let told = Case::open("told")?;
    let weighed = told.weigh("peer", &[], &[])?;
    assert!(
        weighed.refused.is_none() && weighed.rings.is_none(),
        "{weighed:?}"
    );
    assert_eq!(places(&weighed.said).len(), 1, "{}", weighed.said);
    let off = Case::open("off")?;
    assert_eq!(off.link("developer", None)?, "");
    assert_eq!(off.weigh("peer", &[], &[])?.said, "");
    Ok(())
}

/// Break: record the judgements before the verdict.
#[test]
fn a_refused_verdict_leaves_no_judgement() -> Outcome {
    let case = Case::open("held")?;
    case.link("developer", Some(&ANSWERS))?;
    let review = Review {
        doc: Doc::of("approve", &[]),
        answers: &HELD,
    };
    let path = case.suite.root().join("review.json");
    std::fs::write(&path, serde_json::to_string(&review)?)?;
    let misnamed = [format!("{}none", Verdict::COVERS)];
    let refused = case
        .weighed("peer", &path, &misnamed)
        .err()
        .map(|e| e.to_string());
    assert!(refused.is_some_and(|why| why.contains("--checks")));
    assert!(case.refused(&[])?.contains("silent of calls"));
    assert_eq!(case.refused(&HELD)?, "");
    Ok(())
}

/// GitHub or the record that doesn't answer holds up nothing in `told`, and is an error in `held`.
///
/// Break: pass the error on in `told`.
#[test]
fn a_mode_that_tells_goes_on_where_nobody_answers() -> Outcome {
    for mode in ["told", "held"] {
        let mut case = Case::open(mode)?;
        case.github.files.clear();
        let linked = case.link("developer", None).map_err(|e| e.to_string());
        let answered = case.link("developer", Some(&ANSWERS));
        assert!(answered.is_err(), "answers are lost in silence");

        let mut case = Case::open(mode)?;
        case.link("developer", None)?;
        std::fs::write(case.desk.store().root().join(case.record_path()), "{\n")?;
        case.push(HEAD, ONE);
        let weighed = case.weigh("peer", &[], &[]).map_err(|e| e.to_string());
        if mode == "held" {
            assert!(
                linked.is_err() && weighed.is_err(),
                "{linked:?} {weighed:?}"
            );
            continue;
        }
        let weighed = weighed?;
        assert!(weighed.refused.is_none(), "{weighed:?}");
        for said in [linked?, weighed.said] {
            assert!(
                said.starts_with("no question about this change is asked"),
                "{said}"
            );
        }
    }
    Ok(())
}

/// The lines an older co wrote into the task's one file count for their pull request, and the first line written for it
/// brings them into its own file; the one file stays as it was.
///
/// Breaks: read a pull request's own file alone; write its first new line without the older ones; or read the one file where
/// the pull request has its own.
#[test]
fn lines_of_the_tasks_one_file_count_and_move_with_the_first_new_line() -> Outcome {
    let case = Case::open("held")?;
    case.link("developer", None)?;
    let root = case.desk.store().root().to_owned();
    let own = root.join(case.record_path());
    let older = std::fs::read_to_string(&own)?;
    let shared = root.join(&case.desk.task).join(TaskFile::Answers.name());
    std::fs::write(&shared, &older)?;
    std::fs::remove_file(&own)?;

    case.link("developer", Some(&ANSWERS))?;
    let record = case.record()?;
    assert!(
        record.starts_with(&older) && record.len() > older.len(),
        "{record}"
    );
    assert_eq!(
        record.matches(r#""kind": "asked""#).count(),
        1,
        "asked once at this head: {record}"
    );
    assert_eq!(std::fs::read_to_string(&shared)?, older);

    std::fs::write(&shared, "no line of ours\n")?;
    case.link("developer", None)?;
    Ok(())
}

/// Only the author answers, and only the one reviewer judges; every other approve waits for nothing.
///
/// Break: take an answer or a judgement from anybody.
#[test]
fn the_author_answers_and_one_reviewer_judges() -> Outcome {
    let case = Case::open("held")?;
    let refused =
        |done: Outcome<String>| done.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(refused(case.link("peer", Some(&ANSWERS))).contains("only the author"));
    assert!(case.weigh("team-lead", &[], &[])?.refused.is_none());
    case.link("developer", Some(&ANSWERS))?;
    let by_lead = case
        .weigh("team-lead", &[], &HELD)
        .err()
        .map(|e| e.to_string());
    assert!(by_lead.is_some_and(|why| why.contains("judges the author's answers")));
    Ok(())
}

/// Breaks: leave the answers to a role that the company lacks; or take them from a developer where only a reviewer's card
/// stands.
#[test]
fn a_company_without_developers_has_its_manager_judge() -> Outcome {
    let mut case = Case::open("held")?;
    case.link("developer", Some(&ANSWERS))?;
    let refused = |case: &Case, key: &str| {
        let given = case.weigh(key, &[], &HELD);
        given.err().map(|e| e.to_string()).unwrap_or_default()
    };
    for (role, judge) in [(None, "manager"), (Some(REVIEWER), "developer")] {
        let roles = [Some(MANAGER), Some(TEAM_LEAD), role];
        case.desk.has_roles(roles.into_iter().flatten());
        let why = refused(&case, "team-lead");
        let judges = format!("the {judge} judges the author's answers");
        assert!(why.contains(&judges), "{why}");
    }
    case.desk.has_roles([MANAGER, TEAM_LEAD]);
    assert_eq!(refused(&case, "manager"), "");
    Ok(())
}

/// Break: take the entry it names.
#[test]
fn an_entry_that_fits_no_question_is_refused_with_why() -> Outcome {
    let case = Case::open("held")?;
    let cases = [
        (
            Entry {
                place: Place::Several(&[1, 2]),
                ..ANSWERS[0]
            },
            "the places are 1 to 1",
        ),
        (
            Entry {
                place: Place::Several(&[]),
                ..ANSWERS[0]
            },
            "an entry names a place",
        ),
        (
            Entry {
                question: "empty",
                ..ANSWERS[0]
            },
            "is asked silent of calls, refusing of calls",
        ),
        (
            Entry {
                shown: Some("src/net.rs:9"),
                ..SILENT
            },
            "is no line with text",
        ),
        (
            Entry {
                shown: Some("src/net.rs"),
                ..SILENT
            },
            "one `file:line`",
        ),
        (
            Entry {
                shown: Some(" "),
                ..SILENT
            },
            "is blank",
        ),
        (SILENT, "an entry holds one of"),
        (HELD[0], "the reviewer judges"),
    ];
    for (entry, why) in cases {
        let said = case
            .link("developer", Some(&[entry]))
            .err()
            .map(|e| e.to_string());
        assert!(
            said.as_ref().is_some_and(|said| said.contains(why)),
            "{why}: {said:?}"
        );
    }
    let open = case.weigh("peer", &[], &HELD).err().map(|e| e.to_string());
    assert!(open.is_some_and(|why| why.contains("the author has not answered it")));
    case.link("developer", Some(&ANSWERS))?;
    let nothing = Entry {
        finding: Some(1),
        ..SILENT
    };
    let stray = case
        .weigh("peer", &[], &[nothing])
        .err()
        .map(|e| e.to_string());
    assert!(stray.is_some_and(|why| why.contains("this review has no finding 1")));
    Ok(())
}

/// One entry speaks for each call it names, and the record keeps the commit an answer led to.
///
/// Breaks: take the first place alone; drop the commit.
#[test]
fn one_entry_speaks_for_several_calls_and_names_its_commit() -> Outcome {
    let mut case = Case::open("held")?;
    case.push(HEAD, TWO);
    let asked = case.link("developer", None)?;
    assert!(
        asked.contains(r#"{"set":"calls","place":[1,2],"question":"silent","shown":""}"#),
        "{asked}"
    );
    let both = |entry: Entry| Entry {
        place: Place::Several(&[1, 2]),
        ..entry
    };
    let silent = Entry {
        mended: Some(HEAD),
        ..both(ANSWERS[0])
    };
    case.link("developer", Some(&[silent, both(ANSWERS[1])]))?;
    let record = case.record()?;
    assert_eq!(
        record.matches(&format!(r#""mended": "{HEAD}""#)).count(),
        2,
        "{record}"
    );
    assert_eq!(case.refused(&HELD.map(both))?, "");
    Ok(())
}

/// An answer names a commit of the request by its first digits, and the record holds all of them. Breaks: take one that
/// the request does not hold, or one of two.
#[test]
fn an_answer_names_its_commit_by_the_first_digits() -> Outcome {
    let mut case = Case::open("held")?;
    case.push(HEAD, TWO);
    case.link("developer", None)?;
    let named = |mended: &'static str| Entry {
        place: Place::Several(&[1, 2]),
        mended: Some(mended),
        ..ANSWERS[0]
    };
    let refused = |case: &Case, mended| {
        case.link("developer", Some(&[named(mended)]))
            .err()
            .map(|why| why.to_string())
    };
    let none = refused(&case, "0123456").ok_or("no commit begins so")?;
    assert!(
        none.contains("no commit of") && none.contains("begins with 0123456"),
        "{none}"
    );
    assert!(
        refused(&case, &HEAD[..6]).is_some_and(|why| why.contains("7 to 40 hex digits"))
    );
    let twin = format!("{}{}", &HEAD[..7], "0".repeat(33));
    case.github
        .older
        .insert(URL.to_owned(), vec![commit_id(&twin)]);
    assert!(
        refused(&case, &HEAD[..7]).is_some_and(|why| why.contains("several commits"))
    );

    case.github.older.clear();
    case.link("developer", Some(&[named(&HEAD[..7])]))?;
    let record = case.record()?;
    assert_eq!(
        record.matches(&format!(r#""mended": "{HEAD}""#)).count(),
        2,
        "{record}"
    );
    Ok(())
}

/// A merge of the approves alone waits for the judgement, at a head nobody was asked at too.
///
/// Breaks: read only heads the log holds; or don't ask where a check failed, which holds no merge by itself where no rule
/// requires it.
#[test]
fn a_merge_waits_for_a_call_nobody_judged() -> Outcome {
    let mut case = Case::open("held")?;
    case.github = merge::github();
    case.push(HEAD, ONE);
    case.desk = case.desk.approved(URL)?.later();
    let request = MergeRequest {
        pr: pull(URL),
        sha: case.head.clone(),
        unnamed: None,
        read: Some(LATER.parse()?),
        decision: None,
        reverts: None,
    };
    let stops = |case: &Case| -> Outcome<Vec<String>> {
        let mut co = case.desk.co("manager");
        let state = co.state(&case.github, &request.pr)?;
        let stops = co.stops(&case.github, &request, &state)?;
        Ok(stops.into_iter().map(|stop| stop.why).collect())
    };
    let stopped = stops(&case)?;
    assert!(
        matches!(&stopped[..], [why] if why.contains("wait for the author's answers")),
        "{stopped:?}"
    );
    let ci = case.github.ci.get_mut(URL).ok_or("PR 9's checks")?;
    let passed = ci.clone();
    ci.state = Some(RollupState::Failure);
    ci.failing = vec!["Index".to_owned()];
    ci.last_owed = Some(LATER.parse()?);
    let stopped = stops(&case)?;
    assert!(
        matches!(&stopped[..], [failed, why] if failed.contains("Index") && why.contains("wait for the author's answers")),
        "{stopped:?}"
    );
    case.github.ci.insert(URL.to_owned(), passed);
    case.link("developer", Some(&ANSWERS))?;
    assert_eq!(case.refused(&HELD)?, "");
    assert_eq!(stops(&case)?, Vec::<String>::new());
    Ok(())
}

/// Whoever looks at a row at the end knows how from the request on. Breaks: open a request with a row that nobody said how to
/// see live; ask it of a row that changes no program, or that ended; let one row's words stand for another, or replace them;
/// take the words of a member for another's row, or of a request that closed unmerged; write twice what is said again; or call
/// a request joint without a row of another member's, or filled before that member said theirs.
#[test]
fn a_pull_request_stays_a_draft_until_each_row_s_builder_said_how_to_see_it_live()
-> Outcome {
    let case = Case::open("told")?;
    std::fs::write(
        case.desk.path("plan.md"),
        "| task | owner | state |\n|---|---|---|\n\
         | Lock: one key | dry-developer (took; was free (developer)) | open |\n\
         | Door: it is red | dry-peer (took; was free (developer)) | open |\n\
         | Words: the price list [no build] | dry-developer | open |\n\
         | Roof: it is dry | dry-developer | done |\n",
    )?;
    let id = case.desk.id();
    let of_rows = |row: &str, beside: &[&str]| {
        let named = PrRow {
            url: pull(URL).into(),
            row: row.to_owned(),
            beside: beside.iter().map(|&row| row.to_owned()).collect(),
        };
        case.desk.write_as("local_developer", named)
    };
    let pr = case.github.prs.get(URL).ok_or("the request")?;
    let stays = || {
        case.desk
            .co("developer")
            .stays_draft(&case.github, pr, &NoCallers, case.lints())
    };
    let say = |key: &str, rows: &[&str], how: &str| -> Outcome {
        let words = LookWords {
            how: how.parse()?,
            shows: "one key".parse()?,
        };
        let rows: Vec<String> = rows.iter().map(|&row| row.to_owned()).collect();
        Ok(case.desk.co(key).say_look(id, &pull(URL), &rows, &words)?)
    };
    let task = || case.desk.store().load(&case.desk.task);
    let how = |row: &str| -> Outcome<Option<String>> {
        Ok(task()?.look_of(row).map(|look| look.how.clone()))
    };
    case.link("developer", Some(&ANSWERS))?;
    of_rows("Words", &["Roof"])?;
    assert_eq!(stays()?, None, "nothing of it is to be seen live");
    let joint = || case.desk.co("peer").joint(&pull(URL));
    let of_two = |filled| -> Outcome<Option<Joint>> {
        let own = format!("{}/Lock", case.desk.task).parse()?;
        Ok(Some(Joint { own, filled }))
    };
    assert_eq!(joint()?, None);

    of_rows("Lock", &["Door", "Words"])?;
    let why = stays()?.ok_or("it is open")?;
    let asked: Vec<&str> = why
        .lines()
        .filter_map(|line| line.split('`').next())
        .collect();
    assert_eq!(
        asked[1..],
        ["- Lock, dry-developer's: ", "- Door, dry-peer's: "],
        "{why}"
    );
    assert!(say("developer", &[], "shop lock").is_err(), "which row?");
    assert!(
        say("peer", &["Lock"], "shop lock").is_err(),
        "another's row"
    );
    assert!(
        say("developer", &["Roof"], "shop roof").is_err(),
        "no row of it"
    );

    say("developer", &["Lock"], "shop lock")?;
    let left = case.desk.co("developer").asks_looks(id, &pull(URL))?;
    assert!(
        left.contains("- Door") && !left.contains("- Lock"),
        "{left}"
    );
    assert_eq!(joint()?, of_two(false)?);
    say("peer", &["Door"], "the door")?;
    assert_eq!(stays()?, None);
    assert_eq!(joint()?, of_two(true)?);
    let events = task()?.events.len();
    say("peer", &["Door"], "the door")?;
    assert_eq!(task()?.events.len(), events, "said twice, written once");
    assert_eq!(how("Lock")?.as_deref(), Some("shop lock"));
    assert_eq!(how("Door")?.as_deref(), Some("the door"));

    let closed = PrSettled {
        url: pull(URL).into(),
        state: PrState::Closed,
    };
    case.desk.write_as("local_developer", closed)?;
    assert_eq!(how("Lock")?, None);
    Ok(())
}

/// Break: keep a design a draft until somebody says how to see its row live.
#[test]
fn nobody_is_asked_how_a_design_is_seen_live() -> Outcome {
    let case = Case::open("told")?;
    std::fs::write(
        case.desk.path("plan.md"),
        "| task | owner | state |\n|---|---|---|\n\
         | Lock: one key | dry-developer (took; was free (developer)) | open |\n",
    )?;
    case.link("developer", Some(&ANSWERS))?;
    let of_row = PrRow {
        url: pull(URL).into(),
        row: "Lock".to_owned(),
        beside: Vec::new(),
    };
    case.desk.write_as("local_developer", of_row)?;
    let pr = case.github.prs.get(URL).ok_or("the request")?;
    let stays = || {
        case.desk
            .co("developer")
            .stays_draft(&case.github, pr, &NoCallers, case.lints())
    };
    assert!(stays()?.is_some(), "its work is there");
    let seat = PrTagged {
        url: pull(URL).into(),
        importance: "design:architect".to_owned(),
        groups: vec![vec!["architect".to_owned()]],
        holds: ScopePlaces::default(),
        without: Vec::new(),
    };
    case.desk.write_as("local_developer", seat)?;
    assert_eq!(stays()?, None);
    Ok(())
}

/// Whoever links a request from outside the staff reviews it like any other. Break: go by who linked it.
#[test]
fn a_reviewer_that_linked_a_request_from_outside_is_asked_its_questions() -> Outcome {
    let case = Case::by_role()?;
    let own = case.before("developer")?.ok_or("nothing for the author")?;
    assert!(own.starts_with("You wrote "), "{own}");

    case.by_outsider()?;

    let asked = case.before("developer")?.ok_or("asked nothing")?;
    assert!(asked.starts_with("Before your verdict."), "{asked}");
    Ok(())
}

/// Breaks: ask the author from outside by `co pr link`, or hold its request back as a draft; let the approve or the merge
/// wait for its answers; or record an answer or a judgement of one.
#[test]
fn a_change_from_outside_the_staff_waits_for_no_answer() -> Outcome {
    let mut case = Case::open("held")?;
    case.github = merge::github();
    case.push(HEAD, ONE);
    case.desk = case.desk.approved(URL)?.later();
    case.by_outsider()?;

    assert_eq!(case.link("developer", None)?, "");
    let pr = case.github.prs.get(URL).ok_or("the request")?;
    assert_eq!(
        case.desk.co("developer").stays_draft(
            &case.github,
            pr,
            &NoCallers,
            case.lints(),
        )?,
        None
    );
    let answered = case
        .link("developer", Some(&ANSWERS))
        .expect_err("an answer");
    assert!(
        answered.to_string().contains("no answer is recorded"),
        "{answered}"
    );

    let weighed = case.weigh("peer", &[], &[])?;
    assert!(
        weighed.refused.is_none() && weighed.rings.is_none(),
        "{weighed:?}"
    );
    let judged = case.weigh("peer", &[], &HELD).expect_err("a judgement");
    assert!(
        judged.to_string().contains("gave none to judge"),
        "{judged}"
    );

    let request = MergeRequest {
        pr: pull(URL),
        sha: case.head.clone(),
        unnamed: None,
        read: Some(LATER.parse()?),
        decision: None,
        reverts: None,
    };
    let mut co = case.desk.co("manager");
    let state = co.state(&case.github, &request.pr)?;
    let stops = co.stops(&case.github, &request, &state)?;
    assert!(stops.is_empty(), "{stops:?}");
    Ok(())
}

/// Breaks: leave the calls out for the reviewer that judges a member's answers, by `co verdict` or by `co pr diff`; put
/// them to another reviewer, or where a member wrote the change; go by the new path alone of a renamed file; read the list
/// of files a second time; or tell one reviewer alone of a list that GitHub cuts.
#[test]
fn the_calls_of_a_change_from_outside_stand_before_the_auditor() -> Outcome {
    let mut case = Case::open("held")?;
    case.set("questions.toml", ROLES)?;
    case.set("scopes.toml", SCOPES)?;
    case.desk = case.desk.audited("guard/**")?;
    // The change takes the file out of the auditor's folder.
    let moved = ("src/net.rs".to_owned(), "guard/net.rs".to_owned());
    case.github.renamed.extend([moved]);
    let point = "- src/net.rs:2 `http.get(first);` (site-read): silent, refusing\n";
    let read = |case: &Case, key: &str| -> Outcome<String> {
        let pr = case.github.prs.get(URL).ok_or("the request")?;
        let put = case
            .desk
            .co(key)
            .ask_reader(&case.github, pr, &NoCallers, None)?;
        Ok(put.unwrap_or_default())
    };
    let before = |case: &Case, key: &str| -> Outcome<String> {
        Ok(case.before(key)?.unwrap_or_default())
    };

    for said in [
        before(&case, "security-auditor")?,
        read(&case, "security-auditor")?,
    ] {
        assert!(
            said.contains("- blank: ") && !said.contains(point),
            "a member's change: {said}"
        );
    }
    case.by_outsider()?;
    case.push(&"b".repeat(40), ONE);
    let reads = || case.github.file_reads.load(Ordering::Relaxed);
    let earlier = reads();
    before(&case, "security-auditor")?;
    assert_eq!(reads() - earlier, 1, "the list of files is read once");
    for said in [
        before(&case, "security-auditor")?,
        read(&case, "security-auditor")?,
    ] {
        assert!(
            said.starts_with("This change calls other services"),
            "{said}"
        );
        assert!(said.contains("silent: It never answers?\n"), "{said}");
        assert!(said.contains(point) && said.contains("- blank: "), "{said}");
    }
    for said in [before(&case, "peer")?, read(&case, "peer")?] {
        assert!(
            said.contains("- past: ") && !said.contains(point),
            "another reviewer: {said}"
        );
    }

    case.push_files(&"c".repeat(40), PR_FILES);
    for key in ["security-auditor", "peer"] {
        let said = before(&case, key)?;
        assert!(
            said.starts_with("not read for the questions: the files past the end"),
            "{said}"
        );
    }
    Ok(())
}

/// Breaks: end the approve, or the merge, with the error of the sets; let either through without the calls' answers.
#[test]
fn sets_that_do_not_read_are_told_of_and_the_calls_still_hold() -> Outcome {
    let mut case = Case::with_sets("held")?;
    case.github = merge::github();
    case.push(HEAD, ONE);
    case.desk = case.desk.approved(URL)?.later();
    case.link("developer", None)?;
    case.set("scopes.toml", "no scope")?;
    let request = MergeRequest {
        pr: pull(URL),
        sha: case.head.clone(),
        unnamed: None,
        read: Some(LATER.parse()?),
        decision: None,
        reverts: None,
    };
    let mut co = case.desk.co("manager");
    let state = co.state(&case.github, &request.pr)?;
    let stops = co.stops(&case.github, &request, &state)?;
    assert!(
        matches!(&stops[..], [stop] if stop.why.contains("wait for the author's answers")),
        "{stops:?}"
    );
    assert!(case.refused(&[])?.starts_with("approve refused"));

    case.set("scopes.toml", SCOPES)?;
    case.link("developer", Some(&ANSWERS))?;
    case.set("scopes.toml", "no scope")?;
    let weighed = case.weigh("peer", &[], &HELD)?;
    assert!(weighed.refused.is_none(), "{weighed:?}");
    assert!(
        weighed.said.starts_with("no set of questions is read: "),
        "{weighed:?}"
    );
    Ok(())
}

/// Break: let the approve through in silence.
#[test]
fn an_approve_names_the_questions_about_calls_past_the_limit() -> Outcome {
    let mut case = Case::with_sets("held")?;
    case.set("questions.toml", &SETS.replace("small = 3", "small = 1"))?;
    case.push(HEAD, ONE);
    case.link("developer", Some(&ANSWERS[..1]))?;
    let weighed = case.weigh("peer", &[], &HELD[..1])?;
    assert!(weighed.refused.is_none(), "{weighed:?}");
    let named = "approved without 1 question(s) about calls past the limit: refusing\n";
    assert_eq!(weighed.said, named);
    Ok(())
}

/// Break: drop a file without a patch in silence.
#[test]
fn a_file_github_gives_no_patch_of_is_named() -> Outcome {
    let mut case = Case::open("told")?;
    case.github.patches.clear();
    let said = case.weigh("peer", &[], &[])?.said;
    assert_eq!(
        said,
        "not read for the questions: src/net.rs, GitHub gives no patch\n"
    );
    Ok(())
}

/// Breaks: name the file as unread where the repository's copy holds its patch, or take the copy's word on another head.
#[test]
fn a_patch_that_github_leaves_out_comes_from_the_copy() -> Outcome {
    let with_patches = Case::open("told")?.link("developer", None)?;
    let mut case = Case::open("told")?;
    let patch = case.github.patches.remove("src/net.rs");
    let file = FileDiff {
        filename: "src/net.rs".to_owned(),
        status: "added".to_owned(),
        previous_filename: None,
        blob: None,
        changes: 4,
        patch,
    };
    let compare = Compare {
        files: vec![file],
        merge_base: BASE_TIP.to_owned(),
    };
    let base = commit_id(BASE_TIP).to_string();
    let ends = (base, case.head.to_string());
    case.github.compares.insert(ends, compare);
    assert_eq!(case.link("developer", None)?, with_patches);
    Ok(())
}

/// Breaks: take a compare that lacks more patches in place of the list; or ask for one because of a file that
/// only moved, or of a picture.
#[test]
fn the_copy_only_fills_what_the_list_lacks() -> Outcome {
    let mut case = Case::open("told")?;
    let whole = case.link("developer", None)?;
    let github = &mut case.github;
    github.add(URL, HEAD, &["src/net.rs", "src/moved.rs", "sign.png"]);
    let old = "src/old.rs".to_owned();
    github.renamed.insert("src/moved.rs".to_owned(), old);
    github.take_calls();
    assert_eq!(case.link("developer", None)?, whole);
    assert!(!case.github.take_calls().contains_key("compare"));

    let github = &mut case.github;
    github.add(URL, HEAD, &["src/net.rs", "src/far.rs"]);
    let bare = ["src/net.rs", "src/far.rs"].map(|name| FileDiff {
        filename: name.to_owned(),
        status: "modified".to_owned(),
        previous_filename: None,
        blob: None,
        changes: 0,
        patch: None,
    });
    let compare = Compare {
        files: bare.into(),
        merge_base: BASE_TIP.to_owned(),
    };
    let ends = (commit_id(BASE_TIP).to_string(), case.head.to_string());
    case.github.compares.insert(ends, compare);
    let said = case.weigh("peer", &[], &[])?.said;
    assert!(said.contains("src/net.rs:2 `http.get(first);`"), "{said}");
    Ok(())
}

/// Breaks: ask about a call that a formatter only broke anew; or pass over a call whose code changed.
#[test]
fn a_file_that_is_only_laid_out_anew_is_asked_nothing() -> Outcome {
    // Each is the line before, those after, and whether the code is the same.
    let changes: &[(&str, &[&str], bool)] = &[
        (
            "http.get(first, second);",
            &["http.get(", "    first,", "    second,", ");"],
            true,
        ),
        ("http.get(first);", &["http", "    .get(first);"], true),
        ("http.get(first)", &["http.get(", "    first,", ")"], true),
        ("http.get([1, 2]);", &["http.get([", "  1, 2,", "]);"], true),
        ("http.get((1, 2));", &["http.get((", "  1, 2,", "));"], true),
        ("http.get(first);", &["http.get(second);"], false),
        ("http.get(first);", &["http.get(first, second);"], false),
        // A group is no tuple of one.
        ("http.get((first));", &["http.get((first,));"], false),
        ("http.get(\"a b\");", &["http.get(\"a  b\");"], false),
        (
            "http.get(r#\"a \" b\"#);",
            &["http.get(r#\"a \"  b\"#);"],
            false,
        ),
        ("http.get('\"', a );", &["http.get('\"', a);"], true),
        ("http.get(' ');", &["http.get('\u{a0}');"], false),
        (
            "http.get('\\n',' ', a );",
            &["http.get('\\n', ' ', a);"],
            true,
        ),
        ("http.get::<'a, 'b>(c );", &["http.get::<'a, 'b>(c);"], true),
        (
            "http.get('\\\"', \"a b\");",
            &["http.get('\\\"', \"a  b\");"],
            false,
        ),
        ("http.get(a & &b);", &["http.get(a && b);"], false),
        ("http.get(a as u8);", &["http.get(asu8);"], false),
        // The braces of a lone expression mean nothing, and those of a statement do.
        (
            "go(|a| http.get(a));",
            &["go(|a| {", "    http.get(a)", "});"],
            true,
        ),
        (
            "go(|a| -http.get(a));",
            &["go(|a| {", "    -http.get(a)", "});"],
            true,
        ),
        (
            "go(|a| http.get(a));",
            &["go(|a| {", "    http.get(a);", "});"],
            false,
        ),
        (
            "go(|a| b + http.get(a).c());",
            &["go(|a| { b + http.get(a) }.c());"],
            false,
        ),
        (
            "A => http.get(a), B => 1,",
            &["A => {", "  http.get(a)", "}", "B => 1,"],
            true,
        ),
        (
            "A => http.get(a), B => 1,",
            &["A => {", "  http.get(a);", "}", "B => 1,"],
            false,
        ),
        ("loop { http.get(a) }", &["loop http.get(a)"], false),
        // A comment ends with its line.
        ("http.get(a); // b", &["http.get(a);", "// b"], true),
        ("// a", &["//", "http.get(a);"], false),
        ("// a http.get(b);", &["// a", "http.get(b);"], false),
    ];
    for (before, after, same) in changes {
        let mut case = Case::open("told")?;
        case.push(HEAD, after);
        let added: String = after.iter().map(|line| format!("+{line}\n")).collect();
        let patch = format!("@@ -1 +1,{} @@\n-{before}\n{added}", after.len());
        case.github.patches.insert("src/net.rs".to_owned(), patch);
        let asked = case.link("developer", None)?;
        assert_eq!(!asked.contains("http.get("), *same, "{before}: {asked}");
    }
    Ok(())
}

/// A hunk may begin inside a text or a comment of several lines, which the file alone tells. Breaks: read each hunk as code
/// from its first line, and a line break behind `--` in SQL, which decides whether the next line runs, is asked nothing; or
/// go on so where the sides of an earlier hunk end within different things.
#[test]
fn a_hunk_begins_in_what_the_file_says() -> Outcome {
    // Each is the head, the hunk's lines, where it begins, and whether the code is the same.
    let text = "@@ -2 +2,2 @@\n--- open http.get(a)\n+-- open\n+http.get(a)\n";
    let later = "@@ -4 +4,2 @@\n-http.get(a, b);\n+http.get(a,\n+    b);\n";
    let opens = "@@ -1 +1 @@\n-let a = 1;\n+let a = r#\"\n";
    let cases: &[(&str, String, bool)] = &[
        (
            "let a = \"\n-- open\nhttp.get(a)\n\";",
            text.to_owned(),
            false,
        ),
        (
            "let a = r#\"\n-- open\nhttp.get(a)\n\"#;",
            text.to_owned(),
            false,
        ),
        ("/* a\n-- open\nhttp.get(a)\n*/", text.to_owned(), false),
        (
            "/* \" */ let c = 'c';\nlet a = \"\n\";\nhttp.get(a,\n    b);",
            later.to_owned(),
            true,
        ),
        (
            "let a = '\\\"';\n// \"\n;\nhttp.get(a,\n    b);",
            later.to_owned(),
            true,
        ),
        (
            "let a = r#\"\n\"\n\"#;\nhttp.get(a,\n    b);",
            later.to_owned(),
            true,
        ),
        (
            "let a = r#\"\n\"#;\n;\nhttp.get(a,\n    b);",
            format!("{opens}{later}"),
            false,
        ),
    ];
    for (head, patch, same) in cases {
        let mut case = Case::open("told")?;
        case.push(HEAD, &head.lines().collect::<Vec<_>>());
        let patches = &mut case.github.patches;
        patches.insert("src/net.rs".to_owned(), patch.clone());
        let asked = case.link("developer", None)?;
        assert_eq!(!asked.contains("http.get("), *same, "{head}: {asked}");
    }
    Ok(())
}

/// Break: take the layout of a language for nothing where it means something.
#[test]
fn the_layout_of_another_language_is_code() -> Outcome {
    let mut case = Case::open("told")?;
    let settings = SETTINGS.replace("MODE", "told");
    case.set("outside.toml", &settings.replace("\".rs\"", "\".py\""))?;
    case.github.add(URL, HEAD, &["src/net.py"]);
    let patch = "@@ -1 +1,2 @@\n-http.get(first);\n+http.get(\n+    first);\n";
    let file = "src/net.py".to_owned();
    case.github.patches.insert(file.clone(), patch.to_owned());
    let key = (REPO.to_owned(), file, HEAD.to_owned());
    let text = "http.get(\n    first);".to_owned();
    case.github.texts.insert(key, text);
    let asked = case.link("developer", None)?;
    assert!(asked.contains("src/net.py:1 `http.get(`"), "{asked}");
    Ok(())
}

/// Breaks: count each place in place of each question, or drop the limit from the record; print the later questions
/// without `all`; leave a set out of the change it fits.
#[test]
fn a_change_is_asked_a_few_questions_at_one_time_and_told_of_the_rest() -> Outcome {
    let mut case = Case::with_sets("told")?;
    let lines = [
        "http.get(first);",
        "http.get(second);",
        "#[derive(Serialize)]",
        "struct Row;",
    ];
    case.push(HEAD, &lines);
    let asked = case.link("developer", None)?;
    let expected = [
        "1. src/net.rs:1 `http.get(first);` (site-read): silent, refusing",
        "2. src/net.rs:2 `http.get(second);` (site-read): silent, refusing",
        "3. the change (stored-shape: src/net.rs:3): old-reader",
    ];
    assert_eq!(places(&asked), expected, "{asked}");
    assert!(
        asked.contains("Show each.")
            && asked.contains("old-reader: Who reads the old shape?"),
        "{asked}"
    );
    let rest = format!(
        "2 more not asked: old-rows, simpler. `co pr link {} {URL} --all` prints them.\n",
        case.desk.task
    );
    assert!(asked.ends_with(&rest), "{asked}");
    let first = Entry {
        place: Place::One(3),
        set: "stored",
        question: "old-reader",
        cannot: Some("nobody reads it yet"),
        ..SILENT
    };
    let answered = case.link("developer", Some(&[first]))?;
    assert_eq!(
        places(&answered),
        expected[..2],
        "an answer brings no further question"
    );
    assert!(answered.ends_with(&rest), "{answered}");
    let all = case.linked("developer", None, true)?;
    let expected = [
        "3. the change (stored-shape: src/net.rs:3): old-rows",
        "4. the change: simpler",
    ];
    assert_eq!(places(&all).split_off(2), expected, "{all}");
    assert!(!all.contains("not asked"), "{all}");
    Ok(())
}

/// Breaks: let an approve wait for a set's answer; keep an answer at a head with a new line in the set's scope, or end
/// it at one without; count only added lines as new; record a line at each head that has it.
#[test]
fn an_answer_about_the_whole_change_holds_until_a_new_line_is_in_its_scope() -> Outcome {
    let mut case = Case::with_sets("held")?;
    let stored = Entry {
        set: "stored",
        question: "old-reader",
        cannot: Some("nobody reads it yet"),
        ..SILENT
    };
    let one = ["#[derive(Serialize)]", "struct Row;"];
    case.push(HEAD, &one);
    let left = case.link("developer", Some(&[stored]))?;
    assert_eq!(
        places(&left),
        [
            "1. the change (stored-shape: src/net.rs:1): old-rows",
            "2. the change: simpler"
        ]
    );
    assert_eq!(case.refused(&[])?, "", "no approve waits for a set");

    case.push(
        &"c".repeat(40),
        &["// A row.", "#[derive(Serialize)]", "struct Row;"],
    );
    let same = case.link("developer", None)?;
    assert_eq!(
        places(&same),
        [
            "1. the change (stored-shape: 1 line(s), none new): old-rows",
            "2. the change: simpler"
        ]
    );
    let record = case.record()?;
    assert_eq!(
        record.matches("#[derive(Serialize)]").count(),
        1,
        "a line stands once in the record, however many heads have it"
    );

    case.push(
        &"d".repeat(40),
        &[
            "#[derive(Serialize)]",
            "struct Row;",
            "#[derive(Clone, Serialize)]",
            "struct Two;",
        ],
    );
    let again = case.link("developer", None)?;
    let expected =
        "1. the change (stored-shape: src/net.rs:3 and 1 more): old-reader, old-rows";
    assert_eq!(places(&again), [expected, "2. the change: simpler"]);

    let both = ["#[derive(Serialize)]", "struct Row;"];
    case.link("developer", Some(&[stored]))?;
    case.push(&"e".repeat(40), &both);
    let patch = case
        .github
        .patches
        .get_mut("src/net.rs")
        .expect("the patch");
    patch.push_str("-#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, Serialize)]\n-struct Gone;\n");
    let gone = case.link("developer", None)?;
    let expected = "1. the change (stored-shape: src/net.rs without `#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash,…` and 1 more): \
                    old-reader, old-rows";
    assert_eq!(places(&gone), [expected, "2. the change: simpler"]);
    Ok(())
}

/// Break: refuse the author, and it asks once more with the link command.
#[test]
fn an_author_reads_its_own_questions_before_a_verdict() -> Outcome {
    let case = Case::by_role()?;
    let (_, sets) = SETS.split_once("[[set]]").ok_or("no set")?;
    case.set("questions.toml", &format!("{ROLES}[[set]]{sets}"))?;
    let linked = case.link("developer", None)?;
    assert!(linked.contains("simpler"), "{linked}");
    assert_eq!(case.before("developer")?, Some(linked));
    Ok(())
}

/// Breaks: put a role's questions to the author, or another role's to a reviewer; print more than the limit; record a
/// second time what one reviewer was asked at one head.
#[test]
fn a_reviewer_reads_the_questions_of_its_role_before_its_verdict() -> Outcome {
    let mut case = Case::by_role()?;
    assert_eq!(
        case.link("developer", None)?,
        "",
        "the author is asked none of them"
    );
    let asked = case.before("peer")?.ok_or("asked nothing")?;
    let two = "Before your verdict.\n- reads (stored-shape: src/net.rs:1): Who reads it?\n- case (stored-shape: \
               src/net.rs:1): Which input is untried?\nAnswer in the findings file";
    assert!(asked.starts_with(two), "{asked}");
    assert!(asked.ends_with("No verdict is recorded yet.\n"), "{asked}");
    let auditor = case.before("security-auditor")?.ok_or("asked nothing")?;
    assert!(
        auditor.contains("\n- blank: The guard is empty?\n"),
        "{auditor}"
    );
    assert!(!auditor.contains("reads"), "{auditor}");
    let own = case.before("developer")?.ok_or("asked nothing")?;
    assert_eq!(
        own,
        format!("You wrote {URL}, and nothing is asked of you.\n")
    );

    assert_eq!(case.before("peer")?, Some(asked));
    assert_eq!(
        case.recorded("review-asked")?.len(),
        2,
        "once for each reviewer"
    );
    case.push(
        &"c".repeat(40),
        &["#[derive(Clone, Serialize)]", "struct Row;"],
    );
    case.before("peer")?;
    assert_eq!(case.recorded("review-asked")?.len(), 3, "and at each head");

    let none = Case::with_sets("told")?;
    assert_eq!(none.before("peer")?, None, "no set is for a reviewer");
    Ok(())
}

/// The architect of a request reads that the daemon asks one question, or how to ask it about a stranger's code, and the
/// answer where one came. Breaks: tell another role; name the command where the daemon asks, and it is paid for twice; hide
/// a try without an answer; or take the answer about the shape in words for one about the code, or the other way round; take that about
/// another request's code for one about this, or say nothing of it; tell this one's twice; ask again for a second row of
/// the request; or tell the answers in words of the first row alone.
#[test]
fn an_architect_asks_one_question_before_it_reads_the_code() -> Outcome {
    let case = Case::by_role()?;
    std::fs::write(
        case.desk.path("plan.md"),
        "| row | owner | what | why | gives | state |\n|---|---|---|---|---|---|\n\
         | Net: mend it | dry-developer | It holds. | It is torn. | More fish. | open |\n\
         | Rope: splice it | dry-developer | It is long. | It is short. | A deeper net. | open |\n",
    )?;
    case.link("developer", None)?;
    let is_for = |url: &str, row: &str, beside: &[&str]| -> Outcome {
        let named = PrRow {
            url: pull(url).into(),
            row: row.to_owned(),
            beside: beside.iter().map(|&row| row.to_owned()).collect(),
        };
        case.desk.write_as("developer", named)
    };
    is_for(URL, "Net", &[])?;
    let read = |key: &str| -> Outcome<String> {
        let pr = case.github.prs.get(URL).ok_or("the request")?;
        let co = case.desk.co(key);
        let put = co.ask_reader(&case.github, pr, &NoCallers, None)?;
        Ok(put.unwrap_or_default())
    };
    let answers = |row: &str, pr: Option<&str>, object: &str| -> Outcome {
        let asked = ShapeAsked {
            row: row.to_owned(),
            pr: pr.map(|pr| pull(pr).into()),
            head: None,
            answer: Some(format!("Another main object: {object}")),
            failed: None,
            seconds: 90,
        };
        case.desk.write_as("developer", asked)
    };
    let ask = "is asked one question about it: ";
    let told = read("architect")?;
    assert!(
        told.contains(ask) && !told.contains("co shape ask"),
        "{told}"
    );
    assert!(!read("peer")?.contains(ask), "a developer");

    answers("Net", None, "the line")?;
    let told = read("architect")?;
    assert!(
        told.contains(":** the line\n") && told.contains(ask),
        "{told}"
    );
    let earlier = pr!(3);
    is_for(earlier, "Net", &[])?;
    answers("Net", Some(earlier), "the net")?;
    is_for(URL, "Net", &["Rope"])?;
    answers("Rope", None, "the knot")?;
    let told = read("architect")?;
    let named = format!("The code of another request, {earlier}, had this answer:\n");
    assert!(
        [
            ":** the line\n",
            ":** the knot\n",
            &named,
            ":** the net\n",
            ask
        ]
        .iter()
        .all(|said| told.contains(said)),
        "{told}"
    );
    let none = ShapeAsked {
        row: "Net".to_owned(),
        pr: Some(pull(URL).into()),
        head: None,
        answer: None,
        failed: Some("no money left".to_owned()),
        seconds: 36,
    };
    case.desk.write_as("developer", none)?;
    let told = read("architect")?;
    assert!(told.contains("came in 36 s: no money left"), "{told}");

    answers("Rope", Some(URL), "the mast")?;
    let told = read("architect")?;
    assert!(
        told.matches(":** the mast\n").count() == 1 && !told.contains("co shape ask"),
        "{told}"
    );
    Ok(())
}

/// Who reads the change is put what its verdict will answer, so the verdict goes through at the first try. Breaks: put them
/// without a record, and the verdict may ask others; put them to the author, at a merged request, or again once they are answered.
#[test]
fn a_reader_of_the_change_is_put_what_its_verdict_answers() -> Outcome {
    let mut case = Case::by_role()?;
    case.link("developer", None)?;
    let read = |case: &Case, key: &str| -> Outcome<Option<String>> {
        let pr = case.github.prs.get(URL).ok_or("the request")?;
        Ok(case
            .desk
            .co(key)
            .ask_reader(&case.github, pr, &NoCallers, None)?)
    };
    let put = read(&case, "peer")?.ok_or("asked nothing")?;
    let before = case.before("peer")?.ok_or("asked nothing")?;
    assert_eq!(format!("{put}No verdict is recorded yet.\n"), before);
    assert_eq!(
        case.recorded("review-asked")?.len(),
        1,
        "both are one asking"
    );
    assert_eq!(read(&case, "developer")?, None, "its author");
    assert_eq!(read(&case, "nobody")?, None, "who has no role there");

    let found = Found {
        place: "src/net.rs:1",
        ..SMALL
    };
    let case_answer = OwnEntry {
        question: "case",
        finding: None,
        ..READS
    };
    case.own("peer", &[found], &[READS, case_answer])?;
    assert_eq!(read(&case, "peer")?, None, "each is answered");

    case.push(
        &"c".repeat(40),
        &["#[derive(Clone, Serialize)]", "struct Row;"],
    );
    let pr = case.github.prs.get_mut(URL).ok_or("the request")?;
    pr.state = PrState::Merged;
    assert_eq!(read(&case, "peer")?, None, "it is merged");
    Ok(())
}

/// Break: refuse by the first reason alone, and the reviewer sends its verdict once for each.
#[test]
fn a_refusal_names_the_author_s_answers_and_the_reviewer_s_own_questions() -> Outcome {
    let case = Case::open("held")?;
    case.set("questions.toml", ROLES)?;
    case.set("scopes.toml", SCOPES)?;
    case.link("developer", Some(&ANSWERS))?;
    let refused = case.refused(&[])?;
    assert!(refused.contains("silent of calls"), "{refused}");
    assert!(refused.contains("of your role have no answer"), "{refused}");
    Ok(())
}

/// Breaks: record a verdict with one question open; lose the answers of a refused verdict; keep an answer whose line or
/// finding is not there; ask again what is answered at the same head, or at an earlier head of the same request; ask a
/// role that has no questions.
#[test]
fn a_verdict_waits_for_its_reviewer_s_own_answers() -> Outcome {
    let mut case = Case::by_role()?;
    let refused = case.own_refused("peer", &[], &[])?;
    assert!(
        refused.starts_with(
            "no verdict is recorded: 2 question(s) of your role have no answer."
        ),
        "{refused}"
    );
    assert!(
        refused.contains("\n- reads (stored-shape: src/net.rs:1): Who reads it?\n"),
        "{refused}"
    );
    let again = format!(
        "`co verdict {} {URL} --sha {} --findings <file>`",
        case.desk.task, case.head
    );
    assert!(refused.ends_with(&format!("{again}.")), "{refused}");
    assert_eq!(
        case.recorded("review-asked")?.len(),
        1,
        "it is asked by its verdict"
    );
    assert!(case.recorded("review-answered")?.is_empty());

    let found = Found {
        place: "src/net.rs:1",
        ..SMALL
    };
    let wrong = [
        OwnEntry {
            finding: Some(2),
            ..READS
        },
        OwnEntry {
            shown: Some("src/net.rs:9"),
            ..READS
        },
        OwnEntry {
            question: "past",
            ..READS
        },
    ];
    let refused = case.own_refused("peer", &[found], &wrong)?;
    let lines: Vec<&str> = refused.lines().take(4).collect();
    let at = &case.head;
    assert_eq!(
        lines,
        [
            "your answer is not recorded: reads: this review has no finding 2".to_owned(),
            format!("your answer is not recorded: reads: shown src/net.rs:9 is no line with text at {at}"),
            "your answer is not recorded: past is no question of your role here".to_owned(),
            "no verdict is recorded: 2 question(s) of your role have no answer. \"cannot\" with its reason is an \
             answer."
                .to_owned(),
        ]
    );

    let refused = case.own_refused("peer", &[found], &[READS])?;
    assert!(
        refused.starts_with("no verdict is recorded: 1 question(s)"),
        "{refused}"
    );
    assert!(!refused.contains("- reads"), "{refused}");
    assert_eq!(
        case.recorded("review-answered")?.len(),
        1,
        "the answer it gave is kept"
    );

    let case_answer = OwnEntry {
        question: "case",
        shown: None,
        cannot: Some("a test holds each"),
        finding: None,
    };
    assert_eq!(
        case.own("peer", &[found], &[case_answer])?,
        "",
        "nothing is open"
    );
    assert_eq!(
        case.own("peer", &[], &[])?,
        "",
        "the answers stand for a verdict given anew"
    );
    let asked = case.before("peer")?.ok_or("asked nothing")?;
    assert!(
        asked.starts_with("you answered each question of the "),
        "{asked}"
    );
    let answered = case.recorded("review-answered")?.join("\n");
    assert!(answered.contains("\"finding\": 1"), "{answered}");
    assert!(answered.contains("a test holds each"), "{answered}");

    case.push(
        &"c".repeat(40),
        &["#[derive(Clone, Serialize)]", "struct Row;"],
    );
    let later = case.own_refused("peer", &[], &[])?;
    assert!(
        later.starts_with("no verdict is recorded: 1 question(s)"),
        "{later}"
    );
    assert!(later.contains("\n- past: "), "only what is new: {later}");
    let past = OwnEntry {
        question: "past",
        shown: None,
        cannot: Some("nothing stands past it"),
        finding: None,
    };
    assert_eq!(
        case.own("peer", &[], &[past])?,
        "",
        "the rest stand from the first head"
    );

    let none = Case::with_sets("told")?;
    let said = none.own("peer", &[], &[])?;
    assert!(
        !said.contains("of your role"),
        "no set is for a reviewer: {said}"
    );
    Ok(())
}

/// A version before drew a half for each request, and wrote it down. Breaks: refuse a line that names one, or ask such a
/// request less than the sets that fit it.
#[test]
fn a_request_that_was_in_a_half_is_asked_the_sets() -> Outcome {
    let mut case = Case::with_sets("told")?;
    case.push(HEAD, &["#[derive(Serialize)]", "struct Row;"]);
    let asked = case.link("developer", None)?;
    let halved = case
        .record()?
        .replace("\"points\":", "\"half\": \"once-more\", \"points\":");
    assert!(halved.contains("once-more"), "{halved}");
    std::fs::write(case.desk.store().root().join(case.record_path()), halved)?;

    case.push(
        &"c".repeat(40),
        &["#[derive(Clone, Serialize)]", "struct Row;"],
    );

    assert_eq!(places(&case.link("developer", None)?), places(&asked));
    Ok(())
}

/// Break: read each file twice, or read a file again once the head's questions stand in the record.
#[test]
fn a_link_reads_the_files_of_the_head_once() -> Outcome {
    let turns = |files: usize| -> Outcome<[Cost; 2]> {
        let mut case = Case::open("told")?;
        case.push_files(HEAD, files);
        let link = || case.link("developer", None);
        let (first, cost) = Cost::of(&case.github, link);
        first?;
        let (again, next) = Cost::of(&case.github, link);
        again?;
        Ok([cost, next])
    };
    line("pr link").holds_costs(&turns(FEW)?, &turns(MANY)?);
    Ok(())
}

/// Break: read the changed files one after another.
#[test]
fn the_changed_files_are_read_in_one_call() -> Outcome {
    let mut case = Case::open("told")?;
    let files = ["src/net.rs", "src/one.rs", "src/two.rs"];
    case.github.add(URL, HEAD, &files);
    for file in files {
        let patch = format!("@@ -0,0 +1,1 @@\n+{}\n", ONE[0]);
        case.github.patches.insert(file.to_owned(), patch);
        let key = (REPO.to_owned(), file.to_owned(), HEAD.to_owned());
        case.github.texts.insert(key, ONE[0].to_owned());
    }
    case.link("developer", None)?;
    let asked = case.github.asked.lock().map_err(|_| "a test panicked")?;
    let texts: Vec<&Asked> = asked
        .iter()
        .filter(|one| matches!(one, Asked::FileTexts(..)))
        .collect();
    // The manifests and libraries above them, which tell the sample's scope of libraries, come in the same call.
    let telling = [
        "Cargo.toml",
        "src/Cargo.toml",
        "src/lib.rs",
        "src/src/lib.rs",
    ];
    let mut paths: Vec<String> = files
        .iter()
        .chain(&telling)
        .map(|path| (*path).to_owned())
        .collect();
    paths.sort();
    assert_eq!(
        texts,
        [&Asked::FileTexts(REPO.to_owned(), paths, HEAD.to_owned())]
    );
    Ok(())
}

/// A request that shows a change is asked the same under both names. Break: look for the questions of a link alone.
#[test]
fn a_verdict_by_the_change_s_number_waits_for_the_same_answers() -> Outcome {
    let mut case = Case::by_role()?;
    let change = ChangeId::after(0);
    let opened = ChangeOpened {
        change,
        repo: pull(URL).repo,
        branch: "brakes".to_owned(),
        base: case.head.clone(),
        head: case.head.clone(),
    };
    case.desk.write_as("developer", opened)?;
    let shown = ChangeShown {
        change,
        url: pull(URL),
    };
    case.desk.write_as("developer", shown)?;
    let by_link = case.own_refused("peer", &[], &[])?;
    assert!(by_link.contains("2 question(s)"), "{by_link}");
    case.nine = Subject::Change(change);
    assert_eq!(case.own_refused("peer", &[], &[])?, by_link);
    Ok(())
}
