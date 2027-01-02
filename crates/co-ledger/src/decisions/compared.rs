//! What the separate reader finds where it holds a row against the owner's words, and what becomes of each finding: a difference,
//! or a word why it is none, which a second person confirms. How a finding stands is computed from the log and never stored.

use std::{
    collections::BTreeMap,
    fmt,
};

use co_core::{
    Approvals,
    At,
    DecisionId,
    DifferenceId,
    FindingId,
    Instead,
    OneLine as _,
    Refusal,
    TaskId,
    company::OWNER,
};
use co_store::{
    WordLack,
    order::Subtask,
    task::Tasks,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Clean as _,
    Decision,
    Difference,
    Ledger,
    Line,
    Reader,
    Row,
    RowText,
    Sentence,
    WordGiven,
    point::found,
    word::{
        Explains,
        On,
    },
};
use crate::{
    log::Version,
    signature::Signature,
};

/// What stands in the place of a finding's words that hold a credential.
const WITHHELD: &str = "the reader's words hold what looks like a credential, so they are not kept: compare this sentence with the row yourself";

/// What stands in the place of a failure's words that hold a credential.
const WITHHELD_WHY: &str = "it gave no answer, and what it said holds what looks like a credential, so it is not kept";
/// How many signs of a failure's words are kept.
const WHY_SIGNS: usize = 300;

/// What a reader says will be otherwise than the owner's words, before anybody knows that they are the owner's.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    /// The owner's sentence, as the reader quotes it.
    pub sentence: String,
    /// What would be otherwise.
    pub otherwise: String,
}

/// A row that was held against an order.
pub struct HeldRow<'h> {
    /// The order.
    pub order: &'h Decision,
    /// What the owner typed there.
    pub typed: &'h str,
    /// The row, as it was read.
    pub row: RowText,
    /// What the reader claims, or why there is no answer.
    pub claims: Result<&'h [Claim], String>,
    /// When it was read.
    pub at: At,
}

/// What a second person says of a finding that was called no difference.
pub struct Second<'s> {
    /// The finding.
    pub finding: FindingId,
    /// Why it may be a difference; none where it is none to them too.
    pub doubt: Option<&'s str>,
    /// Who says it, and when.
    pub signature: Signature<'s>,
}

/// One thing of which the reader says that the row does it otherwise than the owner's words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// Its id.
    pub id: FindingId,
    /// The sentence, as the owner typed it.
    pub sentence: String,
    /// What would be otherwise.
    pub otherwise: String,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (sentence, otherwise) = (self.sentence.one_line(), &self.otherwise);
        write!(f, "{}, \"{sentence}\": {otherwise}", self.id)
    }
}

/// A row held against an order of the owner's. It counts for the text that was read: a changed one is read again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Compared {
    /// The order.
    pub order: DecisionId,
    /// The row, with the text that was read.
    pub row: RowText,
    /// What was found.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub findings: Vec<Finding>,
    /// How many of the reader's claims quote no words that the owner typed there, and are not kept.
    #[serde(default, skip_serializing_if = "is_none")]
    pub unquoted: usize,
    /// Why nobody read it, where the reader gave no answer: the row goes on without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    /// When.
    pub at: At,
}

/// Whether a line of the log leaves `count` out.
fn is_none(count: &usize) -> bool {
    *count == 0
}

impl Compared {
    /// The line of the log that records it.
    pub fn line(&self) -> Line {
        Line {
            v: Version,
            row: Row::Read(Box::new(self.clone())),
        }
    }
}

/// Why a finding is no difference, as whoever answers for the row says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Explained {
    /// The finding.
    pub finding: FindingId,
    /// Why it is none.
    pub why: String,
}

/// That a difference which stood there already says what a finding does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Met {
    /// The finding.
    pub finding: FindingId,
    /// The difference.
    pub difference: DifferenceId,
}

/// What a second person said of a finding that is called no difference.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seconded {
    /// The finding.
    pub finding: FindingId,
    /// Why it may be a difference after all; none where it is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doubt: Option<String>,
    /// Who said so.
    pub by: String,
    /// When.
    pub at: At,
}

impl Seconded {
    /// The line of the log that records it.
    fn line(&self) -> Line {
        Line {
            v: Version,
            row: Row::Seconded(self.clone()),
        }
    }
}

impl Ledger {
    /// Every reading of a row against an order, in the order read.
    pub fn read_rows(&self) -> &[Compared] {
        &self.read
    }

    /// The last reading of `row`, as its text is now, against `order`.
    pub fn reading(&self, order: DecisionId, row: &RowText) -> Option<&Compared> {
        let mut read = self.read.iter().rev();
        read.find(|one| one.order == order && one.row == *row)
    }

    /// The last reading of each row against each order, of those that `is_wanted`, in the order read.
    pub fn readings(&self, is_wanted: impl Fn(&Compared) -> bool) -> Vec<&Compared> {
        let mut last: Vec<&Compared> = Vec::new();
        for one in self.read.iter().filter(|one| is_wanted(one)) {
            last.retain(|held| held.order != one.order || held.row.row != one.row.row);
            last.push(one);
        }
        last
    }

    /// The finding `id`, with the reading that gave it.
    pub fn finding(&self, id: FindingId) -> Option<(&Compared, &Finding)> {
        let found = self.read.iter().flat_map(|read| {
            let findings = read.findings.iter();
            findings.map(move |finding| (read, finding))
        });
        found.into_iter().find(|(_, finding)| finding.id == id)
    }

    fn known_finding(&self, id: FindingId) -> Result<(&Compared, &Finding), Refusal> {
        let found = self.finding(id);
        found.ok_or_else(|| Refusal::new(format!("the reader has no finding {id}")))
    }

    /// The last word that `finding` is no difference, with who gave it.
    pub fn explained(&self, finding: FindingId) -> Option<(&Explained, &str)> {
        let words = self.words_on(finding.order);
        let given = words.flat_map(|word| {
            let same = word.same.iter();
            same.map(|one| (one, word.by.as_str()))
        });
        given.filter(|(one, _)| one.finding == finding).last()
    }

    /// What a second person said of `finding`; none while nobody did.
    pub fn seconded(&self, finding: FindingId) -> Option<&Seconded> {
        self.seconded.iter().find(|one| one.finding == finding)
    }

    /// The findings called no difference that no second person spoke on, each with the task of its row.
    pub fn unseconded(&self) -> BTreeMap<FindingId, &TaskId> {
        let called = self.given.iter().flat_map(|word| &word.same);
        let open = called.filter(|one| self.seconded(one.finding).is_none());
        open.filter_map(|one| {
            let (read, _) = self.finding(one.finding)?;
            Some((one.finding, &read.row.row.task))
        })
        .collect()
    }

    /// The differences that answer `finding`: each given in its place, and each that stood there already and says the same.
    fn answers(&self, finding: FindingId) -> impl Iterator<Item = &Difference> {
        let met = self.words_on(finding.order).flat_map(|word| &word.met);
        let met = met.filter(move |one| one.finding == finding);
        let met = met.filter_map(|one| self.difference(one.difference));
        let given = self.differences(finding.order);
        given
            .filter(move |one| one.finding == Some(finding))
            .chain(met)
    }

    /// The word that the difference `number` of `finding`'s order says what it does, for a word that names `rows`. Refused where the
    /// finding has its answer, where the difference stands on its row neither already nor by this word, and where it is on another
    /// sentence.
    pub(crate) fn meets(
        &self,
        (finding, number): (FindingId, usize),
        rows: &[RowText],
    ) -> Result<Met, Refusal> {
        let (read, found) = self.open_finding(finding)?;
        let difference = self.numbered(finding.order, number)?;
        let (id, row) = (difference.id, &read.row.row);
        let is_named = rows.iter().any(|named| named.row == *row);
        if !is_named && !self.is_on(difference, &read.row) {
            return Err(Refusal::new(format!(
                "{id} does not stand on {row}: name the row too, `--row {row}`, where it is to stand there"
            )));
        }
        let is_same = match &difference.on {
            On::Sentence(on) => on.one_line() == found.sentence.one_line(),
            On::Feature(_) => false,
        };
        if !is_same {
            return Err(Refusal::new(format!(
                "{id} is not on the sentence of {finding}: give the finding as a difference of its own, `--otherwise \"f{0}: <what \
                 comes instead>; why: <why>\"`, or say why {id} covers it, `--same \"f{0}: <why>\"`, which a second person confirms",
                finding.number
            )));
        }
        Ok(Met {
            finding,
            difference: id,
        })
    }

    /// What `finding` leaves for `row` to wait for. Nothing while a difference that answers it stands on the row, and where a second
    /// person confirms that it is none.
    pub fn lack_of(&self, finding: &Finding, row: &RowText) -> Option<WordLack> {
        let id = finding.id;
        if self.answers(id).any(|one| self.is_on(one, row)) {
            return None;
        }
        match self.seconded(id) {
            Some(said) if said.doubt.is_none() => None,
            Some(_) => Some(WordLack::Finding(id)),
            None if self.explained(id).is_some() => Some(WordLack::Unseconded(id)),
            None => Some(WordLack::Finding(id)),
        }
    }

    /// The finding `id` with its reading, where it still waits for its answer.
    pub(crate) fn open_finding(
        &self,
        id: FindingId,
    ) -> Result<(&Compared, &Finding), Refusal> {
        let (read, finding) = self.known_finding(id)?;
        match self.lack_of(finding, &read.row) {
            Some(_) => Ok((read, finding)),
            None => Err(Refusal::new(format!("{id} has its answer already"))),
        }
    }

    /// The word `says` that a finding on `order` is no difference.
    pub(crate) fn explains(
        &self,
        order: DecisionId,
        says: &Explains,
    ) -> Result<Explained, Refusal> {
        let number = says.number;
        let id = FindingId { order, number };
        self.open_finding(id)?;
        if let Some(said) = self.seconded(id) {
            return Err(Refusal::new(format!(
                "{} doubts that {id} is no difference: give it as one, `--otherwise \"f{number}: <what comes instead>; why: <why>\"`",
                said.by
            )));
        }
        Ok(Explained {
            finding: id,
            why: says.why.clone(),
        })
    }

    /// The reading that `held` makes: each claim with the whole sentence that it quotes, or why there is none. A claim on words that
    /// the owner did not type there is dropped.
    pub fn compared(&self, held: HeldRow<'_>, approvals: &Approvals) -> Compared {
        let HeldRow {
            order,
            typed,
            row,
            claims,
            at,
        } = held;
        let sentences = Sentence::all(typed);
        let (claims, failed) = match claims {
            Ok(claims) => (claims, None),
            Err(why) => {
                let why = why.one_line();
                let why = match approvals.clean(&why) {
                    Ok(()) => why.chars().take(WHY_SIGNS).collect(),
                    Err(_) => WITHHELD_WHY.to_owned(),
                };
                (&[][..], Some(why))
            }
        };
        let quoted = claims.iter().filter_map(|claim| {
            found(typed, &claim.sentence)?;
            let holds = |one: &&Sentence<'_>| found(one.text, &claim.sentence).is_some();
            let begins = |one: &&Sentence<'_>| found(&claim.sentence, one.text).is_some();
            let sentence = sentences.iter().find(holds);
            let sentence = sentence.or_else(|| sentences.iter().find(begins))?;
            let otherwise = claim.otherwise.one_line();
            let otherwise = match approvals.clean(&otherwise) {
                Ok(()) => otherwise,
                Err(_) => WITHHELD.to_owned(),
            };
            (!otherwise.is_empty()).then(|| (sentence.text.to_owned(), otherwise))
        });
        let quoted: Vec<(String, String)> = quoted.collect();
        let unquoted = claims.len() - quoted.len();
        let before = self.read.iter().filter(|read| read.order == order.id);
        let before: usize = before.map(|read| read.findings.len()).sum();
        let numbered = (before + 1..).zip(quoted);
        let findings = numbered.map(|(number, (sentence, otherwise))| Finding {
            id: FindingId {
                order: order.id,
                number,
            },
            sentence,
            otherwise,
        });
        Compared {
            order: order.id,
            row,
            findings: findings.collect(),
            unquoted,
            failed,
            at,
        }
    }

    /// The lines that record the word of a `second` person. A doubt puts the finding to the owner as a difference in the reader's words.
    /// Refused where nobody called it none, where it has its answer, and where whoever signs called it so.
    pub fn second(
        &self,
        second: Second<'_>,
        approvals: &Approvals,
    ) -> Result<Vec<Line>, Refusal> {
        let Second {
            finding: id,
            doubt,
            signature: Signature { by, at },
        } = second;
        let (read, finding) = self.open_finding(id)?;
        if let Some(said) = self.seconded(id) {
            return Err(Refusal::new(format!("{} doubted {id} already", said.by)));
        }
        let Some((_, giver)) = self.explained(id) else {
            return Err(Refusal::new(format!(
                "{id} waits for no second person: nobody called it no difference yet"
            )));
        };
        if giver == by {
            return Err(Refusal::new(format!(
                "that {id} is no difference is your own word: a second person confirms it"
            )));
        }
        let doubt = doubt.map(|doubt| doubt.one_line());
        if doubt.as_deref() == Some("") {
            return Err(Refusal::new("say why it may be a difference"));
        }
        approvals.clean(doubt.as_deref().unwrap_or_default())?;
        let said = Seconded {
            finding: id,
            doubt: doubt.clone(),
            by: by.to_owned(),
            at,
        };
        let difference = doubt.map(|why| {
            let instead = Instead {
                proposed: finding.otherwise.clone(),
                why,
            };
            let number = self.differences(id.order).count() + 1;
            let given = WordGiven {
                otherwise: vec![finding.as_difference(
                    DifferenceId {
                        order: id.order,
                        number,
                    },
                    instead,
                    &read.row.row,
                )],
                ..WordGiven::on(id.order, Signature { by, at })
            };
            given.line()
        });
        Ok([said.line()].into_iter().chain(difference).collect())
    }

    /// Who answers for what was found on `row` against `order`: whoever gave the last word on it there, else on the order.
    pub fn writer(&self, order: DecisionId, row: &Subtask) -> Option<&str> {
        let on_row = self.words_on(order).filter(|given| given.is_for(row));
        let last = on_row.last().or_else(|| self.words_on(order).last());
        last.map(|given| given.by.as_str())
    }

    /// Whether `reader` may have `finding`: the texts of its row's task are theirs, and their own text of the message holds its sentence.
    pub fn shows_finding(
        &self,
        finding: &Finding,
        tasks: &(impl Tasks + ?Sized),
        reader: &Reader<'_>,
    ) -> bool {
        let task = self.finding(finding.id).map(|(read, _)| &read.row.row.task);
        if reader.kept_from(task.map(TaskId::as_str)).is_some() {
            return false;
        }
        self.recorded(finding.id.order).is_some_and(|order| {
            let texts = self.texts(order, tasks, reader);
            texts.kept_by.is_none() && found(&texts.text, &finding.sentence).is_some()
        })
    }

    /// What came of `read`, as `reader` may have it: each finding with what was said of it, or why there is no answer. Of a row whose
    /// task's texts are not theirs it names nothing.
    pub fn reading_for(
        &self,
        read: &Compared,
        tasks: &(impl Tasks + ?Sized),
        reader: &Reader<'_>,
    ) -> String {
        let (order, row) = (read.order, &read.row.row);
        if reader.kept_from([row.task.as_str()]).is_some() {
            return format!(
                "What a separate reader says of a row against {order} stays with the members of its task.\n"
            );
        }
        if let Some(why) = &read.failed {
            return format!("No separate reader held {row} against {order}: {why}\n");
        }
        let unquoted = match read.unquoted {
            0 => String::new(),
            count => format!(
                "{count} of what a separate reader found on {row} quotes no words of {OWNER}'s in {order} and is not kept: compare them \
                 yourself\n"
            ),
        };
        if read.findings.is_empty() {
            return match read.unquoted {
                0 => format!(
                    "A separate reader held {row} against {order} and found nothing otherwise.\n"
                ),
                _ => unquoted,
            };
        }
        let found = read.findings.iter();
        let found: String = found
            .map(|one| format!("- {}\n", self.finding_for(one, tasks, reader)))
            .collect();
        format!(
            "What a separate reader found on {row} against {order}:\n{found}{unquoted}"
        )
    }

    /// `finding` with what was said of it, a line each, as `reader` may have them: its id alone where its sentence is not theirs.
    pub fn finding_for(
        &self,
        finding: &Finding,
        tasks: &(impl Tasks + ?Sized),
        reader: &Reader<'_>,
    ) -> String {
        let id = finding.id;
        if !self.shows_finding(finding, tasks, reader) {
            return format!(
                "{id}: it stays with those who may read the words that it is from"
            );
        }
        let mut lines = finding.to_string();
        for one in self.answers(id) {
            lines.push_str(&format!("\n  {} stands in its place", one.id));
        }
        if let Some((Explained { why, .. }, by)) = self.explained(id) {
            lines.push_str(&format!("\n  no difference, says {by}: {why}"));
        }
        if let Some(Seconded { doubt, by, .. }) = self.seconded(id) {
            lines.push_str(&match doubt {
                None => format!("\n  {by} confirms that"),
                Some(why) => format!("\n  {by} doubts that, and {OWNER} is asked: {why}"),
            });
        }
        lines
    }
}

impl Finding {
    /// It as the difference `id` on `row`, where `instead` comes.
    pub(crate) fn as_difference(
        &self,
        id: DifferenceId,
        instead: Instead,
        row: &Subtask,
    ) -> Difference {
        Difference {
            id,
            on: On::Sentence(self.sentence.clone()),
            instead,
            rows: vec![row.clone()],
            not_built: false,
            by: None,
            finding: Some(self.id),
        }
    }
}
