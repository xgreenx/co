//! The live notes by what they say: those a member's roles may see, those nearest to a text, and the topics they answer to.

use std::{
    cmp::Reverse,
    collections::BTreeMap,
};

use co_core::{
    HookRoom,
    NoteId,
};

use crate::terms::Terms;

use super::{
    AnyOf,
    Note,
    Notes,
    Source,
    Standing,
};

/// A live note that shares words with a text.
#[derive(Clone, Debug, PartialEq)]
pub struct Near<'n> {
    /// The note.
    pub note: &'n Standing,
    /// The text's words it holds.
    pub held: usize,
    /// The text's words.
    pub of: usize,
}

/// A question that holds ids and nothing else, such as `P-0001` or `T-0002 D-003`.
struct Ids<'q>(Vec<&'q str>);

impl<'q> Ids<'q> {
    /// The ids of `question`; none when it holds another word, or no word.
    fn of(question: &'q str) -> Option<Ids<'q>> {
        let id = |word: &'q str| {
            let word = word.trim_matches(|c: char| !c.is_alphanumeric());
            let (kind, number) = word.split_once('-')?;
            let lettered =
                kind.len() == 1 && kind.chars().all(|c| c.is_ascii_alphabetic());
            let numbered =
                !number.is_empty() && number.chars().all(|c| c.is_ascii_digit());
            (lettered && numbered).then_some(word)
        };
        let ids: Vec<&str> =
            question.split_whitespace().map(id).collect::<Option<_>>()?;
        (!ids.is_empty()).then_some(Ids(ids))
    }

    /// Whether `word` is one of them.
    fn hold(&self, word: &str) -> bool {
        self.0.iter().any(|id| id.eq_ignore_ascii_case(word))
    }

    /// Whether `standing` is one of them, rests on one or speaks of one.
    fn name(&self, standing: &Standing) -> bool {
        let note = &standing.note;
        let own = [note.id.to_string(), standing.searched()];
        let mut texts = own
            .iter()
            .map(String::as_str)
            .chain(note.form.source.texts());
        let source = match &note.form.source {
            Source::Decision { id } => Some(id.to_string()),
            _ => None,
        };
        let holds = |text: &str| {
            text.split(|c: char| !c.is_alphanumeric() && c != '-')
                .any(|word| self.hold(word))
        };
        texts.any(holds) || source.as_deref().is_some_and(holds)
    }
}

impl Standing {
    /// What a search reads of it: its text, its event's words and its topics.
    pub fn searched(&self) -> String {
        let text = self.note.form.text.to_string();
        let mut parts = vec![text.as_str()];
        if let Some(event) = self.event() {
            let words = event
                .has
                .iter()
                .chain(&event.command)
                .flat_map(AnyOf::forms);
            parts.extend(words.map(String::as_str));
        }
        for topic in self.topics() {
            parts.extend([topic.topic.as_str(), topic.question.as_str()]);
        }
        parts.join(" ")
    }
}

impl Note {
    /// Its places: the repositories it is about, or for one that holds everywhere the place its writer worked in.
    pub fn places(&self) -> impl Iterator<Item = &str> {
        let form = &self.form;
        let learned = form
            .learned_in
            .iter()
            .filter(|_| form.repositories.is_empty());
        form.repositories.iter().chain(learned).map(String::as_str)
    }

    /// Whether a member holding `roles` sees it: a note that names no role is everybody's.
    pub fn is_for<'r>(&self, roles: impl IntoIterator<Item = &'r str>) -> bool {
        let named = &self.form.roles;
        named.is_empty()
            || roles
                .into_iter()
                .any(|role| named.iter().any(|name| name == role))
    }
}

impl Notes {
    /// The live notes that share words with `text`, best first: a word few notes hold
    /// counts more than one many hold, and
    /// of two that hold as much the newer stands first.
    pub fn near(&self, text: &str) -> Vec<Near<'_>> {
        let asked = Terms::of(text);
        let live = self
            .live()
            .map(|note| (note.note.id, note, Terms::of(&note.searched())));
        let near = asked.nearest(live).into_iter();
        near.map(|(held, note)| Near {
            note,
            held,
            of: asked.count(),
        })
        .collect()
    }

    /// The live notes that may answer `question`, those nearest by words first: each holds two of its words, since one
    /// alone, such as `check` or `run`, names no subject, or its only word. Where the
    /// question is only ids, each note is
    /// one of them, rests on one or speaks of one.
    pub fn answering(&self, question: &str) -> Vec<&Standing> {
        match Ids::of(question) {
            Some(ids) => self.live().filter(|standing| ids.name(standing)).collect(),
            None => {
                let near = self.near(question).into_iter();
                near.filter(|near| near.held >= near.of.min(2))
                    .map(|near| near.note)
                    .collect()
            }
        }
    }

    /// Whether `question` holds ids and nothing else.
    pub fn asks_ids(question: &str) -> bool {
        Ids::of(question).is_some()
    }

    /// Whether `question` holds ids and nothing else, that of `note` among them.
    pub fn asks_for(question: &str, note: NoteId) -> bool {
        Ids::of(question).is_some_and(|ids| ids.hold(&note.to_string()))
    }

    /// Whether `question` holds the ids of live notes and nothing else.
    pub fn asks_notes(&self, question: &str) -> bool {
        Ids::of(question).is_some_and(|ids| {
            ids.0.iter().all(|id| {
                self.live()
                    .any(|standing| standing.note.id.to_string().eq_ignore_ascii_case(id))
            })
        })
    }

    /// The topics of the live notes a member holding `roles` may ask, without the sentences of their writers.
    pub fn topics(&self, roles: &[&str]) -> Topics {
        let mut topics = Topics::default();
        for standing in self.live() {
            let mut named = standing.topics().filter(|topic| !topic.is_when());
            if let Some(topic) = named.next()
                && standing.note.is_for(roles.iter().copied())
            {
                *topics.0.entry(topic.topic.clone()).or_default() += 1;
            }
        }
        topics
    }
}

/// What a member can ask the notes: each topic, with the notes it holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Topics(BTreeMap<String, usize>);

impl Topics {
    /// Whether there is nothing to ask.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The topics in the alphabet's order, in at most `room`: where they do not all
    /// fit, those with the fewest notes are
    /// left out and counted at the end.
    pub fn within(&self, mut room: HookRoom) -> String {
        let more = |left: usize| format!(", and {left} more");
        let mut topics: Vec<(&str, usize)> = self
            .0
            .iter()
            .map(|(topic, &notes)| (topic.as_str(), notes))
            .collect();
        room.take(&more(topics.len()));
        topics.sort_by_key(|&(_, notes)| Reverse(notes));
        let mut kept: Vec<&str> = topics
            .iter()
            .map(|&(topic, _)| topic)
            .take_while(|topic| room.take(&format!("{topic}, ")))
            .collect();
        kept.sort_unstable();
        let left = topics.len() - kept.len();
        let named = kept.join(", ");
        match left {
            0 => named,
            left => named + &more(left),
        }
    }
}
