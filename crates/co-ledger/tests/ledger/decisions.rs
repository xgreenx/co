//! test_decisions.py: the ledger's rows, `co recall`'s ranking and `co decision import`'s proposals, on records each
//! test writes. The owner's earlier words print first for each of seven re-asks; each test names the
//! break that turns it red.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    error::Error,
    fs::{
        self,
        OpenOptions,
        Permissions,
    },
    io::{
        self,
        Write as _,
    },
    os::unix::fs::PermissionsExt,
    path::Path,
    sync::Arc,
};

use co_core::{
    Approvals,
    At,
    Build,
    Config,
    DecisionId,
    company::OWNER,
};
use co_fixtures::Suite;
use co_ledger::{
    LogError,
    Projects,
    Signature,
    decisions::{
        Asker,
        Because,
        Decision,
        Draft,
        Ends,
        Hold,
        KeptLedger,
        Ledger,
        Level,
        Moment,
        Over,
        Part,
        Reach,
        Recall,
        Said,
        SaidError,
        Saying,
        Sorting,
        Source,
        SourceError,
        Unit,
        WORDS_DECIDE,
        Wanted,
    },
};
use co_store::{
    log::LogRow as _,
    store::{
        CURRENT,
        Store,
        StoreError,
    },
    task::{
        Task,
        TaskFile,
        Tasks,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
    civil::date,
};

type Outcome = Result<(), Box<dyn Error>>;

/// The task files `co recall` reads, in the order it reads them; meetings come after every task's.
const TASK_FILES: [TaskFile; 4] = [
    TaskFile::Intake,
    TaskFile::Plan,
    TaskFile::Discovery,
    TaskFile::Questions,
];

/// This checkout's approvals, whose credential patterns `co decision add` refuses.
pub(crate) fn approvals() -> Approvals {
    Config::load(&Build::compiled())
        .expect("this checkout's build files load")
        .approvals
}

/// A decision as a test adds it.
struct Row<'r> {
    said: &'r str,
    source: &'r str,
    settles: &'r str,
    words: &'r str,
    task: Option<&'r str>,
    supersedes: Option<DecisionId>,
    reach: Option<Reach>,
    wanted: Option<Wanted>,
}

fn row<'r>(said: &'r str, source: &'r str, settles: &'r str, words: &'r str) -> Row<'r> {
    Row {
        said,
        source,
        settles,
        words,
        task: None,
        supersedes: None,
        reach: None,
        wanted: None,
    }
}

impl<'r> Row<'r> {
    fn task(self, task: &'r str) -> Self {
        Row {
            task: Some(task),
            ..self
        }
    }

    /// As the owner's page records it: what its words ask to be built, nobody has said.
    fn page_said(self) -> Self {
        Row {
            wanted: Some(Wanted::Unsaid),
            ..self
        }
    }

    fn supersedes(self, id: DecisionId) -> Self {
        Row {
            supersedes: Some(id),
            ..self
        }
    }

    fn reach(self, reach: Reach) -> Self {
        Row {
            reach: Some(reach),
            ..self
        }
    }

    fn draft(&self) -> Result<Draft, Box<dyn Error>> {
        Ok(Draft {
            said: self.said.parse()?,
            words: self.words.to_owned(),
            settles: self.settles.to_owned(),
            task: self.task.map(str::to_owned),
            source: self.source.parse()?,
            supersedes: self.supersedes,
            reach: self.reach.clone(),
            word: None,
            keeps: None,
            wanted: self.wanted.clone(),
        })
    }
}

/// The owner's words the spelling cases cite.
const TRUSTED: &str = "a dropped code stays valid 2 hours";

/// A plain folder store on disk, as `co decision add` reads one: case-blind on the Mac, with links and modes.
struct Disk {
    store: Store,
    approvals: Approvals,
    suite: Suite,
}

impl Disk {
    fn open() -> Result<Disk, Box<dyn Error>> {
        let suite = Suite::open()?;
        Ok(Disk {
            store: Store::folder(suite.root()),
            approvals: approvals(),
            suite,
        })
    }

    fn root(&self) -> &Path {
        self.suite.root()
    }

    /// Task `id`'s folder, with a log and `files`.
    fn task(&self, id: &str, files: &[(&str, &str)]) -> io::Result<()> {
        let folder = self.root().join(id);
        fs::create_dir_all(&folder)?;
        fs::write(folder.join(CURRENT), "")?;
        for (name, text) in files {
            fs::write(folder.join(name), text)?;
        }
        Ok(())
    }

    /// Task `id`'s files under `lower` too, where the disk tells the two spellings apart.
    fn lower(&self, id: &str, lower: &str) -> io::Result<()> {
        let copy = self.root().join(lower);
        if copy.exists() {
            return Ok(());
        }
        fs::create_dir(&copy)?;
        for entry in fs::read_dir(self.root().join(id))? {
            let entry = entry?;
            fs::copy(entry.path(), copy.join(entry.file_name()))?;
        }
        Ok(())
    }

    /// The decision `row` adds, its line appended to the store's log.
    fn add(&self, row: Row) -> Result<Decision, Box<dyn Error>> {
        let checked = row.draft()?.checked(&self.approvals, &self.store)?;
        let (decision, line) = Ledger::of(&self.store)?
            .add(checked, "2026-12-17T10:00:00+00:00".parse::<At>()?)?;
        let folder = self.root().join("decisions");
        fs::create_dir_all(&folder)?;
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(folder.join(CURRENT))?;
        writeln!(log, "{}", line.line()?)?;
        Ok(decision)
    }
}

/// The records as a store holds them: each task's files under its folder, and the decisions log.
impl Tasks for Records {
    fn place(&self) -> String {
        "the test's records".to_owned()
    }

    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, StoreError> {
        let text = match path.split_once('/') {
            Some(("decisions", CURRENT)) => Some(&self.log),
            Some((task, name)) => self.tasks.get(task).and_then(|files| files.get(name)),
            None => None,
        };
        Ok(text.map(|text| text.clone().into_bytes()))
    }

    fn folders(&self) -> Result<BTreeSet<String>, StoreError> {
        Ok(self.tasks.keys().cloned().collect())
    }

    fn parts(&self, _: &str) -> Result<Vec<String>, StoreError> {
        Ok(Vec::new())
    }
}

/// The records a test writes: each task's `status.md` and files, review threads, `docs/decisions.md`, and the
/// decisions log.
struct Records {
    approvals: Approvals,
    tasks: BTreeMap<String, BTreeMap<String, String>>,
    docs: String,
    log: String,
}

impl Records {
    fn new() -> Records {
        Records {
            approvals: approvals(),
            tasks: BTreeMap::new(),
            docs: String::new(),
            log: String::new(),
        }
    }

    fn task(&mut self, id: &str, title: &str, files: &[(&str, &str)]) {
        let folder = self.tasks.entry(id.to_owned()).or_default();
        folder.insert("status.md".to_owned(), format!("# {id} {title}\n"));
        for (name, text) in files {
            folder.insert((*name).to_owned(), (*text).to_owned());
        }
    }

    fn ledger(&self) -> Result<Ledger, LogError> {
        self.log.parse()
    }

    /// The decision `row` adds, its line appended to the log.
    fn add(&mut self, row: Row) -> Result<Decision, Box<dyn Error>> {
        let checked = row.draft()?.checked(&self.approvals, self)?;
        let (decision, line) = self
            .ledger()?
            .add(checked, "2026-12-17T10:00:00+00:00".parse::<At>()?)?;
        self.log.push_str(&format!("{}\n", line.line()?));
        Ok(decision)
    }

    /// The points of decision `id`, as they print.
    fn points(&self, id: DecisionId) -> Result<Vec<String>, Box<dyn Error>> {
        let ledger = self.ledger()?;
        let decision = ledger.recorded(id).ok_or("no such decision")?;
        Ok(decision.points().iter().map(ToString::to_string).collect())
    }

    /// The line by the lead that says what decision `id` asks to be built, appended to the log.
    fn want(&mut self, id: DecisionId, wanted: Wanted) -> Outcome {
        self.answer(id, wanted, &[], "")
    }

    /// The line by the lead that says what decision `id` asks to be built, with the parts `given` of the owner's
    /// words `said` that its features answer, appended to the log.
    fn answer(
        &mut self,
        id: DecisionId,
        wanted: Wanted,
        given: &[&str],
        said: &str,
    ) -> Outcome {
        let by = Signature {
            by: "local_lead",
            at: "2026-12-19T00:30:00+00:00".parse()?,
        };
        let given = given
            .iter()
            .map(|part| part.parse())
            .collect::<Result<Vec<Part>, _>>()?;
        let (_, line) = self.ledger()?.want(id, (wanted, &given), said, by)?;
        self.log.push_str(&format!("{}\n", line.line()?));
        Ok(())
    }

    /// Decision `id` said at `said`, corrected; the correction's line appended to the log.
    fn correct(
        &mut self,
        id: DecisionId,
        said: &str,
    ) -> Result<Decision, Box<dyn Error>> {
        let (decision, line) = self.ledger()?.correct(
            id,
            said.parse()?,
            "2026-12-19T00:30:00+00:00".parse::<At>()?,
        )?;
        self.log.push_str(&format!("{}\n", line.line()?));
        Ok(decision)
    }

    fn title(&self, task: &str) -> String {
        let status = self
            .tasks
            .get(task)
            .and_then(|files| files.get("status.md"));
        let first = status.and_then(|text| text.lines().next());
        let title = first.and_then(|line| line.strip_prefix(&format!("# {task} ")));
        title.unwrap_or_default().to_owned()
    }

    /// The records `co recall` searches, in its order: `docs/decisions.md`, every task's files, every task's
    /// meetings, then with `everything` the threads.
    fn units(&self, everything: bool) -> Vec<Unit> {
        let mut units = Unit::of_decisions_md(&self.docs);
        let files = |names: &[TaskFile]| -> Vec<Unit> {
            self.tasks
                .iter()
                .flat_map(|(task, files)| {
                    let title = self.title(task);
                    names
                        .iter()
                        .filter_map(|&file| {
                            files.get(file.name()).map(|text| {
                                Unit::of_file(
                                    &task.parse().expect("a task id"),
                                    &title,
                                    file,
                                    text,
                                )
                            })
                        })
                        .flatten()
                        .collect::<Vec<_>>()
                })
                .collect()
        };
        units.extend(files(&TASK_FILES));
        units.extend(files(&[TaskFile::Meetings]));
        if everything {
            for (task, files) in &self.tasks {
                for (name, text) in files {
                    if let Some(thread) = name.strip_prefix("threads/") {
                        units.extend(Unit::of_thread(
                            &task.parse().expect("a task id"),
                            thread,
                            text,
                        ));
                    }
                }
            }
        }
        units
    }

    fn recalled(&self, terms: &[&str]) -> Result<String, Box<dyn Error>> {
        self.search(terms, false)
    }

    fn search(&self, terms: &[&str], everything: bool) -> Result<String, Box<dyn Error>> {
        self.best(5, terms, everything)
    }

    /// The first `limit` hits for a member on the task T-0001 of `acme/site`.
    fn best(
        &self,
        limit: usize,
        terms: &[&str],
        everything: bool,
    ) -> Result<String, Box<dyn Error>> {
        let mine = Task {
            id: "T-0001".to_owned(),
            repos: vec!["acme/site".to_owned()],
            ..Task::default()
        };
        let projects = Projects::of(&Build::compiled())?;
        let asker = Asker::of(Moment::at(self, date(2026, 12, 22)), [&mine], &projects);
        let units = self.units(everything);
        let hits = Recall::new(terms.iter().copied())?.search(
            &self.ledger()?,
            &units,
            &asker,
            limit,
        );
        Ok(hits.to_string())
    }
}

/// The first record and its first printed line.
fn first(printed: &str) -> String {
    printed.lines().take(2).collect::<Vec<_>>().join("\n")
}

/// test_case_1_the_worked_row_prints_its_words_first
///
/// Red when recall leaves the ledger out: the intake says "2h", never "2 hours".
#[test]
fn the_worked_row_prints_its_words_first() -> Outcome {
    let mut records = Records::new();
    let intake = format!(
        "# intake\n\n{}- **Source:** {OWNER}, 2026-11-26 ~23:40 UTC: \"both may open for 2h please\".\n",
        "\n".repeat(9)
    );
    records.task(
        "T-0014",
        "Door code list: a replaced code set stays valid 2 hours",
        &[("intake.md", &intake)],
    );
    records.task(
        "T-0158",
        "Manual: DOC-PRNT-14 keeps the previous code set",
        &[(
            "intake.md",
            &format!("- {OWNER}, 2026-11-30: \"manual should match the doors\".\n"),
        )],
    );
    let source: Source = ".tasks/T-0014/intake.md:12".parse()?;
    assert!(source.quotes(&intake, "both may open for 2h please"));
    records.add(
        row(
            "2026-11-26T23:40Z",
            ".tasks/T-0014/intake.md:12",
            "a dropped door code (only in previous) stays valid 2 hours after the change, not 30 days; DOC-PRNT-14",
            "both may open for 2h please",
        )
        .task("T-0014"),
    )?;

    let printed = records.recalled(&["2 hours", "DOC-PRNT-14", "previous"])?;

    assert!(
        printed.starts_with(
            "P-0001 2026-11-26 23:40 T-0014 \"both may open for 2h please\" — settles: a dropped door code"
        ),
        "{printed}"
    );
    assert!(
        printed
            .lines()
            .next()
            .is_some_and(|line| line.contains("(.tasks/T-0014/intake.md:12)"))
    );
    // The intake's own copy of the same quote prints once, under the ledger's row.
    assert_eq!(
        printed.matches("both may open for 2h please").count(),
        1,
        "{printed}"
    );
    Ok(())
}

/// Each line of a question is a record of its own, read with the question above it. Break: read a line without its
/// headings, and the answer, which names no courier, holds one word.
#[test]
fn an_answer_is_found_by_the_words_of_its_question() -> Outcome {
    let mut records = Records::new();
    records.task(
        "T-0132",
        "Courier rounds",
        &[(
            "questions.md",
            &format!(
                "# questions\n\n\
             ## Q1 Which parcels does the courier pay for?\n\n- **Situation**: s\n- **Answer**: B, the default.\n\n\
             ## Q4 Should the courier pay a new neighbour's door-bell?\n\n- **Situation**: no bell yet.\n- **Answer**:\n\
             - **{OWNER} (2026-11-26 ~09:15 UTC, chat):** \"a new bell can be hung, no?\"\n\
             - **Answer ({OWNER}, 2026-11-26 ~10:05 UTC):** \"Yes, let's ask the porter to look at my new list\".\n\
             - **{OWNER} (2026-11-27 ~09:00 UTC):** \"rung?\"\n"
            ),
        )],
    );

    let printed =
        records.recalled(&["should the courier pay for the porter's new list"])?;

    assert_eq!(
        first(&printed),
        format!(
            "T-0132 Q4 Should the courier pay a new neighbour's door-bell? (questions.md) [5 of 5 words]\n    \
         :13 - **Answer ({OWNER}, 2026-11-26 ~10:05 UTC):** \"Yes, let's ask the porter to look at my new list\"."
        )
    );
    Ok(())
}

/// test_case_3_a_settles_line_in_the_re_asks_words_outranks_the_wrong_section
///
/// Red when a ledger row is matched on the owner's words alone, not its settles line: "New papper on Monday
/// nihgt" shares no term with the re-ask, and T-0003's other section does.
#[test]
fn a_settles_line_in_the_re_asks_words_outranks_the_wrong_section() -> Outcome {
    let mut records = Records::new();
    records.task(
        "T-0003",
        "Move the desk upstairs",
        &[(
            "questions.md",
            &format!(
                "# questions\n\n\
             ## Q1 Back room first\n\n- **Situation**: printer 2.4.0 in the back room.\n- **Answer**: {OWNER}, 2026-11-06: \
             \"Ask bo\".\n\n\
             ## Q3 Which evening\n\n- **Situation**: s\n- **Answer:** {OWNER}, 2026-11-07: \"New papper on Monday \
             nihgt, the old rolls go to the school\".\n"
            ),
        )],
    );
    records.add(
        row(
            "2026-11-07",
            ".tasks/T-0003/questions.md:11",
            &format!("the old rolls leave printer 2.4.0 the evening before the next shop opening; {OWNER} has the van"),
            "New papper on Monday nihgt, the old rolls go to the school",
        )
        .task("T-0003"),
    )?;

    let printed = records.recalled(&["printer 2.4.0", "before the next shop opening"])?;

    assert!(
        printed.starts_with("P-0001 2026-11-07 T-0003 \"New papper on Monday nihgt"),
        "{printed}"
    );
    Ok(())
}

/// test_case_4_a_decision_from_a_chat_before_tasks_prints_first
///
/// Red when the ledger is left out: the intake alone prints.
#[test]
fn a_decision_from_a_chat_before_tasks_prints_first() -> Outcome {
    let mut records = Records::new();
    records.task(
        "T-0154",
        "Cartridge costs",
        &[(
            "intake.md",
            &format!("- who pays for the cartridge: {OWNER}, 2026-11-29: \"ask bo about the monthly bill\".\n"),
        )],
    );
    records.add(row(
        "2026-10-14T09:12Z",
        "~/.claude/projects/-Users-ada-acme-app/11111111-2222-4333-8444-555555555555.jsonl:120",
        &format!("who pays for the colour and photo cartridge: one pay-as-you-go ink account, {OWNER} opened it 10-12"),
        "use colour where we can't use plain",
    ))?;

    let printed = records.recalled(&["who pays for the colour cartridge"])?;

    assert!(
        printed.starts_with(
            "P-0001 2026-10-14 09:12 - \"use colour where we can't use plain\""
        ),
        "{printed}"
    );
    assert!(printed.contains("ask bo"), "{printed}");
    Ok(())
}

/// test_case_5_a_relayed_quote_prints_once_under_the_ledger
///
/// Red when a repeated quote prints again: the thread relays the same words.
#[test]
fn a_relayed_quote_prints_once_under_the_ledger() -> Outcome {
    let mut records = Records::new();
    records.task(
        "T-0150",
        "Feeder cleaning",
        &[(
            "threads/x.md",
            &format!("feeder tray: {OWNER}, 2026-10-14: \"You can fill them from the big box...\"\n"),
        )],
    );
    records.add(row(
        "2026-10-14T11:05Z",
        "~/.claude/projects/-Users-ada-acme-app/11111111-2222-4333-8444-555555555555.jsonl:340",
        &format!("add paper to the feeder trays from the big box; {OWNER} did it at 11:09 (\"Done\")"),
        "You can fill them from the big box...",
    ))?;

    let printed = records.search(&["feeder", "add paper", "tray"], true)?;

    assert!(
        printed.starts_with(
            "P-0001 2026-10-14 11:05 - \"You can fill them from the big box...\""
        ),
        "{printed}"
    );
    assert_eq!(
        printed
            .matches("You can fill them from the big box")
            .count(),
        1,
        "{printed}"
    );
    Ok(())
}

/// test_case_6_a_superseded_decision_prints_under_the_one_that_replaced_it
///
/// Red when a superseded decision stays current: it would print as a hit of its own.
#[test]
fn a_superseded_decision_prints_under_the_one_that_replaced_it() -> Outcome {
    let mut records = Records::new();
    let design = "~/acme/app/reports/parcels-in-one-round-design.md:41";
    let old = records.add(row(
        "2026-11-12",
        design,
        "a parcel added in a box never opens that box; new neighbour",
        "Parcels added in a box start at shelf.number",
    ))?;
    let new = records.add(
        row(
            "2026-11-12",
            design,
            "a parcel added in a box leaves on the next morning, except the first (G-0002); a new neighbour \
             rings first",
            "A parcel added in a box doesn't move it, except the first",
        )
        .supersedes(old.id),
    )?;

    let printed =
        records.recalled(&["parcel added in a box", "next morning", "new neighbour"])?;

    assert_eq!(
        printed.lines().take(2).collect::<Vec<_>>(),
        [
            format!("{} [3 of 3 terms, 7 of 7 words]", new.line()),
            format!("    supersedes {}", old.line())
        ]
    );
    assert_eq!(printed.matches("P-0001").count(), 1, "{printed}");
    Ok(())
}

/// The same match prints the most local decision first and names its level; what is over prints last, however well it
/// matches, and by its id where the limit cuts it off. Breaks: leave the level out of the rank; leave `over` out; drop
/// the ids of those cut off.
#[test]
fn the_most_local_decision_prints_first_and_what_is_over_last() -> Outcome {
    let mut records = Records::new();
    let event = || Ends::When("the site moves".to_owned());
    let of_task = |id: &str| -> Result<Level, Box<dyn Error>> {
        Ok(Level::Task {
            task: id.parse()?,
            rows: Vec::new(),
        })
    };
    let source = "~/acme/app/reports/restarts.md:41";
    let asked = "who may restart the site";
    let levels = [
        (of_task("T-0002")?, event(), "T-0002 whole task"),
        ("company".parse()?, Ends::Used, "the company; over: used"),
        ("company".parse()?, Ends::Replaced, "the company"),
        ("project:site".parse()?, Ends::Replaced, "project site"),
        ("acme/site".parse()?, Ends::Replaced, "acme/site"),
        (of_task("T-0001")?, event(), "T-0001 whole task"),
    ];
    let mut lines = Vec::new();
    for (n, (level, ends, named)) in levels.into_iter().enumerate() {
        let settles = match ends {
            Ends::Used => asked.to_owned(),
            _ => format!("may {n} restart it"),
        };
        let words = format!("answer {n}");
        let added = records.add(
            row("2026-12-20", source, &settles, &words).reach(Reach::of(level, ends)?),
        )?;
        lines.push(format!("{} [{named}]", added.line()));
    }
    let [elsewhere, over, company, project, repository, task] = &lines[..] else {
        return Err("six decisions".into());
    };
    let some = " [1 of 2 words]";

    let printed = records.best(9, &[asked], false)?;
    let best_first = [task, repository, project, company, elsewhere]
        .map(|line| format!("{line}{some}\n"));
    assert_eq!(
        printed,
        format!(
            "{}\n{}{over} [exact phrase]\n",
            *WORDS_DECIDE,
            best_first.concat()
        )
    );

    let cut = records.best(1, &[asked], false)?;
    assert_eq!(
        cut,
        format!(
            "{}\n{task}{some}\nover, and matching as well: P-0002\n",
            *WORDS_DECIDE
        )
    );

    let named = records.recalled(&["P-0002"])?;
    assert_eq!(named, format!("{over}\n"));
    Ok(())
}

/// test_case_7_a_source_in_the_store_must_quote_the_words
///
/// Red when `add` stops reading its source line.
#[test]
fn a_source_in_the_store_must_quote_the_words() -> Outcome {
    let mut records = Records::new();
    let questions = &format!(
        "# questions\n\n## Q1 Keepers\n\n- **Situation**: s\n- **Answer**: ({OWNER}, 2026-11-25): \"Give it \
                     to bo and cy. They know the drawers; di steps in when both are out, but only then, ok?\"\n"
    );
    records.task(
        "T-0074",
        "What one helper can do with the store room",
        &[("questions.md", questions)],
    );
    let words = "Give it to bo and cy. They know the drawers; di steps in when both are out, but only then, ok?";
    let refused = records.add(
        row("2026-11-25", ".tasks/T-0074/questions.md:4", "s", words).task("T-0074"),
    );
    assert_eq!(
        refused.map(|_| ()).map_err(|e| e.to_string()),
        Err(format!(
            ".tasks/T-0074/questions.md:4 does not hold these words; cite the line that quotes {OWNER}"
        ))
    );
    records.add(
        row(
            "2026-11-25",
            ".tasks/T-0074/questions.md:6",
            &format!("the real keepers of the paper trays are bo and cy, not di; {OWNER} alone sets the alarm system"),
            words,
        )
        .task("T-0074"),
    )?;

    let printed = records.recalled(&["paper tray", "real keepers", "alarm system"])?;

    assert!(
        printed.starts_with("P-0001 2026-11-25 T-0074 \"Give it to bo and cy."),
        "{printed}"
    );
    Ok(())
}

/// A store copy of the owner's words never hides the ledger row that records them.
fn owns_its_quotes() -> Result<(Records, Decision), Box<dyn Error>> {
    let mut records = Records::new();
    let intake = format!(
        "# intake\n{}- **Source:** previous DOC-PRNT-14: {OWNER}, 2026-11-26 ~23:40 UTC: \
         \"both may open for 2h please\".\n- {OWNER}, 2026-11-27: \"log each drop\".\n",
        "\n".repeat(10)
    );
    records.task("T-0014", "Door code list", &[("intake.md", &intake)]);
    records.task(
        "T-0158",
        "Manual",
        &[(
            "intake.md",
            &format!(
                "- DOC-PRNT-14, previous: {OWNER}, 2026-11-30: \"manual should match\".\n"
            ),
        )],
    );
    let added = records.add(
        row(
            "2026-11-26T23:40Z",
            ".tasks/T-0014/intake.md:12",
            "a dropped code stays valid 2 hours",
            "both may open for 2h please",
        )
        .task("T-0014"),
    )?;
    Ok((records, added))
}

/// test_a_copy_that_matches_more_terms_prints_as_the_ledger_row
///
/// Red when the row keeps only its own rank: T-0158 matches 2 terms, the row's own text 1; and when the copy prints
/// too, as `:12`.
#[test]
fn a_copy_that_matches_more_terms_prints_as_the_ledger_row() -> Outcome {
    let (records, added) = owns_its_quotes()?;
    let printed = records.recalled(&["2 hours", "DOC-PRNT-14", "previous"])?;
    assert_eq!(
        printed.lines().collect::<Vec<_>>(),
        [
            "T-0158 Manual (intake.md) [2 of 3 terms, 4 of 6 words]",
            &format!(
                "    :1 - DOC-PRNT-14, previous: {OWNER}, 2026-11-30: \"manual should match\"."
            ),
            format!("{} [2 of 3 terms, 4 of 6 words]", added.line()).as_str(),
        ]
    );
    assert_eq!(
        printed.matches("both may open for 2h please").count(),
        1,
        "{printed}"
    );
    Ok(())
}

/// test_a_superseded_rows_words_lead_to_the_row_that_replaced_it
///
/// Red when a superseded row's quote no longer leads to its successor.
#[test]
fn a_superseded_rows_words_lead_to_the_row_that_replaced_it() -> Outcome {
    let (mut records, added) = owns_its_quotes()?;
    let new = records.add(
        row(
            "2026-11-29",
            "chat:1",
            "a dropped code stays valid 6 hours",
            "make it 6h",
        )
        .task("T-0014")
        .supersedes(added.id),
    )?;
    let printed = records.recalled(&["2 hours", "DOC-PRNT-14", "previous"])?;
    assert_eq!(
        printed.lines().skip(2).collect::<Vec<_>>(),
        [
            format!("{} [2 of 3 terms, 4 of 6 words]", new.line()),
            format!("    supersedes {}", added.line())
        ]
    );
    Ok(())
}

/// test_a_superseded_rows_settles_is_searched
///
/// Red when only the current row's text is scored: nothing in the store copies these words.
#[test]
fn a_superseded_rows_settles_is_searched() -> Outcome {
    let (mut records, _) = owns_its_quotes()?;
    let old = records.add(row(
        "2026-11-01",
        "chat:2",
        "paper trays kept by a Clerk",
        "move to a clerk",
    ))?;
    let new = records
        .add(row("2026-11-20", "chat:3", "rota 2 of 3", "2 of 3").supersedes(old.id))?;
    assert_eq!(
        records.recalled(&["paper trays"])?,
        format!(
            "{} [exact phrase]\n    supersedes {}\n",
            new.line(),
            old.line()
        )
    );
    Ok(())
}

/// The question a decision was recorded with finds it after a sorting gave it a new line. Break: search only the line
/// that prints.
#[test]
fn a_rewritten_line_is_found_by_the_question_it_replaced() -> Outcome {
    let mut records = Records::new();
    let asked = "is the front door's lock changed";
    let added = records.add(row("2026-12-01", "chat:1", asked, "keep"))?;
    let sorting = Sorting {
        reach: Reach::of("acme/infra".parse()?, Ends::Replaced)?,
        settles: Some("The shop opens at nine.".to_owned()),
    };
    let line = records.ledger()?.sort(
        added.id,
        sorting,
        Signature {
            by: "dev-1",
            at: "2026-12-22T10:00:00+00:00".parse()?,
        },
        &records.approvals,
    )?;
    records.log.push_str(&format!("{}\n", line.line()?));

    let printed = records.recalled(&[asked])?;

    let settled = "settles: The shop opens at nine. (chat:1) [acme/infra] [exact phrase]";
    assert!(printed.contains(settled), "{printed}");
    Ok(())
}

/// test_a_quote_no_row_records_prints_once
///
/// Red without the dedup in recall: two task files copy the same words.
#[test]
fn a_quote_no_row_records_prints_once() -> Outcome {
    let (mut records, _) = owns_its_quotes()?;
    records.task(
        "T-0160",
        "Copies",
        &[(
            "intake.md",
            &format!("- manual: {OWNER}, 2026-11-30: \"manual should match\".\n"),
        )],
    );
    assert_eq!(
        records
            .recalled(&["manual"])?
            .matches("manual should match")
            .count(),
        1
    );
    Ok(())
}

/// By the UTC calendar day, a decision taken at 23:40 lost its mark 20 min later, and a future
/// date kept it for a year. Breaks: compare dates, and the 23:40 one is left out after midnight; read a bare date as
/// its midnight, and one from yesterday is left out at 00:20; drop the upper bound, and next year's counts now.
#[test]
fn a_decision_counts_as_said_lately_by_its_time_or_its_whole_day() -> Outcome {
    let (mut records, _) = owns_its_quotes()?;
    records.log.clear();
    let end: Timestamp = "2026-12-18T00:20:00Z".parse()?;
    let start = end.checked_sub(SignedDuration::from_hours(24))?;
    let late = records.add(row("2026-12-17T23:40Z", "chat:1", "late", "late"))?;
    let day = records.add(row("2026-12-17", "chat:2", "a day", "a day"))?;
    let stale = records.add(row("2026-12-16T23:40", "chat:3", "stale", "stale"))?;
    let ahead = records.add(row("2027-12-17", "chat:4", "ahead", "ahead"))?;
    let lately = [late, day, stale, ahead].map(|one| one.said.between(start, end));
    assert_eq!(lately, [true, true, false, false]);
    Ok(())
}

/// Breaks: end a minute or a day at its first moment; or pass the moment the ledger recorded it.
#[test]
fn a_decision_was_said_before_its_minute_or_its_day_ended_and_before_its_line() -> Outcome
{
    let mut records = Records::new();
    let mut before = |said: &str| -> Result<Timestamp, Box<dyn Error>> {
        let decision = records.add(row(said, "chat:1", said, said))?;
        Ok(Decision {
            at: "2026-12-18T12:00:00+00:00".parse()?,
            ..decision
        }
        .said_before())
    };

    assert_eq!(
        before("2026-12-17T23:40:07Z")?,
        "2026-12-17T23:40:08Z".parse()?
    );
    assert_eq!(
        before("2026-12-17T23:40Z")?,
        "2026-12-17T23:41:00Z".parse()?
    );
    assert_eq!(before("2026-12-17")?, "2026-12-18T00:00:00Z".parse()?);
    assert_eq!(before("2026-12-18")?, "2026-12-18T12:00:00Z".parse()?);
    Ok(())
}

/// Decisions recorded with a time minutes after the owner spoke. A correction is a row of its
/// own: the decision's row stays as written, and the current decision and the one it replaced read the
/// corrected time. Breaks: rewrite the added row, and the log is no longer append-only; correct
/// only the current decisions, and a replaced one prints its old time under the one that replaced it.
#[test]
fn a_corrected_time_is_read_over_the_row_that_stays_as_written() -> Outcome {
    let mut records = Records::new();
    let old = records.add(row("2026-11-01", "chat:1", "old", "old"))?;
    let late = records
        .add(row("2026-12-18T22:40Z", "chat:2", "late", "late").supersedes(old.id))?;
    let added = records.log.clone();
    let fixed = records.correct(late.id, "2026-12-18T22:05Z")?;
    records.correct(old.id, "2026-10-31")?;
    assert!(
        records.log.starts_with(&added),
        "the added rows stay as written"
    );
    assert_eq!(
        records.log.lines().skip(2).collect::<Vec<_>>(),
        [
            r#"{"v": 1, "kind": "corrected", "at": "2026-12-19T00:30:00+00:00", "id": "P-0002", "said": "2026-12-18T22:05Z"}"#,
            r#"{"v": 1, "kind": "corrected", "at": "2026-12-19T00:30:00+00:00", "id": "P-0001", "said": "2026-10-31"}"#,
        ]
    );
    assert_eq!(
        fixed.line(),
        "P-0002 2026-12-18 22:05 - \"late\" — settles: late (chat:2)"
    );
    let ledger = records.ledger()?;
    assert_eq!(ledger.newest(), [&fixed]);
    assert_eq!(
        ledger
            .replaced(late.id)
            .iter()
            .map(|d| d.said.to_string())
            .collect::<Vec<_>>(),
        ["2026-10-31"]
    );
    Ok(())
}

/// Breaks: refuse a row of a later version's kind, and no decision reads; or pass over what a decision asks to be built.
#[test]
fn a_later_versions_rows_leave_the_decisions_readable() -> Outcome {
    let log = [
        r#"{"v": 1, "kind": "added", "id": "P-0001", "at": "2026-12-17T10:00:00+00:00", "said": "2026-11-27", "words": "v", "settles": "t", "task": "", "source": "chat:2", "supersedes": "", "wanted": "unsaid"}"#,
        r#"{"v": 1, "kind": "weighed", "id": "P-0001", "weight": {"grams": 3}, "at": "2026-12-17T11:00:00+00:00"}"#,
    ]
    .join("\n");
    let wanted = |log: &str| -> Result<Option<Wanted>, Box<dyn Error>> {
        let ledger: Ledger = log.parse()?;
        let decision = ledger
            .recorded("P-0001".parse()?)
            .ok_or("no such decision")?;
        Ok(decision.wanted.clone())
    };
    assert_eq!(wanted(&log)?, Some(Wanted::Unsaid));

    let said = r#"{"v": 1, "kind": "wanted", "id": "P-0001", "wanted": {"features": ["T-0002/Files"]}, "by": "ada", "at": "2026-12-17T12:00:00+00:00"}"#;
    let files = "T-0002/Files".into();
    assert_eq!(
        wanted(&format!("{log}\n{said}"))?,
        Some(Wanted::Features(vec![files]))
    );

    let torn = said.replace("\"by\": \"ada\", ", "");
    assert!(
        wanted(&format!("{log}\n{torn}")).is_err(),
        "a known kind without its fields"
    );
    Ok(())
}

/// A correction names a decision the ledger records and a time other than its own, and a refused one writes no line;
/// a correction of a decision the log never added reads as nothing, as a reminder's move does. Breaks: write a
/// correction of any id, and the log holds a row no read applies; write one of the same time, and the log grows by a
/// row that changes nothing.
#[test]
fn a_correction_of_no_decision_or_of_its_own_time_is_refused() -> Outcome {
    let mut records = Records::new();
    let first = records.add(row("2026-12-18T22:40Z", "chat:1", "s", "w"))?;
    assert_eq!(
        records
            .correct("P-0009".parse()?, "2026-12-18T22:05Z")
            .map_err(|e| e.to_string()),
        Err("P-0009 is no decision of the ledger".to_owned())
    );
    assert_eq!(
        records
            .correct(first.id, "2026-12-18T22:40Z")
            .map_err(|e| e.to_string()),
        Err("P-0001 already reads said 2026-12-18T22:40Z".to_owned())
    );
    assert_eq!(records.log.lines().count(), 1);
    let orphan = r#"{"v": 1, "kind": "corrected", "at": "2026-12-19T00:30:00+00:00", "id": "P-0009", "said": "2026-12-18"}"#;
    let read = format!("{}{orphan}\n", records.log).parse::<Ledger>()?;
    assert_eq!(read.newest(), [&first]);
    Ok(())
}

/// A decision from the owner's page waits for whoever says what its words ask to be built; the last word counts, and
/// one that is over waits for nobody. Breaks: list one whose words were said to ask for something; take the first word
/// over the last; refuse no word that says it again; or list one that is replaced or ended.
#[test]
fn a_page_decision_waits_until_somebody_says_what_it_asks() -> Outcome {
    let mut records = Records::new();
    records.task("T-0001", "Chat", &[]);
    let page =
        |n: &'static str| row("2026-12-18", "chat:1", n, n).task("T-0001").page_said();
    let worked = records.add(page("worked"))?;
    let replaced = records.add(page("replaced"))?;
    let ended = records.add(page("ended"))?;
    let waits = records.add(page("waits"))?;
    records.add(
        row("2026-12-18", "chat:2", "new", "new")
            .task("T-0001")
            .supersedes(replaced.id),
    )?;
    let line = records.ledger()?.end(
        ended.id,
        "it happened",
        Signature {
            by: "local_manager",
            at: "2026-12-19T00:00:00+00:00".parse()?,
        },
        &records.approvals,
    )?;
    records.log.push_str(&format!("{}\n", line.line()?));
    let unsaid = |records: &Records| -> Result<Vec<DecisionId>, LogError> {
        Ok(records
            .ledger()?
            .unsaid("T-0001")
            .map(|decision| decision.id)
            .collect())
    };
    assert_eq!(unsaid(&records)?, [worked.id, waits.id]);

    records.want(worked.id, Wanted::Nothing)?;
    assert_eq!(unsaid(&records)?, [waits.id]);
    records.want(worked.id, Wanted::Unsaid)?;
    assert_eq!(unsaid(&records)?, [worked.id, waits.id]);
    let again = records
        .want(worked.id, Wanted::Unsaid)
        .map_err(|e| e.to_string());
    assert_eq!(again, Err(format!("{} says so already", worked.id)));
    Ok(())
}

/// A line of the owner's words is undecided until a decision cites it or holds its words, or the manager says why it
/// holds none. A decision of another task with the same words, said the same day, holds none of its lines. Breaks: count
/// only the cited lines, and a decision recorded from elsewhere leaves its line undecided; let the words of any task's
/// decision hold a line; let a line that a decision cites be called plain; or take the word of
/// one person, or a confirmation of another reason.
#[test]
fn a_line_of_the_owner_no_decision_holds_is_undecided() -> Outcome {
    let mut records = Records::new();
    let said = |time: &str, words: &str| {
        format!("- **{OWNER}, 2026-12-18T{time}Z, chat:** \"{words}\"\n")
    };
    let intake = [
        said("10:00", "Open them in place."),
        said("10:05", "Keep the menu short."),
        said("10:10", "Can it wait?"),
        said("10:15", "Build each branch."),
    ]
    .concat();
    records.task("T-0001", "Menu", &[("intake.md", &intake)]);
    let cited = records.add(
        row(
            "2026-12-18T10:00Z",
            ".tasks/T-0001/intake.md:1",
            "Pictures open in place",
            "Open them in place.",
        )
        .task("T-0001"),
    )?;
    records.add(
        row(
            "2026-12-18T10:05Z",
            "chat:9",
            "The menu stays short",
            "Keep the menu short.",
        )
        .task("T-0001"),
    )?;
    records.task("T-0002", "Branches", &[]);
    records.add(
        row(
            "2026-12-18T10:15Z",
            "chat:4",
            "Each branch is built",
            "Build each branch.",
        )
        .task("T-0002"),
    )?;
    let by = Signature {
        by: "local_manager",
        at: "2026-12-19T00:30:00+00:00".parse()?,
    };
    let source = |line: usize| Source::intake("T-0001", line).ok_or("a line from 1");
    let line = records
        .ledger()?
        .plain(source(3)?, "question".parse()?, by)?;
    records.log.push_str(&format!("{}\n", line.line()?));

    let sayings = Saying::all(&intake);
    let undecided = |ledger: &Ledger| -> Vec<usize> {
        let undecided = ledger.undecided("T-0001", &sayings).into_iter();
        undecided.map(|saying| saying.number).collect()
    };
    assert_eq!(undecided(&records.ledger()?), [3, 4], "one person said so");
    let second = Signature {
        by: "local_lead",
        ..by
    };
    let agreed = records.ledger()?.agree(&source(3)?, second)?;
    records.log.push_str(&format!("{}\n", agreed.line()?));
    let ledger = records.ledger()?;
    assert_eq!(undecided(&ledger), [4]);
    let twice = |line: usize| -> Result<Option<String>, Box<dyn Error>> {
        Ok(ledger
            .agree(&source(line)?, second)
            .err()
            .map(|e| e.to_string()))
    };
    for line in [3, 4] {
        let refused = twice(line)?.ok_or("nothing waits")?;
        assert!(refused.contains("waits for no confirmation"), "{refused}");
    }
    assert_eq!(
        twice(1)?,
        Some(format!("{} holds {}", source(1)?, cited.id))
    );

    let anew = ledger.plain(source(3)?, "rule D-12".parse()?, by)?;
    let log = format!("{}{}\n", records.log, anew.line()?);
    assert_eq!(
        undecided(&log.parse()?),
        [3, 4],
        "another reason waits anew"
    );

    let refused = |source: Source, because: Because| {
        ledger
            .plain(source, because, by)
            .map(|_| ())
            .map_err(|e| e.to_string())
    };
    let one = source(1)?;
    assert_eq!(
        refused(one.clone(), Because::Question),
        Err(format!("{one} holds {}", cited.id))
    );
    let three = source(3)?;
    assert_eq!(
        refused(three.clone(), Because::Question),
        Err(format!("{three} is question already"))
    );
    let unknown: DecisionId = "P-0099".parse()?;
    assert_eq!(
        refused(source(4)?, Because::Confirms(unknown)),
        Err(format!("{unknown} is no decision of the ledger"))
    );
    Ok(())
}

/// `--because` reads as it prints. Break: read `confirms` without its decision.
#[test]
fn a_reason_for_no_decision_reads_as_it_prints() {
    for text in ["question", "confirms P-0007", "rule D-12"] {
        let because: Because = text.parse().expect("a reason");
        assert_eq!(because.to_string(), text);
    }
    for text in ["", "confirms", "confirms yes", "rule", "asks"] {
        assert!(text.parse::<Because>().is_err(), "{text:?}");
    }
}

/// test_a_row_of_another_version_is_refused
#[test]
fn a_row_of_another_version_is_refused() {
    let refused = "{\"v\": 2, \"kind\": \"added\", \"id\": \"P-0002\"}\n"
        .parse::<Ledger>()
        .map(|_| ());
    assert!(
        matches!(&refused, Err(LogError::Version { id, found, .. }) if id == "P-0002" && found == "2"),
        "{refused:?}"
    );
    assert_eq!(
        refused.map_err(|e| e.to_string()),
        Err("decisions row P-0002 is version 2; this co reads 1".to_owned())
    );
}

/// Break: read the row through a map, where the later of two ids wins.
#[test]
fn a_row_that_names_its_id_twice_is_refused() {
    let refused =
        "{\"v\": 1, \"kind\": \"added\", \"id\": \"P-0001\", \"id\": \"P-0002\"}\n"
            .parse::<Ledger>()
            .map(|_| ());
    assert!(
        matches!(&refused, Err(LogError::Unread { line: 1, source, .. }) if source.to_string().contains("duplicate field `id`")),
        "{refused:?}"
    );
}

/// Breaks: read the log at each call; keep the first read for good, one from before the log included.
#[test]
fn a_kept_ledger_is_read_again_only_once_its_log_changed() -> Outcome {
    let disk = Disk::open()?;
    let kept = KeptLedger::of(Arc::clone(disk.store.reading()));
    let none = kept.read()?;
    assert_eq!((none.ledger.newest().len(), none.stamp), (0, None));

    let first = disk.add(row("2026-11-26", "chat:1", "s", "w"))?;
    let one = kept.read()?.ledger;
    assert_eq!(one.newest(), [&first]);
    assert!(Arc::ptr_eq(&one, &kept.read()?.ledger));

    let second = disk.add(row("2026-11-26", "chat:2", "s", "w"))?;
    assert_eq!(kept.read()?.ledger.newest(), [&first, &second]);
    Ok(())
}

/// test_a_task_id_spelt_unlike_its_folder_is_refused
///
/// Break: check `--task` by its folder alone, and the ledger keeps `t-0014`, which no task's id equals. A task spelt
/// right with no folder is no task either.
#[test]
fn a_task_id_spelt_unlike_its_folder_is_refused() -> Outcome {
    let disk = Disk::open()?;
    disk.task("T-0014", &[])?;
    disk.lower("T-0014", "t-0014")?;
    let kept = disk.add(row("2026-11-26", "chat:1", "s", "w").task("T-0014"))?;
    let refused = disk.add(row("2026-11-26", "chat:2", "s", "w").task("t-0014"));
    assert_eq!(
        refused.map(|_| ()).map_err(|e| e.to_string()),
        Err("t-0014 is no task".to_owned())
    );
    let unknown = disk.add(row("2026-11-26", "chat:3", "s", "w").task("T-0015"));
    assert_eq!(
        unknown.map(|_| ()).map_err(|e| e.to_string()),
        Err("T-0015 is no task".to_owned())
    );
    assert_eq!(Ledger::of(&disk.store)?.newest(), [&kept]);
    Ok(())
}

/// test_a_source_in_a_task_folder_spelt_unlike_it_is_refused
///
/// Break: read the source's file by the task as the path spells it, and a case-blind disk quotes T-0014's line for
/// `.tasks/t-0014/…`, a path no case-sensitive checkout holds. A row that cites one no longer stands, where the gate
/// reads it, rather than failing the gate's check.
#[test]
fn a_source_in_a_task_folder_spelt_unlike_it_is_refused() -> Outcome {
    let disk = Disk::open()?;
    disk.task("T-0014", &[("intake.md", &format!("{TRUSTED}\n"))])?;
    disk.lower("T-0014", "t-0014")?;
    let refused = disk.add(row("2026-11-26", ".tasks/t-0014/intake.md:1", "s", TRUSTED));
    assert_eq!(
        refused.map(|_| ()).map_err(|e| e.to_string()),
        Err("t-0014 is no task".to_owned())
    );
    assert_eq!(Ledger::of(&disk.store)?, Ledger::default());
    let mut cited = Decision {
        id: "P-0001".parse()?,
        at: "2026-11-26T00:00:00+00:00".parse()?,
        said: "2026-11-26".parse()?,
        words: TRUSTED.to_owned(),
        settles: "s".to_owned(),
        task: Some("T-0014".to_owned()),
        source: ".tasks/t-0014/intake.md:1".parse()?,
        supersedes: None,
        reach: None,
        parts: BTreeMap::new(),
        named: Vec::new(),
        word: None,
        by: None,
        asked: None,
        keeps: None,
        wanted: None,
    };
    assert!(cited.source.check(&disk.store, &cited.words).is_err());
    cited.source = ".tasks/T-0014/intake.md:1".parse()?;
    cited.source.check(&disk.store, &cited.words)?;
    Ok(())
}

/// test_a_source_spelt_unlike_the_store_lists_it_is_refused
///
/// Break: read the source's file without checking each part's spelling, and a case-blind disk quotes `intake.md`
/// for `Intake.md` and `./T-0014/intake.md`, paths the gate's git tree does not hold. A folder reached through a link
/// is no folder of that tree either, and a folder that cannot be listed is refused as unread.
#[test]
fn a_source_spelt_unlike_the_store_lists_it_is_refused() -> Outcome {
    let disk = Disk::open()?;
    disk.task("T-0014", &[("intake.md", &format!("{TRUSTED}\n"))])?;
    let refusal = |cited: &str| {
        let source = format!(".tasks/{cited}:1");
        let refused = disk.add(row("2026-11-26", &source, "s", TRUSTED));
        (
            cited.to_owned(),
            refused.map(|_| ()).map_err(|e| e.to_string()),
        )
    };
    let unlisted = |cited: &str| {
        (
            cited.to_owned(),
            Err(format!(
                ".tasks/{cited}:1: the store holds no file spelt {cited}"
            )),
        )
    };
    for cited in [
        "T-0014/Intake.md",
        "./T-0014/intake.md",
        "T-0014//intake.md",
        "T-0014/../T-0014/intake.md",
    ] {
        assert_eq!(refusal(cited), unlisted(cited));
    }
    let task = disk.root().join("T-0014");
    let notes = task.join("notes");
    fs::create_dir(&notes)?;
    fs::write(notes.join("said.md"), format!("{TRUSTED}\n"))?;
    std::os::unix::fs::symlink(&notes, task.join("linked"))?;
    let shut = task.join("shut");
    fs::create_dir(&shut)?;
    fs::write(shut.join("said.md"), format!("{TRUSTED}\n"))?;
    fs::set_permissions(&shut, Permissions::from_mode(0o000))?;
    let listed = fs::read_dir(&shut).is_ok();
    let linked = refusal("T-0014/linked/said.md");
    let unreadable = refusal("T-0014/shut/said.md");
    fs::set_permissions(&shut, Permissions::from_mode(0o755))?;
    assert_eq!(linked, unlisted("T-0014/linked/said.md"));
    // Root lists a folder whatever its mode.
    if !listed {
        let unreadable = unreadable.1.err().unwrap_or_default();
        assert!(
            unreadable.starts_with(&shut.display().to_string()),
            "{unreadable}"
        );
    }
    let added = disk.add(row("2026-11-26", ".tasks/T-0014/intake.md:1", "s", TRUSTED))?;
    assert_eq!(added.id.to_string(), "P-0001");
    Ok(())
}

/// test_a_source_in_a_store_folder_that_is_no_task_is_read_as_named
///
/// Break: check the source's first folder as a task id, and `.tasks/messages/…` is refused at `add`, and a row that
/// cites it no longer stands where the gate reads it, though its line still quotes the words.
#[test]
fn a_source_in_a_store_folder_that_is_no_task_is_read_as_named() -> Outcome {
    let disk = Disk::open()?;
    let messages = disk.root().join("messages");
    fs::create_dir(&messages)?;
    fs::write(messages.join("said.md"), "ship the board on Friday\n")?;
    let added = disk.add(row(
        "2026-11-26",
        ".tasks/messages/said.md:1",
        "s",
        "ship the board on Friday",
    ))?;
    added.source.check(&disk.store, &added.words)?;
    Ok(())
}

/// test_a_credential_a_bad_date_and_an_unknown_supersedes_are_refused
#[test]
fn a_credential_a_bad_date_and_an_unknown_supersedes_are_refused() -> Outcome {
    let mut records = Records::new();
    let token = format!("ghp_{}", "a".repeat(36));
    let words = format!("use {token}");
    let source = format!("https://example.invalid/?t={token}:1");
    for (said, source, words) in [
        ("2026-11-26", "chat:1", words.as_str()),
        ("2026-11-26", source.as_str(), "w"),
    ] {
        let refused = records
            .add(row(said, source, "s", words))
            .map(|_| ())
            .map_err(|e| e.to_string());
        assert!(
            refused
                .as_ref()
                .is_err_and(|e| e.contains("holds a credential")),
            "{refused:?}"
        );
    }
    for said in [
        "yesterday",
        "20261126",
        "2026-W48-1",
        "2026-11-26 23:40",
        "2026-13-01",
    ] {
        let refused = records.add(row(said, "chat:1", "s", "w"));
        assert!(refused.is_err_and(|e| e.is::<SaidError>()), "{said}");
    }
    let unknown = records
        .add(row("2026-11-26", "chat:1", "s", "w").supersedes("P-0009".parse()?))
        .map(|_| ())
        .map_err(|e| e.to_string());
    assert_eq!(
        unknown,
        Err("P-0009 is superseded or unknown; current: none".to_owned())
    );
    let refused = records.add(row("2026-11-26", "chat", "s", "w"));
    assert!(refused.is_err_and(|e| e.is::<SourceError>()));
    assert_eq!(records.log, "");
    Ok(())
}

/// test_ids_count_every_row_and_each_row_keeps_its_fields
#[test]
fn ids_count_every_row_and_each_row_keeps_its_fields() -> Outcome {
    let mut records = Records::new();
    let first = records.add(row("2026-11-26", "chat:1", "s", "w"))?;
    let second =
        records.add(row("2026-11-27", "chat:2", "t", "v").supersedes(first.id))?;
    let third = records.add(row("2026-11-28", "chat:3", "u", "x"))?;
    assert_eq!(
        [first.id, second.id, third.id].map(|id| id.to_string()),
        ["P-0001", "P-0002", "P-0003"]
    );
    let ledger = records.ledger()?;
    assert_eq!(
        ledger.newest().iter().map(|d| d.id).collect::<Vec<_>>(),
        [third.id, second.id]
    );
    assert_eq!(ledger.replaced(second.id), [first]);
    assert_eq!(
        records.log.lines().nth(1),
        Some(
            r#"{"v": 1, "kind": "added", "id": "P-0002", "at": "2026-12-17T10:00:00+00:00", "said": "2026-11-27", "words": "v", "settles": "t", "task": "", "source": "chat:2", "supersedes": "P-0001"}"#
        )
    );
    Ok(())
}

/// A source's line counts from 1 in plain digits, each spelt one way, so a source writes back as it was read; a line
/// past the file's end quotes nothing. Break: parse the number alone, and `:07` and `:+7` read as line 7.
#[test]
fn a_source_line_reads_in_the_one_form_co_writes() -> Outcome {
    let text = "1\n2\n3\n4\n5\n6\nthe words\n";
    for (cited, quotes) in [
        ("chat:1", false),
        ("chat:7", true),
        ("chat:8", false),
        ("chat:4096", false),
    ] {
        let source: Source = cited.parse()?;
        assert_eq!(source.to_string(), cited);
        assert_eq!(source.quotes(text, "the words"), quotes, "{cited}");
    }
    for cited in [
        "chat:0",
        "chat:07",
        "chat:+7",
        "chat:-7",
        "chat: 7",
        "chat:7a",
        "chat:١٢",
        "chat:²",
        "chat:123456789012345678901234567890",
        "chat:",
        ":7",
        "7",
    ] {
        assert!(cited.parse::<Source>().is_err(), "{cited}");
    }
    Ok(())
}

/// test_recall_reads_docs_decisions_and_meetings_and_says_none
#[test]
fn recall_reads_docs_decisions_and_meetings_and_says_none() -> Outcome {
    let mut records = Records::new();
    records.docs = format!(
        "# Company decisions\n\n- **D-122 The tea break** ({OWNER}, 2026-11-01): \"please switch the \
                    kettle off after lunch\".\n  - **Amended** ({OWNER}, 2026-11-04): \"when the biscuits are out, \
                    nit\".\n- **D-002 Other** ({OWNER}, 2026-11-02): \"x\".\n"
    );
    records.task(
        "T-0034",
        "Paper report",
        &[(
            "meetings.md",
            &format!(
                "## G-0001 T-0034 paper report\n\n- **Called** by arch-1.\n\nDecision: {OWNER} picked option B for the \
             nit.\n"
            ),
        )],
    );
    let printed = records.recalled(&["nit"])?;
    assert!(
        printed.starts_with(&format!(
            "D-122 The tea break (docs/decisions.md) [exact phrase]\n    :3 - **D-122 The tea break** ({OWNER}, 2026-11-01)"
        )),
        "{printed}"
    );
    assert!(
        printed.contains(&format!(
            "T-0034 G-0001 T-0034 paper report (meetings.md) [exact phrase]\n    :5 Decision: {OWNER} picked"
        )),
        "{printed}"
    );
    assert_eq!(
        records.recalled(&["nothing like this"])?,
        format!("none: no record of {OWNER}'s words matches\n")
    );
    Ok(())
}

/// Red when a bare id is only a phrase: the intake that cites P-0002 prints first and the row never does; and when
/// the row prints without its words whole or without the decisions that replaced it.
#[test]
fn a_bare_id_prints_its_decision_first_and_whole() -> Outcome {
    let mut records = Records::new();
    records.task(
        "T-0201",
        "Paper trays",
        &[(
            "intake.md",
            &format!("- On P-0002, {OWNER}, 2026-11-12: \"keep the old helpers\".\n"),
        )],
    );
    let first = records.add(row(
        "2026-11-01",
        "chat:1",
        "paper trays kept by a Clerk",
        "move to a clerk\nwith two helpers",
    ))?;
    let second = records
        .add(row("2026-11-10", "chat:2", "rota 2 of 3", "2 of 3").supersedes(first.id))?;
    let third = records.add(
        row("2026-11-20", "chat:3", "rota 3 of 5", "3 of 5").supersedes(second.id),
    )?;

    assert_eq!(
        records.recalled(&["P-0002"])?,
        format!(
            "{} [over: replaced by P-0003]\n    supersedes {}\n    superseded by {}\n\
             T-0201 Paper trays (intake.md) [exact phrase]\n    :1 - On P-0002, {OWNER}, 2026-11-12: \"keep the old helpers\".\n",
            second.line(),
            first.line(),
            third.line()
        )
    );
    assert_eq!(
        records.recalled(&["P-0001"])?,
        format!(
            "{} [over: replaced by P-0002]\n    words: \"move to a clerk with two helpers\"\n    superseded by {}\n    superseded by {}\n",
            first.line(),
            second.line(),
            third.line()
        )
    );
    assert_eq!(
        records.recalled(&["P-0003"])?,
        format!(
            "{}\n    supersedes {}\n    supersedes {}\n",
            third.line(),
            second.line(),
            first.line()
        )
    );
    assert_eq!(
        records.recalled(&["P-0004"])?,
        format!("none: no record of {OWNER}'s words matches\n")
    );
    Ok(())
}

/// Red when a bare D- id is only a phrase: the entry prints only the owner's line, `:4`; and when the entry that names
/// it is missing, or one that names only D-0060 is listed.
#[test]
fn a_bare_entry_id_prints_its_entry_first_and_whole() -> Outcome {
    let mut records = Records::new();
    records.docs = format!(
        "# Company decisions\n\n\
                    - **D-006 Leftovers go back** ({OWNER}, 2026-11-01). Leftovers go back into it.\n  \
                    - **Amended** ({OWNER}, 2026-11-04): \"only the clean ones\".\n\
                    - **D-008 {OWNER}'s pens stay {OWNER}'s** (2026-11-01). Supersedes D-006's \"leftovers go back \
                    into it\".\n\
                    - **D-009 Other** ({OWNER}, 2026-11-02): \"keep it\", as D-0060 says.\n"
    );

    let printed = records.recalled(&["D-006"])?;

    assert!(
        printed.starts_with(&format!(
            "D-006 Leftovers go back (docs/decisions.md)\n\
             \x20   :3 - **D-006 Leftovers go back** ({OWNER}, 2026-11-01). Leftovers go back into it.\n\
             \x20   :4 - **Amended** ({OWNER}, 2026-11-04): \"only the clean ones\".\n\
             \x20   named by D-008 {OWNER}'s pens stay {OWNER}'s (docs/decisions.md)\n\
             D-008 {OWNER}'s pens stay {OWNER}'s (docs/decisions.md) [exact phrase]\n"
        )),
        "{printed}"
    );
    assert_eq!(
        printed
            .matches("D-006 Leftovers go back (docs/decisions.md)")
            .count(),
        1,
        "{printed}"
    );
    assert!(!printed.contains("named by D-009"), "{printed}");
    Ok(())
}

/// Red when a quoted phrase matches only whole: nothing holds "stamp questions parcels bo"; when words
/// outrank an exact phrase: T-0303 holds four of the words, T-0302 two and the phrase; and when stop words count.
#[test]
fn a_quoted_phrase_also_matches_by_its_words_and_an_exact_phrase_ranks_first() -> Outcome
{
    let mut records = Records::new();
    records.task(
        "T-0301",
        "Stamp reviews",
        &[(
            "intake.md",
            &format!("- {OWNER}, 2026-11-05: \"parcels with a stamp go to bo first\".\n"),
        )],
    );
    records.task(
        "T-0302",
        "Courier",
        &[(
            "intake.md",
            &format!("- {OWNER}, 2026-11-06: \"who pays the courier is the shop\".\n"),
        )],
    );
    records.task(
        "T-0303",
        "Neighbours",
        &[(
            "intake.md",
            &format!("- {OWNER}, 2026-11-07: \"a neighbour that is new pays; the courier refunds it\".\n"),
        )],
    );

    assert!(
        first(&records.recalled(&["stamp questions parcels bo"])?).starts_with(&format!(
            "T-0301 Stamp reviews (intake.md) [3 of 4 words]\n    :1 - {OWNER}, 2026-11-05"
        )),
    );
    let printed = records.recalled(&["who pays the courier", "new neighbour"])?;
    assert_eq!(
        printed.lines().step_by(2).collect::<Vec<_>>(),
        [
            "T-0302 Courier (intake.md) [1 of 2 terms, 2 of 4 words]",
            "T-0303 Neighbours (intake.md) [0 of 2 terms, 4 of 4 words]"
        ],
        "{printed}"
    );
    assert_eq!(
        records.recalled(&["the of and"])?,
        format!("none: no record of {OWNER}'s words matches\n")
    );
    Ok(())
}

/// Red when a hit's head line leaves out how much of the search it holds: a row sharing one word with a sentence
/// reads as strong as the exact phrase. A record a bare id names prints none: it is the id's own.
#[test]
fn each_hit_says_how_much_of_the_search_it_holds() -> Outcome {
    let mut records = Records::new();
    let row = records.add(row(
        "2026-11-01",
        "chat:1",
        "paper trays kept by a Clerk",
        "move to a clerk",
    ))?;
    let head = |terms: &[&str]| -> Result<String, Box<dyn Error>> {
        Ok(records
            .recalled(terms)?
            .lines()
            .next()
            .unwrap_or_default()
            .to_owned())
    };

    assert_eq!(
        head(&["paper trays"])?,
        format!("{} [exact phrase]", row.line())
    );
    assert_eq!(
        head(&["spare trays cleaning"])?,
        format!("{} [1 of 3 words]", row.line())
    );
    assert_eq!(
        head(&["paper trays", "cleaning"])?,
        format!("{} [1 of 2 terms, 2 of 3 words]", row.line())
    );
    assert_eq!(
        head(&["by a", "to a", "of a"])?,
        format!("{} [2 of 3 terms]", row.line())
    );
    assert_eq!(head(&["P-0001"])?, row.line());
    Ok(())
}

/// A whole question finds the decision of one line that answers it, though long task files hold more of its words.
/// Break: rank by the count of the words held.
#[test]
fn a_whole_question_finds_the_decision_among_long_files() -> Outcome {
    let mut records = Records::new();
    let chat = "- the night clerks asked which shop should clean a cup before opening\n"
        .repeat(40);
    let intake =
        format!("{chat}- **Source:** {OWNER}, 2026-11-02: \"clean every shop\".\n");
    for task in ["T-0002", "T-0003", "T-0004", "T-0005", "T-0006", "T-0007"] {
        records.task(task, "Shops", &[("intake.md", &intake)]);
        records.add(row(
            "2026-11-03",
            "chat:1",
            "the clerks open the shop early",
            "open early",
        ))?;
    }
    let cups = records.add(row(
        "2026-11-01",
        "chat:2",
        "clerks use the blue cup",
        "the blue one",
    ))?;
    let printed =
        records.recalled(&["Which cup should the night clerks use before opening?"])?;
    assert_eq!(
        printed.lines().next(),
        Some(format!("{} [3 of 5 words]", cups.line()).as_str()),
        "{printed}"
    );
    Ok(())
}

/// Of five records four carry the owner's words and the fifth is the best row without them; where one kind runs out the
/// other fills its place. Break: order both kinds as one, and the short rows without a quote take every place.
#[test]
fn the_fifth_record_is_one_without_the_owners_words() -> Outcome {
    let mut records = Records::new();
    let said: String = (1..=6)
        .map(|day| format!("- {OWNER}, 2026-12-0{day}, on the lift and its long cable: \"grease it on day {day}\".\n"))
        .collect();
    let plan = "| Lift | open |\n| Lift doors | open |\n";
    records.task("T-0003", "Lift", &[("intake.md", &said), ("plan.md", plan)]);
    let files = |limit: usize| -> Result<Vec<String>, Box<dyn Error>> {
        let printed = records.best(limit, &["lift"], false)?;
        let heads = printed.lines().filter(|line| line.starts_with("T-0003"));
        Ok(heads
            .map(|head| {
                if head.contains("plan.md") {
                    "plan"
                } else {
                    "said"
                }
                .to_owned()
            })
            .collect())
    };
    assert_eq!(files(5)?, ["said", "said", "said", "said", "plan"]);
    assert_eq!(
        files(8)?,
        [
            "said", "said", "said", "said", "plan", "said", "said", "plan"
        ]
    );
    Ok(())
}

/// Each form in which the task files quote the owner counts as their words, dated on its line or not, and the day of the
/// heading above prints behind its head; a mention counts as none. A record with the owner's words stands before a better
/// match without them. Breaks: ask each quote for a date; count each quote behind the owner's name; leave the heading's
/// day out.
#[test]
fn a_quote_that_names_the_owner_counts_without_a_date_on_its_line() -> Outcome {
    let dated = format!(", {OWNER} 2026-11-26");
    let answered = "## Q1 Where the oven stands (answered 2026-11-26 13:0x UTC)";
    let by_owner = format!("## {OWNER}'s request (2026-11-26)");
    let undated = "## Q1 Where the oven stands";
    for (heading, line, said, day) in [
        (
            answered,
            format!("- **Answer ({OWNER}):** \"oven by the door\". Must: there."),
            true,
            &*dated,
        ),
        (
            answered,
            format!("{OWNER}: \"oven by the door\""),
            true,
            &dated,
        ),
        (
            answered,
            format!("- **{OWNER}'s words:** \"oven by the door\""),
            true,
            &dated,
        ),
        (
            answered,
            format!("(P-0001, {OWNER} 11:25Z: \"oven by the door\")"),
            true,
            &dated,
        ),
        (
            answered,
            format!("- {OWNER}, 2026-11-27, chat: \"oven by the door\""),
            true,
            "",
        ),
        (
            undated,
            format!("- **Answer ({OWNER}):** \"oven by the door\""),
            true,
            "",
        ),
        (&by_owner, "> oven by the door".to_owned(), true, &dated),
        (
            &by_owner,
            "\"oven by the door\", for both.".to_owned(),
            true,
            &dated,
        ),
        (answered, "> oven by the door".to_owned(), false, ""),
        (
            &by_owner,
            "The lead reads it as an oven by the door.".to_owned(),
            false,
            "",
        ),
        (
            answered,
            format!("It waits for {OWNER}'s \"oven by the door\"."),
            false,
            "",
        ),
        (
            answered,
            format!("Asked {OWNER}. The oven says: \"by the door\""),
            false,
            "",
        ),
        (
            answered,
            format!("Asked {OWNER}; the baker: \"oven by the door\""),
            false,
            "",
        ),
    ] {
        let mut records = Records::new();
        let better = "| Oven by the door | oven |\n";
        let questions = format!("# T-0003 Oven: questions\n\n{heading}\n{line}\n");
        records.task(
            "T-0003",
            "Oven",
            &[("plan.md", better), ("questions.md", &questions)],
        );
        let printed = records.best(1, &["oven", "door", "oven by the door |"], false)?;
        let head = printed.lines().next().unwrap_or_default();
        assert_eq!(head.contains("(questions.md)"), said, "{line}: {printed}");
        if said {
            let title = heading.trim_start_matches("## ");
            let start = format!("T-0003 {title} (questions.md){day} [");
            assert!(head.starts_with(&start), "{line}: {head}");
        }
    }
    Ok(())
}

/// What a meeting says the owner decided is their words, item for item, with the day of the decision, until the next
/// heading; another file's list below such a line is none. Breaks: count the line that names the owner alone; let it
/// reach over the next heading.
#[test]
fn what_the_owner_decided_in_a_meeting_counts_as_their_words() -> Outcome {
    let meeting = format!(
        "## G-0001 The oven\n\n- **Decided** by lead-1 at 2026-11-12.\n\nG-0001 decided by {OWNER} (2026-11-13): draft 4.\n\
         - **Burnt bread:** the baker's risk.\n\n## G-0002 The till\n\n- **Lost coins:** the baker's risk.\n"
    );
    let better = "| Baker's risk: burnt bread, lost coins | baker's risk |\n";
    let first = |file: &str, term: &str| -> Result<String, Box<dyn Error>> {
        let mut records = Records::new();
        records.task("T-0003", "Oven", &[("plan.md", better), (file, &meeting)]);
        let printed = records.best(1, &[term, "baker's risk |"], false)?;
        Ok(printed.lines().next().unwrap_or_default().to_owned())
    };
    let burnt = first("meetings.md", "burnt bread baker's risk")?;
    let head = format!("T-0003 G-0001 The oven (meetings.md), {OWNER} 2026-11-13 [");
    assert!(burnt.starts_with(&head), "{burnt}");
    let lost = first("meetings.md", "lost coins baker's risk")?;
    assert!(!lost.contains("G-0002"), "{lost}");
    let elsewhere = first("discovery.md", "burnt bread baker's risk")?;
    assert!(elsewhere.contains("(plan.md)"), "{elsewhere}");
    Ok(())
}

/// A row is found by its words whatever their endings. Break: compare the words as written.
#[test]
fn a_word_is_found_in_any_of_its_forms() -> Outcome {
    let mut records = Records::new();
    records.task(
        "T-0004",
        "Rota",
        &[("plan.md", "- The clerk's deliveries stopped on Friday.\n")],
    );
    for asked in ["stopping", "stops", "delivery", "clerks"] {
        let printed = records.recalled(&[asked])?;
        assert!(
            printed.starts_with("T-0004 Rota (plan.md)"),
            "{asked}: {printed}"
        );
    }
    Ok(())
}

/// A code block under a table's row is a record of its own. Break: read it as the row's.
#[test]
fn a_code_block_ends_the_table_above_it() -> Outcome {
    let mut records = Records::new();
    let plan =
        "| Ladder | open |\n```sh\nclimb the ladder\n\n# up\n```\n| Rung | open |\n";
    records.task("T-0006", "Shed", &[("plan.md", plan)]);
    let printed = records.recalled(&["ladder"])?;
    assert!(printed.contains("    :1 | Ladder | open |\n"), "{printed}");
    assert!(
        printed.contains("    :2 ```sh climb the ladder # up ```\n"),
        "{printed}"
    );
    let printed = records.recalled(&["rung"])?;
    assert!(printed.contains("    :7 | Rung | open |\n"), "{printed}");
    Ok(())
}

/// A long record prints its first 750 characters in lines of 400 at most, and says how to read the rest; a code block
/// stays in its item, its comment being no heading. Break: print the row as one line, or count the comment as a heading.
#[test]
fn a_long_record_is_cut_and_wrapped() -> Outcome {
    let mut records = Records::new();
    let item = format!(
        "- Ladder: {}\n  ```sh\n  # up\n\n  climb\n  ```\n",
        "one more rung ".repeat(80)
    );
    records.task(
        "T-0005",
        "Shed",
        &[
            ("plan.md", &item),
            ("intake.md", "- Ladder.\n  ```sh\n# up\n\n  climb\n  ```\n"),
        ],
    );
    let printed = records.recalled(&["ladder"])?;
    let lines: Vec<&str> = printed.lines().collect();
    assert_eq!(
        lines[..2],
        [
            "T-0005 Shed (intake.md) [exact phrase]",
            "    :1 - Ladder. ```sh # up climb ```"
        ]
    );
    assert_eq!(lines[2], "T-0005 Shed (plan.md) [exact phrase]");
    assert!(
        lines.iter().all(|line| line.chars().count() <= 400),
        "{printed}"
    );
    let text: usize = lines[3..lines.len() - 1]
        .iter()
        .map(|line| line.trim().chars().count())
        .sum();
    assert!((700..=752).contains(&text), "{text}: {printed}");
    assert!(lines[lines.len() - 2].ends_with('…'), "{printed}");
    assert!(
        lines[lines.len() - 1].starts_with("…: cut there; the whole is `co recall <id>`"),
        "{printed}"
    );
    Ok(())
}

/// A record cut before a later ruling of the owner's names its day, an entry's amendment as well as a row's; one behind
/// which none stands ends in the bare mark. Break: leave the days out of the mark.
#[test]
fn a_cut_names_the_days_the_owner_spoke_behind_it() -> Outcome {
    let mut records = Records::new();
    let rungs = "one more rung ".repeat(80);
    records.docs = format!(
        "# Decisions\n\n- **D-001 The ladder** ({OWNER}, 2026-11-01): \"use the ladder\". {rungs}\n  - **Amended** ({OWNER}, \
         2026-12-04): \"no ladder\". Then ({OWNER}, 2026-12-05): \"a rope\".\n"
    );
    let row = format!("- The ladder stands in the shed. {rungs}\n");
    records.task("T-0001", "Shed", &[("plan.md", &row)]);
    let printed = records.recalled(&["ladder"])?;
    let cuts: Vec<&str> = printed
        .lines()
        .filter_map(|line| line.split_once('…'))
        .map(|cut| cut.1)
        .collect();
    assert_eq!(
        cuts[..2],
        [&format!(", then {OWNER} 2026-12-04, 2026-12-05"), ""],
        "{printed}"
    );
    Ok(())
}

/// How a decision stands prints however long the decision is. Break: cut it with the rest of the line.
#[test]
fn a_cut_decision_still_says_how_it_stands() -> Outcome {
    let mut records = Records::new();
    let settles = "one more rung ".repeat(80);
    let long = row(
        "2026-12-20",
        "~/acme/app/reports/restarts.md:41",
        &settles,
        "take the ladder",
    );
    records.add(long.reach(Reach::of("company".parse()?, Ends::Used)?))?;
    let printed = records.recalled(&["ladder"])?;
    assert!(
        printed.contains("… [the company; over: used] [exact phrase]\n"),
        "{printed}"
    );
    Ok(())
}

/// A decision nobody has sorted yet reaches the task that records it alone. Break: take it for one that reaches
/// everybody.
#[test]
fn an_unsorted_decision_is_its_tasks_alone() -> Outcome {
    let mut records = Records::new();
    records.task("T-0002", "Shed", &[]);
    let source = "~/acme/app/reports/restarts.md:41";
    records
        .add(row("2026-12-20", source, "the key", "behind the clock").task("T-0002"))?;
    let door = row("2026-12-20", source, "the door", "lock it").task("T-0002");
    records.add(door.reach(Reach::of("company".parse()?, Ends::Replaced)?))?;
    records.add(row("2026-12-20", source, "the lamp", "leave it on"))?;
    let shown = records.ledger()?.shown(|task| task != "T-0002");
    let settled: Vec<&str> = shown
        .newest()
        .iter()
        .map(|decision| decision.settles.as_str())
        .collect();
    assert_eq!(settled, ["the door", "the lamp"]);
    Ok(())
}

/// A decision stays over when the one that replaced it is left out. Break: look for its successor among the decisions
/// that are left, and it reads as one that holds.
#[test]
fn a_decision_stays_over_when_its_successor_is_left_out() -> Outcome {
    let mut records = Records::new();
    records.task("T-0002", "Shed", &[]);
    let company = Reach::of("company".parse()?, Ends::Replaced)?;
    let old = records
        .add(row("2026-12-19", "chat:1", "the key", "under the mat").reach(company))?;
    let source = "~/acme/app/reports/restarts.md:41";
    let clock = row("2026-12-20", source, "the key", "behind the clock").task("T-0002");
    let new = records.add(clock.supersedes(old.id))?;
    let shown = records.ledger()?.shown(|task| task != "T-0002");
    assert_eq!(shown.newest(), Vec::<&Decision>::new());
    let hold = shown.hold(&old, &Moment::at(&records, date(2026, 12, 22)));
    assert_eq!(hold, Hold::Over(Over::Replaced(new.id)));
    Ok(())
}

/// A blank term counts for nothing, and a search with none is refused.
#[test]
fn recall_needs_a_term() {
    assert_eq!(
        Recall::new([" ", ""])
            .map(|_| ())
            .map_err(|r| r.to_string()),
        Err("recall needs a term".to_owned())
    );
}

/// Every form `--said` takes writes back as it was read, and prints short in a ledger line.
#[test]
fn each_said_form_writes_back_as_read() -> Outcome {
    for (said, short) in [
        ("2026-11-26", "2026-11-26"),
        ("2026-11-26T23:40", "2026-11-26 23:40"),
        ("2026-11-26T23:40Z", "2026-11-26 23:40"),
        ("2026-11-26T23:40:12Z", "2026-11-26 23:40"),
        ("2026-11-26T23:40:12", "2026-11-26 23:40"),
    ] {
        let read: Said = said.parse()?;
        assert_eq!(
            (read.to_string(), read.short()),
            (said.to_owned(), short.to_owned())
        );
    }
    for said in [
        "2026-11-26T23",
        "2026-11-26T23:40:12.5Z",
        "2026-11-26T24:00",
        "2026-11-26T23:40+00:00",
        " 2026-11-26",
    ] {
        assert!(said.parse::<Said>().is_err(), "{said}");
    }
    Ok(())
}

/// The features of `names`, each of task T-0001.
fn features(names: &[&str]) -> Wanted {
    let named = names
        .iter()
        .map(|name| format!("T-0001/{name}").as_str().into());
    Wanted::Features(named.collect())
}

/// A point keeps its number while the features are written again, and a feature named anew gets the next one. Breaks:
/// number the features by their place in the newest list; or number one that comes back anew.
#[test]
fn a_point_keeps_its_number_when_the_features_are_written_again() -> Outcome {
    let mut records = Records::new();
    records.task("T-0001", "Talk", &[]);
    let mut first = row("2026-12-17", "chat:1", "Talk and files", "Say it once.");
    first.wanted = Some(features(&["Talk", "Files"]));
    let id = records.add(first)?.id;
    assert_eq!(
        records.points(id)?,
        [
            format!("{id}.1 T-0001/Talk: no words of the owner named"),
            format!("{id}.2 T-0001/Files: no words of the owner named"),
        ]
    );

    records.want(id, features(&["Files", "Pages"]))?;
    let numbers = |records: &Records| -> Result<Vec<String>, Box<dyn Error>> {
        let ledger = records.ledger()?;
        let decision = ledger.recorded(id).ok_or("no such decision")?;
        Ok(decision
            .points()
            .iter()
            .map(|point| point.id.to_string())
            .collect())
    };
    assert_eq!(numbers(&records)?, [format!("{id}.2"), format!("{id}.3")]);
    records.want(id, features(&["Pages", "Talk"]))?;
    assert_eq!(numbers(&records)?, [format!("{id}.1"), format!("{id}.3")]);
    Ok(())
}

/// A point holds the part of the owner's line that it answers, as he wrote it, though the member's blanks differ, and
/// that part may stand beyond the words the decision quotes. A part that names no feature of the decision, or words the
/// line does not hold, is refused; a number or a link ends no sentence. Breaks: keep the words as the member typed them;
/// let a part's pieces stand where his words have no blank between them; end a sentence at each `.`; or let a part name
/// any feature.
#[test]
fn a_point_holds_the_owners_words_as_he_said_them() -> Outcome {
    let mut records = Records::new();
    records.task("T-0001", "Talk", &[]);
    let said = "Make it fast.  Then keep it\n small! And tell me in 0.5 s at https://acme.io/a.b today";
    let mut first = row("2026-12-17", "chat:1", "Talk is fast", "Make it fast.");
    first.wanted = Some(features(&["Talk", "Files"]));
    let id = records.add(first)?.id;

    records.answer(
        id,
        features(&["Talk", "Files"]),
        &["Talk=Make it fast.", "T-0001/Files=keep it small"],
        said,
    )?;
    assert_eq!(
        records.points(id)?,
        [
            format!("{id}.1 T-0001/Talk: \"Make it fast.\""),
            format!("{id}.2 T-0001/Files: \"keep it\n small\""),
        ]
    );
    let ledger = records.ledger()?;
    let decision = ledger.recorded(id).ok_or("no such decision")?;
    assert_eq!(
        ledger.untaken(decision, said),
        ["And tell me in 0.5 s at https://acme.io/a.b today"]
    );

    let refused = |records: &mut Records, part: &str| {
        records
            .answer(id, features(&["Talk", "Files"]), &[part], said)
            .map_err(|e| e.to_string())
    };
    assert_eq!(
        refused(&mut records, "Pages=tell me"),
        Err("`Pages` is no one feature that it asks for: name it as its features are named, `T-…/Pages`".to_owned())
    );
    assert_eq!(
        refused(&mut records, "Files=sm all"),
        Err("\"sm all\" for `Files` is not in the owner's words: copy them as he said them".to_owned())
    );
    assert_eq!(
        refused(&mut records, "Talk=make it slow"),
        Err(
            "\"make it slow\" for `Talk` is not in the owner's words: copy them as he said them"
                .to_owned()
        )
    );
    assert_eq!(
        refused(&mut records, "Talk=Make it fast."),
        Err(format!("{id} says so already"))
    );
    Ok(())
}

/// Two decisions from one line of the owner take up its sentences together, and one that comes to ask for nothing gives
/// its words back. Breaks: count the decision's own points alone; or the words kept for a decision that asks for
/// nothing.
#[test]
fn the_points_of_two_decisions_from_one_line_take_it_up_together() -> Outcome {
    let mut records = Records::new();
    records.task("T-0001", "Talk", &[]);
    let said = "Make it fast. Keep it small.";
    let mut first = row("2026-12-17", "chat:1", "Talk is fast", "Make it fast.");
    first.wanted = Some(features(&["Talk"]));
    let fast = records.add(first)?.id;
    let mut second = row("2026-12-17", "chat:1", "Files are small", "Keep it small.");
    second.wanted = Some(features(&["Files"]));
    let small = records.add(second)?.id;
    records.answer(fast, features(&["Talk"]), &["Talk=Make it fast."], said)?;

    let ledger = records.ledger()?;
    let decision = ledger.recorded(small).ok_or("no such decision")?;
    assert_eq!(ledger.untaken(decision, said), ["Keep it small."]);
    records.answer(small, features(&["Files"]), &["Files=Keep it small"], said)?;
    let ledger = records.ledger()?;
    let decision = ledger.recorded(small).ok_or("no such decision")?;
    assert!(ledger.untaken(decision, said).is_empty());

    records.want(fast, Wanted::Nothing)?;
    let ledger = records.ledger()?;
    let decision = ledger.recorded(small).ok_or("no such decision")?;
    assert_eq!(ledger.untaken(decision, said), ["Make it fast."]);
    Ok(())
}

/// A row that names its features alone reads as before, and one with the words they answer gives them. Breaks: require
/// the words in each row.
#[test]
fn a_row_with_or_without_the_owners_words_of_its_features_reads() -> Outcome {
    let added = r#"{"v": 1, "kind": "added", "id": "P-0001", "at": "2026-12-17T10:00:00+00:00", "said": "2026-12-17", "words": "Make it fast.", "settles": "Talk is fast", "source": "chat:1", "wanted": {"features": ["T-0001/Talk"]}}"#;
    let ledger: Ledger = added.parse()?;
    let id: DecisionId = "P-0001".parse()?;
    let decision = ledger.recorded(id).ok_or("no such decision")?;
    assert_eq!(decision.points()[0].words, None);

    let worded = r#"{"v": 1, "kind": "wanted", "id": "P-0001", "wanted": {"features": ["T-0001/Talk"]}, "parts": {"T-0001/Talk": "Make it fast."}, "by": "ada", "at": "2026-12-17T12:00:00+00:00"}"#;
    let ledger: Ledger = format!("{added}\n{worded}").parse()?;
    let decision = ledger.recorded(id).ok_or("no such decision")?;
    assert_eq!(decision.points()[0].words, Some("Make it fast."));
    Ok(())
}

/// The words of a feature that the decision no longer asks for are taken up by no point. Break: count the words kept for
/// every feature it ever named.
#[test]
fn a_dropped_feature_gives_its_words_back() -> Outcome {
    let mut records = Records::new();
    records.task("T-0001", "Talk", &[]);
    let said = "Make it fast. Build each branch.";
    let mut first = row("2026-12-17", "chat:1", "Talk is fast", "Make it fast.");
    first.wanted = Some(features(&["Talk", "Files"]));
    let id = records.add(first)?.id;
    records.answer(
        id,
        features(&["Talk", "Files"]),
        &["Talk=Make it fast.", "Files=Build each branch."],
        said,
    )?;
    records.answer(id, features(&["Talk"]), &[], said)?;
    let ledger = records.ledger()?;
    let decision = ledger.recorded(id).ok_or("no such decision")?;
    assert_eq!(decision.points().len(), 1);
    assert_eq!(ledger.untaken(decision, said), ["Build each branch."]);
    Ok(())
}

/// A few words of a long sentence leave the rest of it to be told, and the few words between two parts are not. Breaks:
/// count a sentence taken up whole by any word of it; or tell each word a part leaves.
#[test]
fn a_few_words_do_not_take_up_a_long_sentence() -> Outcome {
    let mut records = Records::new();
    records.task("T-0001", "Talk", &[]);
    let said = "Store the index for each repo, use it as a base for a branch and apply only the diff";
    let mut first = row("2026-12-17", "chat:1", "An index is stored", said);
    first.wanted = Some(features(&["Talk", "Files"]));
    let id = records.add(first)?.id;
    records.answer(
        id,
        features(&["Talk", "Files"]),
        &["Talk=Store the index", "Files=apply only the diff"],
        said,
    )?;
    let ledger = records.ledger()?;
    let decision = ledger.recorded(id).ok_or("no such decision")?;
    assert_eq!(
        ledger.untaken(decision, said),
        ["for each repo, use it as a base for a branch and"]
    );
    records.answer(
        id,
        features(&["Talk", "Files"]),
        &["Talk=Store the index for each repo, use it as a base for a branch"],
        said,
    )?;
    let ledger = records.ledger()?;
    let decision = ledger.recorded(id).ok_or("no such decision")?;
    assert!(ledger.untaken(decision, said).is_empty());
    Ok(())
}

/// A short demand before the first part of a sentence or after its last is told, and one word there is not. Break: hold
/// those pieces to as many words as one between two parts.
#[test]
fn a_short_demand_at_the_edge_of_a_sentence_is_told() -> Outcome {
    let mut records = Records::new();
    records.task("T-0001", "Talk", &[]);
    let said = "Make it fast and log nothing. Please keep it small";
    let mut first = row("2026-12-17", "chat:1", "Talk is fast", said);
    first.wanted = Some(features(&["Talk", "Files"]));
    let id = records.add(first)?.id;
    records.answer(
        id,
        features(&["Talk", "Files"]),
        &["Talk=Make it fast", "Files=keep it small"],
        said,
    )?;
    let ledger = records.ledger()?;
    let decision = ledger.recorded(id).ok_or("no such decision")?;
    assert_eq!(ledger.untaken(decision, said), ["and log nothing."]);
    Ok(())
}
