//! What cut the members' turns, from their transcripts alone: a cut of the staff, on which a member goes on, or a
//! person's stop, which stands until the owner lifts it.

use std::{
    cell::{
        Cell,
        RefCell,
    },
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
    fmt,
    path::PathBuf,
    rc::Rc,
    time::{
        Duration,
        Instant,
        SystemTime,
    },
};

use co_core::{
    Minute,
    company::OWNER,
};
use jiff::Timestamp;

use crate::{
    conversation::{
        Conversations,
        Reads,
        Unreadable,
    },
    mark::Mark,
    prompt::{
        Cut,
        Prompted,
        Unparsed,
    },
    session::SessionId,
    transcript::Transcript,
};

/// What a member whose turn was cut reads before it goes on.
const LOOK: &str = "Look first at what the cut calls left behind, then go on.";

/// A member's marks as one instant read them, shared by every judgement at that instant.
type Read = Rc<Result<Vec<Mark>, Unreadable>>;

/// Who a cut is judged over: each member's current session, the members a cut of the staff is counted over, and when
/// the owner last lifted each member's stop.
pub struct Staff {
    /// Claude Code's projects folder, which holds every session's transcript.
    pub projects: PathBuf,
    /// Each member's current Claude session; a member with none has written no transcript.
    pub sessions: HashMap<String, SessionId>,
    /// The members a cut of the staff is counted over.
    pub counted: BTreeSet<String>,
    /// When the owner last lifted each member's stop.
    pub lifted: HashMap<String, SystemTime>,
    /// The `co` command a summons names.
    pub co: String,
}

impl Staff {
    /// The cuts as they stand at `now`; `kept` holds what earlier instants read of the transcripts, so this one reads
    /// only what grew since.
    pub fn at<'a>(&'a self, now: SystemTime, kept: &'a Reads) -> Cuts<'a> {
        Cuts {
            staff: self,
            now,
            kept,
            read: RefCell::default(),
            spent: Cell::default(),
        }
    }
}

/// The cuts of the staff's members as they stand at one instant. Each member's marks are read once.
pub struct Cuts<'a> {
    staff: &'a Staff,
    now: SystemTime,
    kept: &'a Reads,
    read: RefCell<HashMap<String, Read>>,
    spent: Cell<Spent>,
}

/// What the judgements of one instant read, and how long each kind of read took.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Spent {
    /// The members whose marks were read.
    pub members: usize,
    /// The time those reads took, each member's whole project folder looked through.
    pub marks: Duration,
    /// The time reading which transcripts are the member's conversations took.
    pub conversations: Duration,
    /// The cuts asked whether a person's words came after them.
    pub cuts: usize,
    /// The time those asks took.
    pub answers: Duration,
}

impl fmt::Display for Spent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "marks {:?} over {} members, conversations {:?}, answers {:?} over {} cuts",
            self.marks, self.members, self.conversations, self.answers, self.cuts
        )
    }
}

/// A person's stop of a member that stands, or conversations that cannot tell whether one does, which count as one
/// until the owner lifts it.
pub enum Stopped {
    /// A person's stop: when its turn was cut, and the counted members cut with it.
    By {
        /// When the turn was cut.
        at: SystemTime,
        /// The counted members cut with it.
        others: Vec<String>,
    },
    /// Conversations that cannot tell: why, and since when; none while they cannot be read at all, which no lift
    /// ends.
    Unread {
        /// When the line that does not parse, or a person's stop after it, was written.
        at: Option<SystemTime>,
        /// Why they cannot tell.
        why: Unreadable,
    },
}

/// Whether a member goes on after its turn was cut, and what it reads.
pub struct Verdict {
    /// Whether it goes on.
    pub on: bool,
    /// What it reads.
    pub line: String,
}

impl Verdict {
    /// It waits, since `why` keeps its cuts from being told.
    pub fn untold(why: impl fmt::Display) -> Verdict {
        Verdict {
            on: false,
            line: format!("cannot tell: {why}; wait for {OWNER}"),
        }
    }
}

impl Cuts<'_> {
    /// How long after a marker it can be judged: the other members' markers of the same cut are written by then.
    pub const SETTLE: Duration = Duration::from_secs(5);
    /// How many members cut together make a cut of the staff; fewer is a person's stop.
    const MEMBERS: usize = 3;
    /// How far apart the markers of one cut are at most.
    const TOGETHER: Duration = Duration::from_secs(1);

    /// How long until the member's newest marker can be judged; zero when it can.
    pub fn settles(&self, member: &str) -> Duration {
        self.cuts(member)
            .iter()
            .filter_map(|cut| (cut.at + Self::SETTLE).duration_since(self.now).ok())
            .max()
            .unwrap_or_default()
    }

    /// Each counted member with a marker at most `TOGETHER` from this one, the same marker in two members' folders
    /// counted once. A member whose conversations cannot be read is left out.
    pub fn together(&self, cut: &Cut) -> BTreeMap<String, Cut> {
        let near = self
            .staff
            .counted
            .iter()
            .map(|member| (member.clone(), self.near(member, cut)))
            .collect();
        Self::each_once(&near)
    }

    /// Whether a marker is of a cut of the staff; with fewer members it is a person's stop. It reads no more members
    /// than it takes to tell.
    fn of_staff(&self, cut: &Cut) -> bool {
        let mut near = BTreeMap::new();
        for member in &self.staff.counted {
            near.insert(member.clone(), self.near(member, cut));
            if Self::each_once(&near).len() >= Self::MEMBERS {
                return true;
            }
        }
        false
    }

    /// The newest stop of a member that stands: no cut of the staff, and neither a person's words to the member nor a
    /// lift of it came after. A line that may be a marker and does not parse stands as one until a lift of the owner's
    /// after it was written; a session with no transcript yet has none.
    pub fn stopped(&self, member: &str) -> Option<Stopped> {
        let read = self.marks(member);
        let found = match read.as_ref() {
            Err(Unreadable::NoTranscript) => return None,
            Err(why) => {
                return Some(Stopped::Unread {
                    at: None,
                    why: why.clone(),
                });
            }
            Ok(found) => found,
        };
        let lifted = self.staff.lifted.get(member).copied();
        // An unreadable line stands over any cut: the member's own markers cannot be counted with the staff's.
        if let Some(last) = self.unread(member, found).last() {
            // A lift must follow the newest stop that stands, a person's cut after the line included.
            let cuts = found.iter().filter_map(|mark| match mark {
                Mark::Cut(cut) if lifted.is_none_or(|lifted| lifted <= cut.at) => {
                    Some(cut.at)
                }
                _ => None,
            });
            return Some(Stopped::Unread {
                at: cuts.chain([last.at]).max(),
                why: Unreadable::Line((*last).clone()),
            });
        }
        let mut conversations: Option<Result<Conversations, Unreadable>> = None;
        for mark in found.iter().rev() {
            // Every unparsed line here was lifted: the unlifted ones returned above.
            let Mark::Cut(cut) = mark else { continue };
            if lifted.is_some_and(|lifted| lifted > cut.at) || !self.settled(cut) {
                continue;
            }
            // Asked before the staff: it reads this member alone, and the staff's question may read every other.
            let read = conversations.get_or_insert_with(|| self.conversations(member));
            let spoken = read.as_ref().is_ok_and(|read| {
                self.prompts_after(read, mark, lifted).is_ok_and(|prompts| {
                    prompts.iter().any(|prompt| !prompt.words.is_empty())
                })
            });
            // Words after this cut came after every older one too, which they answer as well.
            if spoken {
                return None;
            }
            if self.of_staff(cut) {
                continue;
            }
            let others = self
                .together(cut)
                .into_keys()
                .filter(|other| other != member)
                .collect();
            return Some(Stopped::By { at: cut.at, others });
        }
        None
    }

    /// What this instant's judgements read so far, and how long each kind of read took.
    pub fn spent(&self) -> Spent {
        self.spent.get()
    }

    /// Adds a read to what this instant spent.
    fn spend(&self, add: impl FnOnce(&mut Spent)) {
        let mut spent = self.spent.get();
        add(&mut spent);
        self.spent.set(spent);
    }

    /// The prompts after `mark` in `conversations`, with lines the owner lifted at `lifted` passed over; counted in
    /// what this instant spent.
    fn prompts_after(
        &self,
        conversations: &Conversations,
        mark: &Mark,
        lifted: Option<SystemTime>,
    ) -> Result<Vec<Prompted>, Unreadable> {
        let began = Instant::now();
        let prompts =
            conversations.prompts_after(mark, &self.staff.co, lifted, self.kept);
        self.spend(|spent| {
            spent.cuts += 1;
            spent.answers += began.elapsed();
        });
        prompts
    }

    /// What a member whose turn was cut does, once `settles` is zero: the first of the cases that holds. `label`
    /// names a member as the member reads it.
    pub fn judge(&self, member: &str, label: impl Fn(&str) -> String) -> Verdict {
        let wait = |line: String| Verdict { on: false, line };
        let go = |line: String| Verdict { on: true, line };
        let (marked, prompts) = match self.judged(member) {
            Ok(read) => read,
            Err(why) => return Verdict::untold(why),
        };
        if let Some(stop) = self.stopped(member) {
            return wait(stop.line(label));
        }
        let Some(last) = marked.last() else {
            return wait(format!(
                "cannot tell: no cut in your conversations; wait for {OWNER}"
            ));
        };
        if let Some(said) = prompts.iter().rfind(|prompt| prompt.person) {
            return wait(format!(
                "a prompt came at {}: only what stands outside <system-reminder> can be {OWNER}'s; follow that, else \
                 wait",
                Self::time(said.at),
            ));
        }
        if let Some(at) = self.unknown(member, &prompts) {
            return wait(format!(
                "a prompt of unknown origin came at {}: wait for {OWNER}",
                Self::time(at),
            ));
        }
        let Mark::Cut(cut) = last else {
            return go(format!(
                "your stop that could not be read was lifted by {OWNER}. {LOOK}"
            ));
        };
        if !self.of_staff(cut) {
            let at = Self::time(cut.at);
            return go(format!("your stop at {at} was lifted by {OWNER}. {LOOK}"));
        }
        let together = self.together(cut);
        let first = together.values().map(|cut| cut.at).min().unwrap_or(cut.at);
        let last = together.values().map(|cut| cut.at).max().unwrap_or(cut.at);
        let mut others: Vec<String> = together
            .keys()
            .filter(|other| *other != member)
            .map(|other| label(other))
            .collect();
        others.sort();
        let second = Timestamp::try_from(cut.at).map_or_else(
            |_| "? UTC".to_owned(),
            |at| at.strftime("%H:%M:%S UTC").to_string(),
        );
        go(format!(
            "cut at {second} with {} ({} within {:.2} s). {LOOK}",
            others.join(", "),
            together.len(),
            last.duration_since(first).unwrap_or_default().as_secs_f64(),
        ))
    }

    /// When the prompt of unknown origin came that alone has a member wait after its cut; none while a stop stands or
    /// its conversations cannot tell, which hold it first.
    pub fn held_since(&self, member: &str) -> Option<SystemTime> {
        let (_, prompts) = self.judged(member).ok()?;
        self.unknown(member, &prompts)
    }

    /// When the newest of `prompts`, those after a member's newest mark, came, where no person's is among them and no
    /// lift of the owner's came after it.
    fn unknown(&self, member: &str, prompts: &[Prompted]) -> Option<SystemTime> {
        let newest = prompts.last()?.at;
        let lifted = self.staff.lifted.get(member);
        let stands = lifted.is_none_or(|lifted| *lifted <= newest);
        (stands && !prompts.iter().any(|prompt| prompt.person)).then_some(newest)
    }

    /// A member's marks and the prompts after its newest; `Unreadable` while a line that does not parse stands
    /// unlifted. Lines the owner lifted are passed over, and the prompts after the newest mark count.
    fn judged(&self, member: &str) -> Result<(Vec<Mark>, Vec<Prompted>), Unreadable> {
        let marked = self.marks(member).as_ref().clone()?;
        if let Some(last) = self.unread(member, &marked).last() {
            return Err(Unreadable::Line((*last).clone()));
        }
        let Some(newest) = marked.last() else {
            return Ok((marked, Vec::new()));
        };
        let conversations = self.conversations(member)?;
        let prompts = self.prompts_after(
            &conversations,
            newest,
            self.staff.lifted.get(member).copied(),
        )?;
        Ok((marked, prompts))
    }

    /// Whether a marker is old enough to judge.
    fn settled(&self, cut: &Cut) -> bool {
        self.now
            .duration_since(cut.at)
            .is_ok_and(|age| age >= Self::SETTLE)
    }

    /// A member's markers; none while a line that does not parse stands unlifted.
    fn cuts(&self, member: &str) -> Vec<Cut> {
        let read = self.marks(member);
        let Ok(found) = read.as_ref() else {
            return Vec::new();
        };
        if !self.unread(member, found).is_empty() {
            return Vec::new();
        }
        found
            .iter()
            .filter_map(|mark| match mark {
                Mark::Cut(cut) => Some(cut.clone()),
                Mark::Unparsed(_) => None,
            })
            .collect()
    }

    /// The lines that do not parse among a member's marks that no lift of the owner's came after.
    fn unread<'m>(&self, member: &str, found: &'m [Mark]) -> Vec<&'m Unparsed> {
        let lifted = self.staff.lifted.get(member).copied();
        found
            .iter()
            .filter_map(|mark| match mark {
                Mark::Unparsed(unparsed)
                    if lifted.is_none_or(|lifted| lifted <= unparsed.at) =>
                {
                    Some(unparsed)
                }
                _ => None,
            })
            .collect()
    }

    /// A member's markers at most `TOGETHER` from this one, before or after it.
    fn near(&self, member: &str, cut: &Cut) -> Vec<Cut> {
        let apart = |other: &Cut| {
            other
                .at
                .duration_since(cut.at)
                .unwrap_or_else(|before| before.duration())
        };
        self.cuts(member)
            .into_iter()
            .filter(|other| apart(other) <= Self::TOGETHER)
            .collect()
    }

    /// One marker of each member, each marker once: the members with the fewest choose first.
    fn each_once(near: &BTreeMap<String, Vec<Cut>>) -> BTreeMap<String, Cut> {
        let mut members: Vec<(&String, &Vec<Cut>)> = near.iter().collect();
        members.sort_by_key(|(_, cuts)| cuts.len());
        let mut found: BTreeMap<String, Cut> = BTreeMap::new();
        let mut taken: HashSet<String> = HashSet::new();
        for (member, cuts) in members {
            if let Some(own) = cuts.iter().find(|cut| !taken.contains(&cut.uuid)) {
                taken.insert(own.uuid.clone());
                found.insert(member.clone(), own.clone());
            }
        }
        found
    }

    /// A member's marks, read once per instant.
    fn marks(&self, member: &str) -> Read {
        if let Some(read) = self.read.borrow().get(member) {
            return Rc::clone(read);
        }
        let began = Instant::now();
        let read = Rc::new(
            self.transcript(member)
                .and_then(|transcript| transcript.marks(&self.staff.co, self.kept)),
        );
        self.spend(|spent| {
            spent.members += 1;
            spent.marks += began.elapsed();
        });
        self.read
            .borrow_mut()
            .insert(member.to_owned(), Rc::clone(&read));
        read
    }

    /// A member's current transcript; `NoTranscript` when its session has written none, and `Io` while the projects
    /// folder cannot be listed, which stands as a stop.
    fn transcript(&self, member: &str) -> Result<Transcript, Unreadable> {
        let session = self
            .staff
            .sessions
            .get(member)
            .ok_or(Unreadable::NoTranscript)?;
        Transcript::of_session(&self.staff.projects, session)
            .map_err(|error| Unreadable::io(&self.staff.projects, &error))?
            .ok_or(Unreadable::NoTranscript)
    }

    /// A member's conversations.
    fn conversations(&self, member: &str) -> Result<Conversations, Unreadable> {
        let began = Instant::now();
        let conversations = self
            .transcript(member)
            .and_then(|transcript| Conversations::of(&transcript, self.kept, self.now));
        self.spend(|spent| spent.conversations += began.elapsed());
        conversations
    }

    /// A time as the member reads it: to the minute, in UTC.
    fn time(at: SystemTime) -> String {
        let at = Timestamp::try_from(at)
            .map_or_else(|_| "?".to_owned(), |at| Minute(at).to_string());
        format!("{at} UTC")
    }
}

impl Stopped {
    /// What the member reads where nobody can tell whether a stop of its stands.
    pub fn unread(why: impl fmt::Display) -> String {
        format!("cannot tell whether a stop of yours stands: {why}; wait for {OWNER}")
    }

    /// What the member reads first while it stands; `label` names a member as the member reads it.
    pub fn line(&self, label: impl Fn(&str) -> String) -> String {
        match self {
            Self::Unread { why, .. } => Stopped::unread(why),
            Self::By { at, others } => {
                let with = if others.is_empty() {
                    "alone".to_owned()
                } else {
                    format!(
                        "with {}",
                        others
                            .iter()
                            .map(|other| label(other))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                };
                format!(
                    "a stop of yours at {} stands ({with}): wait for {OWNER}",
                    Cuts::time(*at)
                )
            }
        }
    }
}
