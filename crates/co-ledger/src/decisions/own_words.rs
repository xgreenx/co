//! The owner's whole words behind rows of a task, as whoever designs, builds or reviews them reads it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    ops::Range,
};

use co_core::{
    DecisionId,
    EveryLine as _,
    OneLine as _,
    TaskId,
    WrittenOut,
    company::OWNER,
    pasted,
};
use co_store::task::{
    Task,
    Tasks,
};

use super::{
    Decision,
    Hold,
    Holding,
    Ledger,
    Level,
    Moment,
    Proof,
    Reader,
    RowName,
    message::joined,
    point::found,
};

/// What stands before and after the part that the rows answer.
pub(crate) const MARKS: [&str; 2] = ["⟪", "⟫"];

/// What the owner said that rows of a task answer: each message once, whole, with the decisions that stand on it. First the
/// orders that name the rows or what they build, then those for the whole task. It shows as nothing where there is none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnWords(Vec<Heard>);

/// One message of the owner's.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Heard {
    /// When it was said, as the first decision on it has it.
    said: String,
    proof: Proof,
    /// Whether the log keeps it whole; else its text is a line that somebody copied.
    whole: bool,
    /// The address on the page that opens it, or the line that copies it; none where no message is known.
    link: Option<String>,
    /// What it answers, as each decision on it has it.
    questions: Vec<String>,
    text: String,
    /// What of it stays with a task's members; empty where nothing does.
    left_out: String,
    /// The task with whose members the question stays.
    question_kept_by: Option<TaskId>,
    /// The words of it that the rows answer; none where its orders are for the whole task alone.
    answered: Vec<String>,
    /// Each decision that stands on it and holds, with the line that sums it up.
    decisions: Vec<(DecisionId, String)>,
    /// Each decision on it that is over, with its words and why.
    over: Vec<(DecisionId, String, String)>,
}

/// Whose words are asked for.
#[derive(Clone, Copy)]
pub struct Piece<'p> {
    /// The task.
    pub task: &'p Task,
    /// Its rows.
    pub rows: &'p [RowName],
    /// What they build.
    pub features: &'p BTreeSet<String>,
}

impl Ledger {
    /// The owner's words behind `piece` for `reader`: those of each decision of `holding` for its task, and of each that holds
    /// at `moment` and asks for one of its features.
    pub fn own_words(
        &self,
        piece: Piece<'_>,
        (holding, moment): (&Holding<'_>, &Moment<'_, impl Tasks + ?Sized>),
        tasks: &(impl Tasks + ?Sized),
        reader: &Reader<'_>,
    ) -> OwnWords {
        let mut behind: BTreeMap<DecisionId, (&Decision, Option<Vec<&str>>)> =
            BTreeMap::new();
        for held in holding.for_rows(piece.rows) {
            let Level::Task { rows, .. } = held.reach.level() else {
                continue;
            };
            let named = (!rows.is_empty()).then(Vec::new);
            behind.insert(held.decision.id, (held.decision, named));
        }
        for point in self.points_for(piece.features, moment) {
            let Some(decision) = self.recorded(point.id.decision) else {
                continue;
            };
            let (_, answered) = behind.entry(decision.id).or_insert((decision, None));
            answered.get_or_insert_default().extend(point.words);
        }
        let mut heard: BTreeMap<(String, String), Heard> = BTreeMap::new();
        for (id, (decision, answered)) in &behind {
            let new = self.heard(decision, moment, tasks, reader);
            let (asked, proof) = (new.questions.clone(), new.proof);
            // A reader who has not the whole of it gets the words of each decision on it.
            let key = (self.stands_on(decision), new.text.clone());
            let one = heard.entry(key).or_insert(new);
            // That one decision on it was copied makes the message no less sure.
            if matches!(proof, Proof::Typed(_)) {
                one.proof = proof;
            }
            for question in asked {
                if !one.questions.contains(&question) {
                    one.questions.push(question);
                }
            }
            match answered.as_deref() {
                None => {}
                // Without a part that somebody named, a decision is about the words it quotes.
                Some([]) => one.answered.push(decision.words.clone()),
                Some(parts) => one
                    .answered
                    .extend(parts.iter().map(|&part| part.to_owned())),
            }
            one.decisions.push((*id, decision.settles.clone()));
        }
        let mut heard: Vec<Heard> = heard.into_values().collect();
        heard.sort_by_key(|one| {
            let first = one.decisions.first().map(|(id, _)| *id);
            (one.answered.is_empty(), first)
        });
        OwnWords(heard)
    }

    /// What tells the message that `decision` stands on from every other.
    pub(crate) fn stands_on(&self, decision: &Decision) -> String {
        match (self.message_of(decision), &decision.word) {
            (Some(message), _) => message.id.to_string(),
            (None, Some(word)) => word.id.to_string(),
            // One line of a chat's transcript tells no two messages apart.
            (None, None) if decision.source.task().is_none() => decision.id.to_string(),
            (None, None) => decision.source.to_string(),
        }
    }

    /// The message that `decision` stands on, without what holds of it.
    fn heard(
        &self,
        decision: &Decision,
        moment: &Moment<'_, impl Tasks + ?Sized>,
        tasks: &(impl Tasks + ?Sized),
        reader: &Reader<'_>,
    ) -> Heard {
        let texts = self.texts(decision, tasks, reader);
        let message = self.message_of(decision);
        let said = match (self.entry_of(decision), &decision.word) {
            (Some(message), _) => Some(message.to_string()),
            (None, Some(word)) => Some(word.id.to_string()),
            (None, None) => None,
        };
        let on = message
            .into_iter()
            .flat_map(|message| self.on_message(&message.id));
        let over = on.filter(|other| texts.kept_by.is_none() || other.id == decision.id);
        let over = over.filter_map(|other| match self.hold(other, moment) {
            Hold::Over(why) => {
                Some((other.id, self.words(other, reader), why.to_string()))
            }
            Hold::Holds | Hold::Unsorted => None,
        });
        Heard {
            said: decision.said.short(),
            proof: self.proof(decision),
            whole: (message.is_some() || decision.word.is_some())
                && texts.kept_by.is_none(),
            link: said
                .zip(decision.task.as_deref())
                .map(|(said, of)| format!("#task/{of}/said/{said}")),
            left_out: texts.to_string(),
            question_kept_by: texts.question_kept_by,
            questions: texts.question.into_iter().collect(),
            text: texts.text,
            answered: Vec::new(),
            decisions: Vec::new(),
            over: over.collect(),
        }
    }
}

impl OwnWords {
    /// The text of each message as a reader has it, by which a conversation's own list of what it holds knows it again.
    pub fn bodies(&self) -> Vec<String> {
        self.0.iter().map(Heard::body).collect()
    }

    /// It for a conversation that holds the messages `has` already, in at most `room` characters: of a message that it has,
    /// the part to answer and its summaries stand alone, one without such a part is only named, and so is what has no room, with
    /// the command that prints it.
    pub fn told<'w>(&'w self, has: &'w BTreeSet<String>, room: usize) -> ToldWords<'w> {
        ToldWords {
            heard: &self.0,
            has,
            room,
        }
    }
}

/// The owner's words as one output tells them.
pub struct ToldWords<'w> {
    heard: &'w [Heard],
    has: &'w BTreeSet<String>,
    room: usize,
}

impl ToldWords<'_> {
    /// What becomes of each message.
    fn parts(&self) -> Parts<'_> {
        let mut used = 0;
        let mut parts = Parts::default();
        for heard in self.heard {
            let is_held = self.has.contains(&heard.body());
            if is_held && heard.answered.is_empty() && heard.over.is_empty() {
                parts.held.extend(heard.decisions.iter().map(|(id, _)| *id));
                continue;
            }
            let text = match is_held {
                true => heard.again(),
                false => heard.to_string(),
            };
            let length = text.chars().count();
            match used + length <= self.room {
                true => {
                    used += length;
                    parts.told.push((heard, text));
                }
                false => parts
                    .left
                    .extend(heard.decisions.first().map(|(id, _)| *id)),
            }
        }
        parts
    }

    /// The bodies that stand in it, for the conversation's list of what it holds.
    pub fn bodies(&self) -> Vec<String> {
        let parts = self.parts();
        parts.told.iter().map(|(heard, _)| heard.body()).collect()
    }
}

/// What one output does with each message.
#[derive(Default)]
struct Parts<'w> {
    /// Each that stands in it, as it is printed.
    told: Vec<(&'w Heard, String)>,
    /// The decisions of those for the whole task that the conversation holds.
    held: Vec<DecisionId>,
    /// A decision of each that has no room.
    left: Vec<DecisionId>,
}

impl fmt::Display for ToldWords<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Parts { told, held, left } = self.parts();
        if told.is_empty() && held.is_empty() && left.is_empty() {
            return Ok(());
        }
        let [before, after] = MARKS;
        writeln!(
            f,
            "**What {OWNER} said.** These words decide; a summary is somebody else's. {before}What this is to answer{after} \
             stands between the marks. An order without marks is for the whole task: see whether it touches this."
        )?;
        for (_, text) in told {
            f.write_str(&text)?;
        }
        if !held.is_empty() {
            let held: Vec<String> = held.iter().map(DecisionId::to_string).collect();
            writeln!(
                f,
                "For the whole task, and in this conversation already: {}",
                held.join(", ")
            )?;
        }
        if !left.is_empty() {
            let shows = left.iter().map(|id| format!("`co decision show {id}`"));
            writeln!(
                f,
                "{} more had no room here. Read them now, a call for each, side by side: {}",
                left.len(),
                shows.collect::<Vec<_>>().join(", ")
            )?;
        }
        Ok(())
    }
}

impl Heard {
    /// The questions and the message alone, without what depends on who asks for which rows.
    fn body(&self) -> String {
        let Heard {
            said,
            questions,
            text,
            left_out,
            ..
        } = self;
        format!("{said}\n{}\n{text}\n{left_out}", questions.join("\n"))
    }

    /// Where the answered words stand in `text`, in its order.
    fn answered(&self, text: &str) -> Vec<Range<usize>> {
        // What was pasted is not the owner's, though it may hold the same words.
        let own = pasted::blanked(text);
        let places = self.answered.iter().filter_map(|words| found(&own, words));
        joined(places.collect())
    }

    /// `text` with the answered words between [`MARKS`].
    fn marked(&self, text: &str) -> String {
        let [before, after] = MARKS;
        let mut marked = text.to_owned();
        for Range { start, end } in self.answered(text).into_iter().rev() {
            marked.insert_str(end, after);
            marked.insert_str(start, before);
        }
        marked
    }

    /// Its first line: when it was said, how sure that is, and where it stands.
    fn head(&self) -> String {
        let Heard {
            said,
            proof,
            whole,
            link,
            left_out,
            ..
        } = self;
        let mut head = format!("- {said}, {proof}");
        if let Some(link) = link {
            head += &format!(", `{link}` on the page");
        }
        match (whole, left_out.is_empty()) {
            (true, _) => head += ", in full",
            (false, true) => head += ", a copied line",
            (false, false) => head += &format!(", the recorded part: {left_out}"),
        }
        head
    }

    /// What depends on the rows: the summaries, and what of it is over.
    fn decided(&self, f: &mut String) {
        for (id, settles) in &self.decisions {
            *f += &format!("  Summary {id}: {settles}\n");
        }
        for (id, words, why) in &self.over {
            *f += &format!(
                "  Over, {why}: {id} on \"{}\"\n",
                WrittenOut(&words.one_line())
            );
        }
    }

    /// It for a conversation that holds it already.
    fn again(&self) -> String {
        let mut text =
            format!("{}: it stands in this conversation already.\n", self.head());
        let [before, after] = MARKS;
        for place in self.answered(&self.text) {
            for line in self.text[place].every_line() {
                text += &format!("  > {before}{}{after}\n", WrittenOut(line));
            }
        }
        self.decided(&mut text);
        text
    }
}

impl fmt::Display for Heard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut told = format!("{}:\n", self.head());
        for question in &self.questions {
            told += "  Asked by us:\n";
            for line in question.every_line() {
                told += &format!("  | {}\n", WrittenOut(line));
            }
        }
        if let Some(task) = &self.question_kept_by {
            told += &format!("  What was asked stays with the members of {task}.\n");
        }
        let (text, longer) = pasted::by_first_lines(&self.marked(&self.text));
        for line in text.every_line() {
            told += &format!("  > {}\n", WrittenOut(line));
        }
        if let Some((id, _)) = self.decisions.first().filter(|_| longer > 0) {
            told +=
                &format!("  What was pasted stands whole in `co decision show {id}`.\n");
        }
        self.decided(&mut told);
        f.write_str(&told)
    }
}
