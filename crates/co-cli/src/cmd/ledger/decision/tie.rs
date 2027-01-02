//! `co decision tie`: the message behind each decision that was recorded from a copy of the owner's words, and the manager's
//! reading of those that say more than their copy.

use std::{
    collections::{
        BTreeMap,
        HashMap,
    },
    fmt,
    fs::{
        self,
        DirBuilder,
        OpenOptions,
    },
    io::Write as _,
    os::unix::fs::{
        DirBuilderExt as _,
        OpenOptionsExt as _,
    },
    path::{
        Path,
        PathBuf,
    },
    str::FromStr,
    time::{
        Duration,
        Instant,
    },
};

use clap::{
    ArgGroup,
    Args,
};
use co_core::{
    Approvals,
    At,
    ClosedTasks,
    DecisionId,
    Refusal,
    TaskId,
    company::OWNER,
};
use co_ledger::{
    Signature,
    decisions::{
        Cuts as _,
        Decision,
        EntryId,
        Hold,
        Kept,
        Ledger,
        Line,
        Message,
        Moment,
        Reader,
        Tie,
    },
};
use co_store::store::ReadStore;
use co_sys::OwnFolder as _;
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Keep,
    KeptWords,
};
use crate::cmd::{
    daemon::chat::Chat,
    ledger::Pen,
};

/// How many characters a file of messages to read holds at most, but for one message that is longer: some 10,000 tokens.
const PART: usize = 40_000;

/// What the answer to a message says that the order was not copied from.
const WRONG: &str = "wrong message";

/// `co decision tie`.
#[derive(Debug, Args)]
#[command(group(ArgGroup::new("does").required(true).args(["to", "dry_run", "read"])))]
pub struct DecisionTie {
    /// Tie each, and write the messages that say more than their copy into this new folder, in parts that are answered one by
    /// one. You alone may read it, so it lies outside the store.
    #[arg(long, value_name = "FOLDER")]
    pub to: Option<PathBuf>,
    /// Count what it would tie, and write nothing.
    #[arg(long)]
    pub dry_run: bool,
    /// Keep the messages whole that this part answers; one without an answer stays as it is. It may be read again with more
    /// answers.
    #[arg(long, value_name = "PART")]
    pub read: Option<PathBuf>,
}

/// A part: messages for the manager to read.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    message: Vec<ToRead>,
}

/// A message that says more than the lines that copy it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ToRead {
    id: EntryId,
    sent: At,
    /// The decisions that stand on it.
    decisions: Vec<DecisionId>,
    /// What the manager says of it; empty until then.
    answer: Vec<Answer>,
    /// Its text, what the copies lack between marks.
    text: String,
}

/// What a manager who read a message says of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
enum Answer {
    /// What of it is not for every member.
    Keep(Keep),
    /// The decisions were not copied from it.
    Wrong,
}

impl FromStr for Answer {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<Answer, Refusal> {
        match text {
            WRONG => Ok(Answer::Wrong),
            keep => keep.parse().map(Answer::Keep),
        }
    }
}

impl fmt::Display for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Answer::Keep(keep) => keep.fmt(f),
            Answer::Wrong => f.write_str(WRONG),
        }
    }
}

co_core::as_text!(Answer);

/// What a part answers of one message.
enum Said {
    /// It is kept whole, and these words of it are not for every member.
    Whole(Vec<KeptWords>),
    /// It is the wrong one.
    Wrong,
}

impl ToRead {
    /// Its answer; none where it has none yet. Refused where one contradicts another.
    fn said(&self) -> Result<Option<Said>, Refusal> {
        let mut words = Vec::new();
        for answer in &self.answer {
            match answer {
                Answer::Keep(Keep::Words(kept)) => words.push(kept.clone()),
                Answer::Keep(Keep::Nothing) | Answer::Wrong if self.answer.len() > 1 => {
                    return Err(Refusal::new(format!(
                        "{}: `{answer}` stands alone in an answer",
                        self.id
                    )));
                }
                Answer::Keep(Keep::Nothing) => {}
                Answer::Wrong => return Ok(Some(Said::Wrong)),
            }
        }
        Ok((!self.answer.is_empty()).then_some(Said::Whole(words)))
    }

    /// `message`, which it is, as the log is to keep it: with `words` marked as those of members of `closed` tasks, beside the
    /// marks that it has there. Refused where the message is not what was read here, or still speaks of a closed task outside
    /// of them.
    fn whole(
        &self,
        message: Option<&Message>,
        (words, closed): (&[KeptWords], &ClosedTasks),
        ledger: &Ledger,
        approvals: &Approvals,
    ) -> Result<Message, Refusal> {
        let id = &self.id;
        let stands = |decision: &DecisionId| {
            let decision = ledger.recorded(*decision);
            decision.is_some_and(|decision| ledger.entry_of(decision) == Some(id))
        };
        if !self.decisions.iter().all(stands) {
            return Err(Refusal::new(format!(
                "{id}: a decision that the part names is not tied to it"
            )));
        }
        let mut message = message.cloned().ok_or_else(|| {
            Refusal::new(format!("{id} is not in your conversations any more"))
        })?;
        if !message.is_whole_in(&self.text) {
            return Err(Refusal::new(format!(
                "{id}: its text is not the one of the part, so nobody read what would be kept: write the parts anew"
            )));
        }
        for KeptWords { task, words } in words {
            if closed.named(task.as_str()).is_none() {
                return Err(Refusal::new(format!(
                    "{id}: every member reads the texts of {task}, so words named with it would stay with nobody"
                )));
            }
            let kept = Kept::of(task, words, &message.text).ok_or_else(|| {
                Refusal::new(format!(
                    "{id} does not hold {words:?}: copy the words as they stand there, without the marks"
                ))
            })?;
            message.kept.push(kept);
        }
        let message = ledger.kept(message, approvals)?;
        let unmarked = |task: TaskId| {
            Refusal::new(format!(
                "{id} speaks of {task}, whose texts stay with its members: answer with those words, \"{task}=<words>\""
            ))
        };
        let anybody = Reader::anybody(closed.clone());
        anybody
            .reads(&message.text, &message.kept)
            .map_err(unmarked)?;
        Ok(message)
    }
}

/// What became of the decisions whose message was looked for.
struct Found {
    /// How many were copied and had no message yet.
    asked: usize,
    /// How many of them were tied to one.
    tied: usize,
    /// How many of these say all that their message does.
    whole: usize,
    /// How many messages a manager is to read: they say more than the copies of decisions that hold, or are kept already.
    to_read: usize,
    /// The parts that hold these; empty where nothing was written.
    parts: Vec<PathBuf>,
    is_dry: bool,
    took: Duration,
}

/// What the answers of a part did.
struct Answered {
    /// How many messages the log keeps whole by it, or with more marks.
    kept: usize,
    /// The decisions whose message is the wrong one.
    wrong: Vec<DecisionId>,
    /// How many messages have no answer yet.
    open: usize,
}

impl DecisionTie {
    /// Ties the copied decisions to the messages of `chat`, or takes the answers of a part, the caller checked as the manager
    /// first. The conversations are read before the store is locked.
    pub fn run(
        self,
        office: &Pen<'_>,
        chat: impl FnOnce() -> Result<Chat, Refusal>,
    ) -> Result<String, Refusal> {
        office.managers("the decision ledger belongs")?;
        let chat = chat()?;
        match &self.read {
            Some(part) => Ok(DecisionTie::read(part, office, &chat)?.to_string()),
            None => Ok(DecisionTie::find(self.to.as_deref(), office, &chat)?.to_string()),
        }
    }

    /// Ties each, and writes the messages to read into the folder `to`; without it, counts alone.
    fn find(to: Option<&Path>, office: &Pen<'_>, chat: &Chat) -> Result<Found, Refusal> {
        let began = Instant::now();
        let store = office.office.store;
        if let Some(to) = to {
            DecisionTie::outside(to, store.root())?;
        }
        let ledger = Ledger::of(store)?;
        let copies = Copies::of(&ledger, office);
        let copied = ledger.copied();
        let asked: Vec<_> = copied
            .iter()
            .map(|decision| (decision.said, decision.words.as_str()))
            .collect();
        let messages = chat.of_copies(&asked)?;
        let found = copied
            .iter()
            .zip(messages)
            .filter_map(|(decision, message)| {
                Some((decision.id, Tie::of(&message?, &copies.all(&[*decision]))))
            });
        let found: Vec<(DecisionId, Tie)> = found.collect();

        let moment = Moment::at(store, office.today());
        let holds = |id: DecisionId| {
            let decision = ledger.recorded(id)?;
            let is_over = matches!(ledger.hold(decision, &moment), Hold::Over(_));
            (!is_over).then_some(decision)
        };
        let before = ledger.shortened().map(|(decision, tie)| (decision.id, tie));
        let new = found.iter().map(|(id, tie)| (*id, tie));
        let mut short: BTreeMap<(At, EntryId), Vec<&Decision>> = BTreeMap::new();
        // What the log keeps already shows at once, so the manager sees whether the decision belongs to it.
        let new = new.filter(|(_, tie)| tie.longer > 0 || ledger.keeps(&tie.message));
        for (id, tie) in before.chain(new) {
            let of = (tie.sent, tie.message.clone());
            short.entry(of).or_default().extend(holds(id));
        }
        short.retain(|_, decisions| !decisions.is_empty());
        let mut done = Found {
            asked: copied.len(),
            tied: found.len(),
            whole: found.iter().filter(|(_, tie)| tie.longer == 0).count(),
            to_read: short.len(),
            parts: Vec::new(),
            is_dry: to.is_none(),
            took: Duration::ZERO,
        };
        if let Some(to) = to {
            let ids = short.keys().map(|(_, id)| id.to_string()).collect();
            let texts = DecisionTie::cut(chat.named(&ids)?, office);
            let to_read = short.into_iter().filter_map(|((sent, id), decisions)| {
                let Some(message) = texts.get(&id.to_string()) else {
                    tracing::warn!(%id, "co decision tie: a tied message is not in the conversations any more");
                    return None;
                };
                Some(ToRead {
                    id,
                    sent,
                    decisions: decisions.iter().map(|decision| decision.id).collect(),
                    answer: Vec::new(),
                    text: message.beyond(&copies.all(&decisions)),
                })
            });
            done.parts = Part::write(to_read.collect(), to)?;
            let tied = office.store.write(|write| {
                office.managers("the decision ledger belongs")?;
                let by = office.caller()?;
                let ledger = Ledger::of(write)?;
                let signature = || Signature {
                    by: &by,
                    at: office.now,
                };
                let lines = found
                    .iter()
                    .filter_map(|(id, tie)| ledger.tie(*id, tie.clone(), signature()));
                let lines: Vec<Line> = lines.collect();
                write.add_rows(&lines, "decisions tied to their messages")?;
                // The marks of a kept message hide words of a decision from now on.
                let kept = found.iter().filter(|(_, tie)| ledger.keeps(&tie.message));
                office.hide_cited(write, kept.clone().map(|(_, tie)| &tie.message))?;
                let kept = kept.filter_map(|(id, _)| ledger.recorded(*id));
                office.print_pages(write, kept)
            });
            if tied.is_err() && !done.parts.is_empty() {
                // Nothing is tied to what they hold.
                to.remove_own().map_err(|error| {
                    Refusal::new(format!("{}: {error}", to.display()))
                })?;
            }
            tied?;
        }
        done.took = began.elapsed();
        Ok(done)
    }

    /// Takes the answers of `part`: all of them or, where one is refused, none.
    fn read(part: &Path, office: &Pen<'_>, chat: &Chat) -> Result<Answered, Refusal> {
        let text = fs::read_to_string(part)
            .map_err(|error| Refusal::new(format!("{}: {error}", part.display())))?;
        let part: Part = toml::from_str(&text)
            .map_err(|error| Refusal::new(format!("{}: {error}", part.display())))?;
        let mut open = 0;
        let mut answers = Vec::new();
        for one in &part.message {
            match one.said()? {
                Some(said) => answers.push((one, said)),
                None => open += 1,
            }
        }
        let ids = answers.iter().map(|(one, _)| one.id.to_string()).collect();
        let messages = DecisionTie::cut(chat.named(&ids)?, office);
        let closed = office.build.closed_tasks().map_err(Refusal::of)?;
        let approvals = &office.config.approvals;
        office.store.write(|write| {
            office.managers("the decision ledger belongs")?;
            let by = office.caller()?;
            let ledger = Ledger::of(write)?;
            // The store may run this again, so it counts from nothing.
            let mut done = Answered {
                kept: 0,
                wrong: Vec::new(),
                open,
            };
            let mut lines = Vec::new();
            for (one, said) in &answers {
                let signature = Signature {
                    by: &by,
                    at: office.now,
                };
                match said {
                    Said::Wrong => {
                        let untied = ledger.untie(&one.id, signature).into_iter();
                        let (decisions, ends): (Vec<_>, Vec<_>) = untied.unzip();
                        done.wrong.extend(decisions);
                        lines.extend(ends);
                    }
                    Said::Whole(words) => {
                        let message = messages.get(&one.id.to_string());
                        let whole =
                            one.whole(message, (words, &closed), &ledger, approvals)?;
                        let line = ledger.keep(&whole);
                        done.kept += usize::from(line.is_some());
                        lines.extend(line);
                    }
                }
            }
            write.add_rows(&lines, "messages behind decisions")?;
            office.end_marked(write, &ledger)?;
            office.hide_cited(write, answers.iter().map(|(one, _)| &one.id))?;
            let on = answers
                .iter()
                .flat_map(|(one, _)| ledger.on_message(&one.id));
            office.print_pages(write, on)?;
            Ok::<_, Refusal>(done)
        })
    }

    /// Refused where the new folder `to` would stand in the store below `root`, which every member reads.
    fn outside(to: &Path, root: &Path) -> Result<(), Refusal> {
        let at = |error| Refusal::new(format!("{}: {error}", to.display()));
        let above = match to.parent() {
            Some(above) if above != Path::new("") => above,
            _ => Path::new("."),
        };
        let above = above.canonicalize().map_err(at)?;
        match above.starts_with(root.canonicalize().map_err(Refusal::of)?) {
            true => Err(Refusal::new(format!(
                "{} lies in the store, which every member reads: name a folder outside",
                to.display()
            ))),
            false => Ok(()),
        }
    }

    /// `messages` without the credentials in them.
    fn cut(
        mut messages: HashMap<String, Message>,
        office: &Pen<'_>,
    ) -> HashMap<String, Message> {
        for message in messages.values_mut() {
            message.text = office.config.approvals.cut(&message.text);
        }
        messages
    }
}

/// What decisions copied of their messages. Each file that they cite is read once.
struct Copies<'c> {
    ledger: &'c Ledger,
    store: &'c ReadStore,
    owner: Reader<'static>,
}

impl<'c> Copies<'c> {
    fn of(ledger: &'c Ledger, office: &'c Pen<'_>) -> Copies<'c> {
        Copies {
            ledger,
            store: office.office.store,
            owner: Reader::owner(),
        }
    }

    /// The line that each of `decisions` cites, and its own words.
    fn all(&self, decisions: &[&Decision]) -> Vec<String> {
        let copies = decisions.iter().flat_map(|decision| {
            let line = self.ledger.texts(decision, self.store, &self.owner).text;
            [line, decision.words.clone()]
        });
        copies.collect()
    }
}

impl Part {
    /// What stands above the messages.
    const HEAD: &str = "\
# Messages that say more than the lines that copy them. What the lines lack stands between ⟪ and ⟫.
# Write into each `answer` one of these, then run `co decision tie --read <this file>`:
#   [\"none\"]                            every member may read all of it
#   [\"T-0001=<words>\", …]              these words, without the marks, stay with the members of that closed task
#   [\"wrong message\"]                   the decisions were not copied from it
# Where you can't tell whether words are private, they are.
# An empty answer leaves the message as it is. Words that were marked once stay marked.
";

    /// Writes `messages` in parts into the new folder `to`, which this account alone may open. No message, no folder.
    fn write(messages: Vec<ToRead>, to: &Path) -> Result<Vec<PathBuf>, Refusal> {
        let at =
            |error: std::io::Error| Refusal::new(format!("{}: {error}", to.display()));
        if messages.is_empty() {
            return Ok(Vec::new());
        }
        DirBuilder::new().mode(0o700).create(to).map_err(at)?;
        let mut parts = vec![Part::default()];
        let mut room = PART;
        for message in messages {
            let length = message.text.chars().count();
            if length > room && parts.last().is_some_and(|part| !part.message.is_empty())
            {
                parts.push(Part::default());
                room = PART;
            }
            room = room.saturating_sub(length);
            if let Some(part) = parts.last_mut() {
                part.message.push(message);
            }
        }
        let mut paths = Vec::new();
        for (n, part) in (1..).zip(parts) {
            let path = to.join(format!("part-{n:02}.toml"));
            let text = toml::to_string_pretty(&part).map_err(Refusal::of)?;
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)
                .map_err(at)?;
            file.write_all(format!("{}\n{text}", Part::HEAD).as_bytes())
                .map_err(at)?;
            paths.push(path);
        }
        Ok(paths)
    }
}

impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Found {
            asked,
            tied,
            whole,
            to_read,
            parts,
            is_dry,
            took,
        } = self;
        if *is_dry {
            writeln!(f, "Nothing is written. It would be so:")?;
        }
        writeln!(f, "{asked} copied decisions had no message.")?;
        writeln!(
            f,
            "{tied} are tied to the one that holds their words; the line of {whole} says all of it."
        )?;
        writeln!(
            f,
            "{} stay not proven: no message of their time holds their words, or several do.",
            asked - tied
        )?;
        writeln!(
            f,
            "{to_read} messages are to read: they say more than the lines of decisions that hold, or are kept already."
        )?;
        for part in parts {
            writeln!(f, "  {}", part.display())?;
        }
        if !parts.is_empty() {
            writeln!(
                f,
                "Read each part, write what {OWNER} said for some alone into its answers, and run `co decision tie --read <part>`."
            )?;
        }
        writeln!(f, "It took {:.1} s.", took.as_secs_f64())
    }
}

impl fmt::Display for Answered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Answered { kept, wrong, open } = self;
        writeln!(
            f,
            "{kept} messages are kept whole, or with more words marked."
        )?;
        if !wrong.is_empty() {
            let wrong: Vec<String> = wrong.iter().map(ToString::to_string).collect();
            writeln!(f, "Not proven again, by your word: {}", wrong.join(", "))?;
        }
        writeln!(f, "{open} have no answer yet.")
    }
}
