//! What a team lead sends a coworker whose request is reviewed: a draft of all that is owed to them, which the lead edits, and the
//! comment that comes of it.

use std::{
    fmt,
    ops,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    ClosedPaths,
    Home,
    OwedEnd,
    OwedEnded,
    OwedItem,
    PullRequestRef,
    Refusal,
    RoleKey,
    Sha,
    Tags,
};
use co_github::Spoken;
use co_store::task::{
    Task,
    owed::{
        About,
        Kept,
        Owed,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::form::Form;

/// What a lead does with each entry of a draft.
pub const ENTRY: &str = "`text` goes out as it stands there: change what you like. An entry that is not to go out gets one of these in \
     place of its text: `posted`, the link of the comment that told it already; `kept`, how you told the author another way, or why \
     not; `needs_none`, why their words need no answer. `answer` is \
     what the reviewer answers them. Take an entry out, and it is owed as before.";

/// The draft of a comment for the coworker who opened a request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplyForm {
    /// The request.
    pub request: PullRequestRef,
    /// The commit that it is of.
    pub head: Sha,
    /// Whether the request merged or closed: what we found is for a next change then.
    #[serde(default, skip_serializing_if = "ops::Not::not")]
    is_over: bool,
    /// What the comment begins with; nothing where it is empty.
    #[serde(default)]
    opening: String,
    entries: Vec<Entry>,
    /// Each item that stood in it once: any other one is new to its lead.
    shown: Vec<OwedItem>,
    /// How many items are owed that its lead took out.
    #[serde(skip)]
    left_out: usize,
}

/// One item of a draft.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    /// What it is, for `co`.
    item: OwedItem,
    /// Whose finding it is, or whose finding the words are about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    role: Option<RoleKey>,
    kind: EntryKind,
    /// Where it stands: the place of the finding, or the page of the words.
    at: String,
    /// What the finding or the words say, for who reads the draft.
    says: String,
    /// Why it stays with us; none for one that goes out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stays: Option<Stays>,
    /// What goes out.
    #[serde(default)]
    text: String,
    #[serde(default)]
    posted: String,
    #[serde(default)]
    kept: String,
    #[serde(default)]
    needs_none: String,
    /// What the reviewer whose finding the words are about answers them, for who reads the draft.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    answer: String,
}

/// What an entry tells the author.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum EntryKind {
    /// A finding that the merge waits for.
    Now,
    /// One that it does not wait for.
    Beside,
    /// One that we no longer ask for.
    TakenBack,
    /// An answer to their words.
    Answer,
}

impl EntryKind {
    /// What stands above the entries of its kind in the comment on a request that `is_over` or goes on.
    fn heading(self, is_over: bool) -> &'static str {
        match self {
            EntryKind::Now | EntryKind::Beside if is_over => "**For a next change:**",
            EntryKind::Now => "**The merge waits for these:**",
            EntryKind::Beside => "**The merge does not wait for these:**",
            EntryKind::TakenBack => "**No longer needed:**",
            EntryKind::Answer => "**Answers:**",
        }
    }
}

/// Why an entry stays with us.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Stays {
    /// Its reviewer or a decision says so, or it stayed off the request before: no lead lets it out.
    Closed,
    /// Its reviewer was not asked: the lead writes `yes` here where it may go out.
    Unsaid,
    /// The lead let it out.
    Yes,
}

/// What a filled-in draft comes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sends {
    /// What the comment tells; empty where none goes out.
    pub items: Vec<OwedItem>,
    /// Those of them that nobody but the lead said may go out.
    pub let_out: Vec<OwedItem>,
    /// The comment.
    pub text: String,
    /// The ends that the lead gives without a word there.
    pub ends: Vec<OwedEnded>,
}

/// Where an entry of a draft lacks something.
struct Lacks<'e> {
    entry: &'e Entry,
    why: &'static str,
}

impl fmt::Display for Lacks<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "- {}: {}", self.entry.at, self.why)
    }
}

impl Entry {
    /// The entry of `owed` on `request`, where `closed` lists what decisions close and `task` holds the reviewers' answers.
    fn of(
        owed: &Owed,
        (task, request): (&Task, &PullRequestRef),
        closed: &[ClosedPaths],
    ) -> Entry {
        let (kind, at, says) = match &owed.about {
            About::Finding(tags) => {
                let kind = match owed.is_for_the_merge() {
                    true => EntryKind::Now,
                    false => EntryKind::Beside,
                };
                (kind, tags.place.clone(), tags.text.clone())
            }
            About::StillOpen(tags, _) => {
                (EntryKind::Now, tags.place.clone(), tags.text.clone())
            }
            About::TakenBack(tags, ..) => {
                (EntryKind::TakenBack, tags.place.clone(), tags.text.clone())
            }
            About::Word(word) => (
                EntryKind::Answer,
                word.note.url.clone(),
                word.note.text.clone(),
            ),
        };
        let stays = owed.kept(&request.repo, closed).map(|why| match why {
            Kept::Marked(_) | Kept::Closed(_) | Kept::Apart => Stays::Closed,
            Kept::Unsaid => Stays::Unsaid,
        });
        let text = match &owed.about {
            _ if stays == Some(Stays::Closed) => String::new(),
            About::Finding(tags) => tags.text.trim().to_owned(),
            About::StillOpen(tags, _) => format!("Still open: {}", tags.text.trim()),
            About::TakenBack(_, why, _) => why.trim().to_owned(),
            About::Word(_) => {
                let answer = task.word_answer(request, &owed.item);
                answer.unwrap_or_default().trim().to_owned()
            }
        };
        let answer = match kind {
            EntryKind::Answer => text.clone(),
            EntryKind::Now | EntryKind::Beside | EntryKind::TakenBack => String::new(),
        };
        Entry {
            item: owed.item.clone(),
            role: owed.role.clone(),
            kind,
            at,
            // What stays with us is read where it stands, and in no draft of a text that goes out.
            says: match stays {
                Some(Stays::Closed) => String::new(),
                _ => says,
            },
            stays,
            text,
            posted: String::new(),
            kept: String::new(),
            needs_none: String::new(),
            answer,
        }
    }

    /// This entry with what its lead said in `had`, and whether its reviewer answered since. Their answer takes the place of one that
    /// the lead left as `co` wrote it.
    fn keeping(self, had: &Entry) -> (Entry, bool) {
        let let_out = had.stays == Some(Stays::Yes) && self.stays == Some(Stays::Unsaid);
        let is_untouched =
            self.kind == EntryKind::Answer && had.text.trim() == had.answer.trim();
        let is_anew = self.answer != had.answer;
        let entry = Entry {
            stays: match let_out {
                true => Some(Stays::Yes),
                false => self.stays,
            },
            text: match is_untouched {
                true => self.text,
                false => had.text.clone(),
            },
            posted: had.posted.clone(),
            kept: had.kept.clone(),
            needs_none: had.needs_none.clone(),
            ..self
        };
        (entry, is_anew)
    }

    /// The end that its lead gives it without a word on the request; none where it goes out.
    fn end(&self) -> Option<OwedEnd> {
        let said =
            |text: &String| Some(text.trim().to_owned()).filter(|text| !text.is_empty());
        let posted = said(&self.posted).map(OwedEnd::Sent);
        let kept = said(&self.kept).map(OwedEnd::Kept);
        let needs_none = said(&self.needs_none).map(OwedEnd::NeedsNone);
        posted.or(kept).or(needs_none)
    }

    /// What it lacks to be sent; none where it can be.
    fn lacks(&self, request: &PullRequestRef) -> Option<&'static str> {
        let said = [&self.posted, &self.kept, &self.needs_none];
        let said = said.iter().filter(|text| !text.trim().is_empty()).count();
        let posted = self.posted.trim();
        match (said, self.stays) {
            (2.., _) => {
                Some("it has one end: keep one of `posted`, `kept` and `needs_none`")
            }
            (1, _) if !posted.is_empty() && !request.holds(posted) => {
                Some("`posted` is the link of a comment on this request")
            }
            (1, _)
                if !self.needs_none.trim().is_empty()
                    && self.kind != EntryKind::Answer =>
            {
                Some(
                    "`needs_none` is for the author's words: a finding is `posted` or `kept`",
                )
            }
            (1, _) => None,
            (_, Some(Stays::Closed)) => Some(
                "it stays with us: say in `kept` how you told the author, or why not",
            ),
            (_, Some(Stays::Unsaid)) => Some(
                "nobody said whether it may go out: write `yes` in `stays` where it holds nothing on money, keys or a design that is \
                 not told yet, else say `kept`",
            ),
            (_, Some(Stays::Yes) | None) if self.text.trim().is_empty() => {
                match self.kind {
                    EntryKind::TakenBack => None,
                    EntryKind::Answer => Some(
                        "write the answer in `text`, or say in `needs_none` why it needs none",
                    ),
                    EntryKind::Now | EntryKind::Beside => Some("its `text` is empty"),
                }
            }
            (_, Some(Stays::Yes) | None) => None,
        }
    }

    /// Its lines in the comment.
    fn told(&self) -> String {
        let text = self.text.trim().replace("\r\n", "\n").replace('\n', "\n  ");
        match self.kind {
            EntryKind::Now | EntryKind::Beside => format!("- `{}`: {text}", self.at),
            EntryKind::TakenBack if text.is_empty() => format!("- `{}`", self.at),
            EntryKind::TakenBack => format!("- `{}`: {text}", self.at),
            EntryKind::Answer => format!("- To [your words]({}): {text}", self.at),
        }
    }
}

impl Form for ReplyForm {
    fn request(&self) -> &PullRequestRef {
        &self.request
    }
}

impl ReplyForm {
    /// Where the lead whose work folder is `folder` has the draft for `request`.
    pub fn path(folder: &Path, request: &PullRequestRef) -> PathBuf {
        let repo = request.repo.as_str().replace('/', "-");
        folder
            .join(Home::FORMS)
            .join(format!("{repo}-{}-reply.json", request.number))
    }

    /// The draft of all that the author of `request` is owed by `task` at `head`, where people `spoke` there and `closed` lists what
    /// decisions close.
    pub fn of(
        task: &Task,
        (request, head): (&PullRequestRef, &Sha),
        spoken: &[Spoken],
        closed: &[ClosedPaths],
    ) -> ReplyForm {
        let owed = task.owed(request, spoken);
        let mut entries: Vec<Entry> = owed
            .iter()
            .map(|one| Entry::of(one, (task, request), closed))
            .collect();
        entries.sort_by_key(|one| one.kind);
        ReplyForm {
            request: request.clone(),
            head: head.clone(),
            is_over: task.settled.contains_key(request),
            opening: String::new(),
            shown: entries.iter().map(|one| one.item.clone()).collect(),
            entries,
            left_out: 0,
        }
    }

    /// Whether nothing is owed.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.left_out == 0
    }

    /// How many items are owed where its lead took out every one; none for a draft that holds something.
    pub fn all_left_out(&self) -> Option<usize> {
        Some(self.left_out).filter(|left| *left > 0 && self.entries.is_empty())
    }

    /// This draft with what its lead changed in `old`, and how many entries it has that the lead has not read: those that `old` never
    /// showed, and those that a reviewer answered since. What is owed no more goes, and what the lead took out stays out.
    #[must_use]
    pub fn keeping(self, old: ReplyForm) -> (ReplyForm, usize) {
        let (mut new, mut left_out) = (0, 0);
        let entries = self.entries.into_iter().filter_map(|fresh| {
            if !old.shown.contains(&fresh.item) {
                new += 1;
                return Some(fresh);
            }
            let Some(had) = old.entries.iter().find(|one| one.item == fresh.item) else {
                left_out += 1;
                return None;
            };
            let (entry, is_anew) = fresh.keeping(had);
            new += usize::from(is_anew);
            Some(entry)
        });
        let entries = entries.collect();
        let mut shown = old.shown;
        for item in self.shown {
            if !shown.contains(&item) {
                shown.push(item);
            }
        }
        let form = ReplyForm {
            entries,
            shown,
            opening: old.opening,
            left_out,
            ..self
        };
        (form, new)
    }

    /// What it comes to; refused naming each entry that lacks something.
    pub fn sends(&self) -> Result<Sends, Refusal> {
        let lacks = self.entries.iter().filter_map(|entry| {
            let why = entry.lacks(&self.request)?;
            Some(Lacks { entry, why }.to_string())
        });
        let lacks: Vec<String> = lacks.collect();
        if !lacks.is_empty() {
            return Err(Refusal::new(format!(
                "nothing is sent:\n{}",
                lacks.join("\n")
            )));
        }
        let ends = self.entries.iter().filter_map(|entry| {
            Some(OwedEnded {
                url: self.request.clone(),
                item: entry.item.clone(),
                end: entry.end()?,
            })
        });
        let goes = || self.entries.iter().filter(|entry| entry.end().is_none());
        let let_out = goes().filter(|entry| entry.stays == Some(Stays::Yes));
        Ok(Sends {
            items: goes().map(|entry| entry.item.clone()).collect(),
            let_out: let_out.map(|entry| entry.item.clone()).collect(),
            text: self.text(),
            ends: ends.collect(),
        })
    }

    /// The comment: what the merge waits for first, then the rest, then the answers.
    fn text(&self) -> String {
        let goes: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|entry| entry.end().is_none())
            .collect();
        let heading = |entry: &Entry| entry.kind.heading(self.is_over);
        let parts = goes
            .chunk_by(|one, next| heading(one) == heading(next))
            .filter_map(|part| {
                let told: Vec<String> = part.iter().map(|entry| entry.told()).collect();
                Some(format!("{}\n\n{}", heading(part.first()?), told.join("\n")))
            });
        let opening =
            Some(self.opening.trim().to_owned()).filter(|text| !text.is_empty());
        let all: Vec<String> = opening.into_iter().chain(parts).collect();
        all.join("\n\n")
    }
}

/// Why a comment for a coworker is not posted.
#[derive(Debug)]
pub struct Withheld<'w> {
    /// What stays with us, whatever end it has.
    pub stays: &'w [Owed],
    /// Those that the lead let out.
    pub let_out: &'w [OwedItem],
    /// The findings that the comment tells: one of their places may hold a finding of either kind.
    pub goes: &'w [Tags],
}

impl Withheld<'_> {
    /// The fewest characters of a line that tells a finding: a shorter one stands in any text.
    const TELLS: usize = 24;

    /// The first line of `text` that names what stays with us, with the number of the line; none where none does. `goes` are the
    /// items of the comment.
    pub fn told_in(&self, text: &str, goes: &[OwedItem]) -> Option<usize> {
        let stays = self
            .stays
            .iter()
            .filter(|one| !self.let_out.contains(&one.item));
        let mut marks: Vec<String> = Vec::new();
        let mut places: Vec<&str> = Vec::new();
        let told: Vec<&str> = self.goes.iter().flat_map(Tags::places).collect();
        for one in stays {
            // A comment never tells an item that stays, whatever its words are.
            if goes.contains(&one.item) {
                return Some(1);
            }
            let (About::Finding(tags)
            | About::StillOpen(tags, _)
            | About::TakenBack(tags, ..)) = &one.about
            else {
                continue;
            };
            let lines = tags.text.lines().map(str::trim);
            let lines = lines.filter(|line| line.chars().count() >= Withheld::TELLS);
            marks.extend(lines.map(str::to_owned));
            places.extend(tags.places().filter(|place| !told.contains(place)));
        }
        let mut lines = (1..).zip(text.lines());
        let found = lines.find(|(_, line)| {
            marks.iter().any(|mark| line.contains(mark.as_str()))
                || places.iter().any(|place| Withheld::names(line, place))
        });
        found.map(|(number, _)| number)
    }

    /// Whether `line` names `place`: one that goes on with a digit is another line of the file.
    fn names(line: &str, place: &str) -> bool {
        let mut ends = line
            .match_indices(place)
            .map(|(at, _)| &line[at + place.len()..]);
        !place.is_empty()
            && ends.any(|rest| {
                let number = rest.strip_prefix(':').unwrap_or(rest);
                !number.starts_with(|c: char| c.is_ascii_digit())
            })
    }
}
