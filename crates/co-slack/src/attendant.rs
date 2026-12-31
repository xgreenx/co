//! What the application does with a message: it asks who wrote it and who reads along, and answers, hands a task to the
//! team, or stays silent. Everything it did stands in the record, so that a death in between repeats nothing.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    slice,
    sync::{
        Mutex,
        MutexGuard,
    },
};

use co_core::{
    Approvals,
    At,
    ChatMessage,
    ChatPerson,
    SlackPerson,
    SlackTime,
    Whole as _,
    attached::FileKind,
};
use co_reader::{
    Ask,
    Earlier,
    GivenFile,
    Leaving,
    OwnSites,
    Proof,
    Reply,
    Written,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::{
    book::{
        Book,
        BookError,
    },
    call::{
        Slack,
        SlackCallError,
        SlackSelf,
    },
    context::{
        Before,
        ChatContext,
        SaidBefore,
        Seen,
        TalkBefore,
    },
    event::Heard,
    files::{
        Files,
        SlackFile,
    },
    mind::{
        ChatQuestion,
        Mind,
    },
    place::SlackPlace,
    record::{
        ChatRecord,
        ChatStep,
    },
    room::Room,
    say::{
        Spot,
        Unsaid,
        Utterance,
    },
    settings::{
        SlackGrant,
        SlackRight,
        SlackSettings,
    },
    socket::ConnectionError,
    team::{
        Asked,
        Cancelled,
        ChatAsker,
        ChatTask,
        Handover,
        News,
        NewsId,
        NewsKind,
        QuestionNews,
        QuestionNewsKind,
        TaskNews,
        TaskNewsKind,
        Team,
        TeamQuestion,
        TeamShut,
    },
    thread::{
        Remark,
        Speaker,
        Talk,
    },
    words::ChatWords,
};

const IN_CHANNEL: &str = "Please ask me in a channel.";
const FILES_UNREAD: &str = "I can't read the files in this place. Please paste the text.";
const EMPTY: &str = "Please write what you want in the same message as my name.";
const WHICH: &str =
    "A task or a question? Please write it again, and begin a task with \"Task:\".";
const NO_TASKS: &str =
    "I can answer questions here. Tasks come from the people named for that.";
const UNKNOWN: &str = "I don't know that.";
const NEEDS_FILE: &str = "I can't answer that without the file.";
const SECURITY: &str =
    "I don't answer questions about how something could be broken into.";
const UNREAD: &str = "I can't read messages right now. A message that begins with \"Task:\" still arrives as a task.";
const AWAY: &str = "I was away. Please ask again if you still want to know.";
const STALE: &str = "I was away. Is this task still wanted? Then please send it again.";
const HOURLY: &str =
    "That was the last question of yours for this hour. Please ask again later.";
const DAILY: &str = "I have no more answers today. Please ask again tomorrow.";
const TAKEN: &str = "Taken as a task.";
const TAKEN_ALONE: &str = "Taken as a task, without its files: I can't read them here.";
const PASSED_ON: &str = "Passed on.";
const PASSED_ON_ALONE: &str = "Passed on, without the files: I can't read them here.";
const NO_MORE_TASKS: &str =
    "I can take no more tasks today. Please send it again tomorrow.";
const CREDENTIAL: &str =
    "This holds a credential, so I passed nothing on. Please send it again without it.";
const OVER: &str =
    "The task of this thread is over. Please give a new one outside the thread.";
const NO_TASK: &str = "I know no open task in this thread.";
const NOT_THEIRS: &str =
    "Only who gave this task, or who may give one here, can cancel it.";
const ENDED: &str = "This task was over already.";
const CANCELLED: &str = "The task is cancelled.";
const PASSED: &str =
    "I don't know that for sure. I asked the team and bring the answer here.";
const NO_MORE_QUESTIONS: &str = "I don't know that for sure, and the team takes no more questions this hour. Please ask again later.";
const DECLINED: &str = "The team can't answer that.";

const HOUR: SignedDuration = SignedDuration::from_hours(1);
const DAY: SignedDuration = SignedDuration::from_hours(24);
/// The most messages of one person that are looked at within [`MINUTE`]. Each costs calls of which Slack allows a few a
/// minute, and nobody is to use them up for the rest.
const A_MINUTE: usize = 10;
const MINUTE: SignedDuration = SignedDuration::from_mins(1);

/// Why a message, or a piece of news, is not settled. It is taken up again.
#[derive(Debug, thiserror::Error)]
pub enum Unsettled {
    /// Slack did not answer.
    #[error(transparent)]
    Slack(#[from] SlackCallError),
    /// The record is not written.
    #[error(transparent)]
    Book(#[from] BookError),
    /// The team did not answer.
    #[error(transparent)]
    Team(#[from] TeamShut),
    /// There is no connection to Slack.
    #[error(transparent)]
    Connection(#[from] ConnectionError),
}

/// The one who answers.
pub struct Attendant<T, M> {
    pub(crate) slack: Slack,
    pub(crate) own: SlackSelf,
    pub(crate) team: T,
    mind: M,
    approvals: Approvals,
    book: Mutex<Book>,
    /// What the model made of a message that is not settled yet, so that no failure after it costs a second reading.
    read: Mutex<BTreeMap<ChatMessage, Read>>,
    /// The answers to messages forgotten meanwhile that Slack has not taken back yet.
    back: Mutex<BTreeMap<ChatMessage, ChatMessage>>,
    /// When somebody was told last that they reached a limit.
    told: Mutex<BTreeMap<SlackPerson, Timestamp>>,
}

/// What the model made of a message.
#[derive(Clone)]
enum Read {
    /// What it wants.
    Sorted(Ask),
    /// Its author's files, looked through for a credential: each new try to hand them over takes these.
    Cleaned(Vec<GivenFile>),
    /// What it is told.
    Ready(Utterance),
}

/// What the sources gave a question.
enum Answered {
    /// What to say.
    Here(Utterance),
    /// No sure answer.
    Nowhere {
        /// Its files, and what was said before it in its thread.
        talk: Talk,
        /// What there is of its files.
        files: Files,
    },
}

/// What Slack has beside a message.
struct Beside<'h> {
    heard: &'h Heard,
    /// Its files and its thread; or why Slack does not show them.
    talk: Result<Talk, SlackCallError>,
}

/// A question that no source answers.
struct Passing<'h> {
    heard: &'h Heard,
    /// The files that Slack lists with it, and what was said before it.
    talk: Talk,
    /// Its author's files, with it and before it.
    files: Vec<GivenFile>,
}

impl Beside<'_> {
    /// The kinds of its own files, as Slack names them.
    fn kinds(&self) -> Vec<FileKind> {
        let files = self.talk.iter().flat_map(|talk| &talk.files);
        files.map(SlackFile::seems).collect()
    }

    /// Whether it came with a file that Slack does not show.
    fn is_hidden(&self) -> bool {
        self.heard.files && self.kinds().is_empty()
    }
}

/// The program's own line.
fn line(text: &'static str) -> Utterance {
    Utterance::Line(Leaving::from(text))
}

impl<T: Team, M: Mind> Attendant<T, M> {
    /// One for the application that `slack` calls as, with its record.
    pub fn new(
        slack: Slack,
        book: Book,
        team: T,
        mind: M,
        approvals: Approvals,
    ) -> Result<Self, SlackCallError> {
        let own = slack.own()?;
        Ok(Attendant {
            slack,
            own,
            team,
            mind,
            approvals,
            book: Mutex::new(book),
            read: Mutex::default(),
            back: Mutex::default(),
            told: Mutex::default(),
        })
    }

    /// The record.
    pub fn book(&self) -> MutexGuard<'_, Book> {
        self.book.lock().whole()
    }

    /// Settles `heard`, which the record holds: it answers, or stays silent, and writes down that it is done.
    pub fn settle(&self, heard: &Heard, now: At) -> Result<(), Unsettled> {
        let message = heard.message();
        let back = self.back.lock().whole().get(&message).cloned();
        if let Some(answer) = back {
            return Ok(self.take_back(&message, &answer)?);
        }
        let steps = self.book().steps(&message).to_vec();
        if steps.last().is_none_or(|last| last.step.is_last()) {
            return Ok(());
        }
        // The news of it waits behind older news, and whoever was away may meet the message before it.
        if !self.team.forgotten(slice::from_ref(&message))?.is_empty() {
            return self.forget(&message, now);
        }
        if self.book().written_by(&heard.from, heard.time, MINUTE) > A_MINUTE {
            return self.done(&message, None, now);
        }
        match self.answered(heard, &steps, now) {
            Ok(answer) => self.done(&message, answer, now),
            Err(Unsettled::Slack(error)) if error.is_final() => {
                tracing::info!(%error, "slack: a message has no place for its answer");
                self.done(&message, None, now)
            }
            Err(error) => Err(error),
        }
    }

    /// The answer to `heard`, as it stands in its thread now; none where nothing is said.
    fn answered(
        &self,
        heard: &Heard,
        steps: &[ChatRecord],
        now: At,
    ) -> Result<Option<ChatMessage>, Unsettled> {
        let message = heard.message();
        let spot = heard.spot();
        if Self::may_stand(steps)
            && let Some(post) = self.posted(&spot)?
        {
            return Ok(Some(post));
        }
        let read = self.read.lock().whole().get(&message).cloned();
        let utterance = match read {
            Some(Read::Ready(utterance)) => Some(utterance),
            Some(Read::Sorted(ask)) => self.decide(heard, steps, Some(ask), now)?,
            Some(Read::Cleaned(_)) | None => self.decide(heard, steps, None, now)?,
        };
        let Some(utterance) = utterance else {
            return Ok(None);
        };
        self.read
            .lock()
            .whole()
            .insert(message.clone(), Read::Ready(utterance.clone()));
        let words = utterance.leaving().text();
        // Forgotten in the meantime: nothing is said.
        if !self.step(&message, ChatStep::Says { words }, now)? {
            return Ok(None);
        }
        match self.slack.say(&spot, &utterance) {
            Ok(post) => Ok(Some(post)),
            Err(Unsaid::Overheard) => Ok(Some(self.slack.turn_away(&spot)?)),
            Err(Unsaid::Call(error)) => Err(error.into()),
        }
    }

    /// Writes down that `message` is done. An answer to a message forgotten while it was on its way is taken back.
    pub(crate) fn done(
        &self,
        message: &ChatMessage,
        answer: Option<ChatMessage>,
        now: At,
    ) -> Result<(), Unsettled> {
        self.read.lock().whole().remove(message);
        let done = ChatStep::Done {
            answer: answer.clone(),
        };
        match (self.step(message, done, now)?, answer) {
            (false, Some(answer)) => Ok(self.take_back(message, &answer)?),
            (true, _) | (false, None) => Ok(()),
        }
    }

    /// Takes `answer` to the forgotten `message` back. After a failure the next try to settle the message does.
    fn take_back(
        &self,
        message: &ChatMessage,
        answer: &ChatMessage,
    ) -> Result<(), SlackCallError> {
        self.back
            .lock()
            .whole()
            .insert(message.clone(), answer.clone());
        self.unsay(answer)?;
        self.back.lock().whole().remove(message);
        Ok(())
    }

    /// Takes `answer` out of the chat. One that Slack keeps stays there.
    fn unsay(&self, answer: &ChatMessage) -> Result<(), SlackCallError> {
        let ChatMessage::Slack { conversation, time } = answer;
        match self.slack.unsay(conversation, *time) {
            Err(error) if !error.is_general() => {
                tracing::warn!(%error, "slack: an answer to a forgotten message stays");
                Ok(())
            }
            unsaid => unsaid,
        }
    }

    /// Whether a post may stand that `steps` doesn't name: a death came between the two.
    fn may_stand(steps: &[ChatRecord]) -> bool {
        let is_said = |record: &ChatRecord| matches!(record.step, ChatStep::Says { .. });
        steps.iter().any(is_said) && !steps.last().is_some_and(|last| last.step.is_last())
    }

    /// Forgets `message`: its answer first, so that a failure leaves something to try again.
    fn forget(&self, message: &ChatMessage, now: At) -> Result<(), Unsettled> {
        self.read.lock().whole().remove(message);
        let steps = self.book().steps(message).to_vec();
        if Self::may_stand(&steps)
            && let Some(heard) = Heard::again(&steps)
        {
            match self.posted(&heard.spot()) {
                Ok(None) => {}
                Ok(Some(post)) => self.unsay(&post)?,
                Err(error) if error.is_places_own() || !error.is_general() => {
                    tracing::warn!(%error, "slack: whether a forgotten message has an answer is not known");
                }
                Err(error) => return Err(error.into()),
            }
        }
        let mut unsaid = Vec::new();
        loop {
            let answer = {
                let mut book = self.book();
                // An answer that came meanwhile goes too.
                let left = book
                    .answers(message)
                    .find(|answer| !unsaid.contains(*answer));
                match left.cloned() {
                    Some(answer) => answer,
                    None => {
                        book.forget(message, now)?;
                        return Ok(());
                    }
                }
            };
            self.unsay(&answer)?;
            unsaid.push(answer);
        }
    }

    /// Writes down the next `step` of `message`. Answers whether the record still holds it.
    fn step(
        &self,
        message: &ChatMessage,
        step: ChatStep,
        now: At,
    ) -> Result<bool, BookError> {
        match self.book().step(message, step, now) {
            Ok(()) => Ok(true),
            Err(BookError::Unheard) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// The application's own post at `spot`; none too where the thread is gone.
    fn posted(&self, spot: &Spot) -> Result<Option<ChatMessage>, SlackCallError> {
        match self.slack.posted(spot, &self.own) {
            Err(SlackCallError::Refused { error, .. }) if error == "thread_not_found" => {
                Ok(None)
            }
            posted => posted,
        }
    }

    /// What to say to `heard`, which the model `sorted` before; none for silence.
    fn decide(
        &self,
        heard: &Heard,
        steps: &[ChatRecord],
        sorted: Option<Ask>,
        now: At,
    ) -> Result<Option<Utterance>, Unsettled> {
        let room = self.slack.room(&heard.conversation)?;
        if !room.is_closed() && *room.place() != SlackPlace::Direct {
            // Once an hour in one place, else a stranger has it speak as often as they like. `say` finds the place open
            // too, and puts the one line for such a place there.
            let is_told = self
                .book()
                .answered(&heard.conversation, Timestamp::from(now) - HOUR);
            return Ok((!is_told).then(|| line(UNKNOWN)));
        }
        let settings = self.team.settings()?;
        let grant =
            match settings.grant(&heard.from, room.standing(&heard.from), room.place()) {
                SlackRight::Nothing => return Ok(None),
                SlackRight::InChannel => return Ok(Some(line(IN_CHANNEL))),
                SlackRight::May(grant) => grant,
            };
        let beside = Beside {
            heard,
            talk: match self.slack.talk(heard, &self.own) {
                Err(error) if !error.is_places_own() && !error.is_final() => {
                    return Err(error.into());
                }
                talk => talk,
            },
        };
        let kinds = beside.kinds();
        if heard.words.is_empty() && kinds.is_empty() {
            return Ok(Some(line(match beside.is_hidden() {
                true => FILES_UNREAD,
                false => EMPTY,
            })));
        }
        let has = |step: &ChatStep| steps.iter().any(|record| record.step == *step);
        if has(&ChatStep::Handed) {
            return self.hand(beside, &room, &settings, now);
        }
        if has(&ChatStep::Passed) {
            let talk = beside.talk?;
            let files = match self.cleaned(&heard.message()) {
                Some(files) => files,
                None => {
                    let readable = self.readable(heard, &talk)?;
                    self.files(&readable, &heard.from, &settings).theirs()
                }
            };
            let asked = Passing { heard, talk, files };
            return self.pass(asked, &room, &settings, now);
        }
        let in_task = grant.tasks && self.book().task_in(&heard.thread()).is_some();
        let ask = match sorted.or_else(|| Ask::plain(&heard.words)) {
            Some(ask) => ask,
            None => {
                if !has(&ChatStep::Asked) {
                    if let Some(limit) = self.limit(&heard.from, grant, &settings, now) {
                        return Ok(self.is_news(&heard.from, now).then(|| line(limit)));
                    }
                    if !self.step(&heard.message(), ChatStep::Asked, now)? {
                        return Ok(None);
                    }
                }
                let written = Written {
                    message: &heard.words,
                    in_task,
                    files: &kinds,
                };
                let sorted = match heard.words.is_empty() {
                    // Files alone ask what they show, but in the thread of a task they are for that.
                    true if in_task => Ok(Ask::Unclear),
                    true => Ok(Ask::Question),
                    false => self.mind.sort(written, &settings),
                };
                match sorted {
                    Ok(ask) => {
                        self.read
                            .lock()
                            .whole()
                            .insert(heard.message(), Read::Sorted(ask));
                        ask
                    }
                    Err(error) => {
                        tracing::warn!(%error, "slack: a message is not sorted");
                        return Ok(Some(line(UNREAD)));
                    }
                }
            }
        };
        let age = Timestamp::from(now).duration_since(heard.time.into());
        match ask {
            Ask::Task | Ask::Unclear if grant.tasks && (in_task || ask == Ask::Task) => {
                match age > DAY {
                    true => Ok(Some(line(STALE))),
                    false => self.hand(beside, &room, &settings, now),
                }
            }
            Ask::Unclear if grant.tasks => Ok(Some(line(WHICH))),
            Ask::Task => Ok(Some(line(NO_TASKS))),
            Ask::Cancel => self.cancel(heard, &room).map(Some),
            Ask::Question | Ask::Unclear if age > HOUR => Ok(Some(line(AWAY))),
            Ask::Question | Ask::Unclear => match self.reply(beside, grant, &settings)? {
                Answered::Here(utterance) => Ok(Some(utterance)),
                Answered::Nowhere { talk, files } if ask == Ask::Question => {
                    let asked = Passing {
                        heard,
                        talk,
                        files: files.theirs(),
                    };
                    self.pass(asked, &room, &settings, now)
                }
                // What may be a task goes to nobody as a question.
                Answered::Nowhere { files, .. } => {
                    Ok(Some(line(UNKNOWN).with(&files.all())))
                }
            },
        }
    }

    /// The line for a limit that `person` reached; none while they may still ask.
    fn limit(
        &self,
        person: &SlackPerson,
        grant: SlackGrant,
        settings: &SlackSettings,
        now: At,
    ) -> Option<&'static str> {
        let limits = &settings.limits;
        let now = Timestamp::from(now);
        let (hour, day) = {
            let book = self.book();
            let is_theirs = |from: &&ChatPerson| {
                let ChatPerson::Slack { person: from } = from;
                from == person
            };
            (
                book.asked(now - HOUR).filter(is_theirs).count(),
                book.asked(now - DAY).count(),
            )
        };
        let kept = if grant.tasks {
            0
        } else {
            limits.kept_for_writers
        };
        let is_left = |count: usize, most: u32| {
            u32::try_from(count).is_ok_and(|count| count < most)
        };
        if !is_left(day, limits.day.get().saturating_sub(kept)) {
            return Some(DAILY);
        }
        (!is_left(hour, limits.person_an_hour.get())).then_some(HOURLY)
    }

    /// Whether `person` was not told of a limit within the last hour. From now on they were.
    fn is_news(&self, person: &SlackPerson, now: At) -> bool {
        let now = Timestamp::from(now);
        let mut told = self.told.lock().whole();
        let is_news = told
            .get(person)
            .is_none_or(|last| now.duration_since(*last) >= HOUR);
        if is_news {
            told.insert(person.clone(), now);
        }
        is_news
    }

    fn asker(heard: &Heard, room: &Room) -> ChatAsker {
        ChatAsker {
            person: ChatPerson::Slack {
                person: heard.from.clone(),
            },
            place: room.place().clone(),
            standing: room.standing(&heard.from),
        }
    }

    /// `talk` beside `heard` as a model may read it. Once an earlier message of it is forgotten, nothing said before `heard`
    /// is left: what was said after that message may repeat it, also where Slack shows the message itself no more. A copy of
    /// a forgotten message that was passed on goes alone.
    fn readable(&self, heard: &Heard, talk: &Talk) -> Result<Talk, TeamShut> {
        let is_here = |remark: &Remark| remark.time == heard.time;
        let earlier = talk.before.iter().filter(|remark| !is_here(remark));
        let mut earlier: Vec<_> = earlier.map(|remark| heard.at(remark.time)).collect();
        // What is attached to a message has its time.
        earlier.dedup();
        let is_forgotten = !earlier.is_empty()
            && (earlier.iter().any(|message| self.book().forgot(message))
                || self.team.forgot_talk(&TalkBefore {
                    message: heard.message(),
                    thread: heard.thread(),
                })?);
        let mut talk = talk.clone();
        if is_forgotten {
            talk.before.retain(is_here);
        }
        let named = talk
            .before
            .iter()
            .filter_map(|remark| remark.passed_on.clone());
        let copied: BTreeSet<_> = named.collect();
        let copied: Vec<_> = copied.into_iter().collect();
        if !copied.is_empty() {
            let forgotten = self.team.forgotten(&copied)?;
            talk.before.retain(|remark| {
                !remark
                    .passed_on
                    .as_ref()
                    .is_some_and(|of| forgotten.contains(of))
            });
        }
        Ok(talk)
    }

    /// The files of `talk`, whose last message `from` wrote, without those that cost too much to read.
    fn files(&self, talk: &Talk, from: &SlackPerson, settings: &SlackSettings) -> Files {
        let files = self.slack.files(talk, from, &self.approvals);
        files.without(|files| self.mind.weigh(files, settings))
    }

    /// The files of `message` as an earlier try to hand it over cleaned them; none before the first.
    fn cleaned(&self, message: &ChatMessage) -> Option<Vec<GivenFile>> {
        match self.read.lock().whole().get(message) {
            Some(Read::Cleaned(files)) => Some(files.clone()),
            _ => None,
        }
    }

    /// `files` of `message` without those that may show a credential. The look at them costs money, so it is made once.
    fn clean(
        &self,
        message: &ChatMessage,
        mut files: Vec<GivenFile>,
        settings: &SlackSettings,
    ) -> Vec<GivenFile> {
        if self.cleaned(message).is_none() {
            self.mind.clean(&mut files, settings);
            let cleaned = Read::Cleaned(files.clone());
            self.read.lock().whole().insert(message.clone(), cleaned);
        }
        files
    }

    /// Hands the words and the files of the message to the team, and says what became of them; none where they were
    /// forgotten. Files that Slack does not show cost the task nothing else.
    fn hand(
        &self,
        beside: Beside<'_>,
        room: &Room,
        settings: &SlackSettings,
        now: At,
    ) -> Result<Option<Utterance>, Unsettled> {
        let (heard, is_hidden) = (beside.heard, beside.is_hidden());
        let message = heard.message();
        if !self.step(&message, ChatStep::Handed, now)? {
            return Ok(None);
        }
        let talk = beside.talk.ok();
        let own = Talk {
            files: talk
                .as_ref()
                .map_or_else(Vec::new, |talk| talk.files.clone()),
            before: Vec::new(),
        };
        let context = self.context(heard, room, talk)?;
        let files = self.cleaned(&message).unwrap_or_else(|| {
            let files = self.files(&own, &heard.from, settings);
            files.theirs()
        });
        let files = self.clean(&message, files, settings);
        let handover = self.team.hand(&ChatTask {
            message: message.clone(),
            thread: heard.thread(),
            by: Self::asker(heard, room),
            words: ChatWords::from(heard.words.clone()),
            context,
            files: files.clone(),
        })?;
        let Some(handover) = handover else {
            self.forget(&message, now)?;
            return Ok(None);
        };
        let taken = match handover {
            Handover::Taken => {
                self.step(&message, ChatStep::Tasked, now)?;
                line(if is_hidden { TAKEN_ALONE } else { TAKEN })
            }
            Handover::Added { .. } if is_hidden => line(PASSED_ON_ALONE),
            Handover::Added { id: Some(id) } => {
                self.told(&format!("Passed on to {id}."), Vec::new(), PASSED_ON)
            }
            Handover::Added { id: None } => line(PASSED_ON),
            Handover::Over => return Ok(Some(line(OVER))),
            Handover::NoRight => return Ok(Some(line(NO_TASKS))),
            Handover::Credential => return Ok(Some(line(CREDENTIAL))),
            Handover::TooLong { most } => {
                let text = format!(
                    "A task has {most} characters at most. Please send it again, shorter."
                );
                let plain = "This is too long for a task.";
                return Ok(Some(self.told(&text, Vec::new(), plain)));
            }
            Handover::TooMany => return Ok(Some(line(NO_MORE_TASKS))),
        };
        Ok(Some(taken.with(&files)))
    }

    /// `text` with `proofs` where it may leave, else `plain`.
    fn told(&self, text: &str, proofs: Vec<Proof>, plain: &'static str) -> Utterance {
        Leaving::of(text, proofs, [], &OwnSites::default(), &self.approvals)
            .map_or_else(|_| line(plain), Utterance::Line)
    }

    fn cancel(&self, heard: &Heard, room: &Room) -> Result<Utterance, Unsettled> {
        let thread = heard.thread();
        // The record forgets a task after thirty days; its thread most often began with it.
        let task = self.book().task_in(&thread).cloned().unwrap_or(thread);
        let cancelled = self.team.cancel(&task, &Self::asker(heard, room))?;
        Ok(line(match cancelled {
            Cancelled::Cancelled => CANCELLED,
            Cancelled::NotTheirs => NOT_THEIRS,
            Cancelled::Ended => ENDED,
            Cancelled::Unknown => NO_TASK,
        }))
    }

    /// The answer to the question, where a source or one of its files gives one.
    fn reply(
        &self,
        Beside { heard, talk }: Beside<'_>,
        grant: SlackGrant,
        settings: &SlackSettings,
    ) -> Result<Answered, Unsettled> {
        let talk = talk?;
        let readable = self.readable(heard, &talk)?;
        let files = self.files(&readable, &heard.from, settings);
        // The team hears of the whole talk: `context` and the team look for what is forgotten themselves.
        let thread: Vec<Earlier> = readable
            .before
            .into_iter()
            .map(|remark| Earlier {
                by: match remark.by {
                    Speaker::Own => "you".to_owned(),
                    Speaker::Other(person) => {
                        settings.name(&person).unwrap_or("somebody").to_owned()
                    }
                    Speaker::Program => "a program".to_owned(),
                    Speaker::Attached => {
                        "somebody else, attached to a message".to_owned()
                    }
                },
                text: remark.words,
            })
            .collect();
        let (shelf, rules) = (self.team.shelf()?, self.team.rules()?);
        let given = files.all();
        let replied = self.mind.reply(&ChatQuestion {
            question: &heard.words,
            thread: &thread,
            files: &given,
            shelf: &shelf,
            level: grant.level,
            rules: &rules,
            settings,
        });
        Ok(match replied.map(|replied| replied.reply) {
            Ok(Reply::Told(leaving)) => {
                Answered::Here(Utterance::Answer(leaving).with(&given))
            }
            Ok(Reply::Security) => Answered::Here(line(SECURITY)),
            // The team gets no such file either.
            Ok(Reply::Unread) => Answered::Here(line(NEEDS_FILE).with(&given)),
            Ok(Reply::Unknown) => Answered::Nowhere { talk, files },
            Err(error) => {
                tracing::warn!(%error, "slack: a question has no answer");
                Answered::Nowhere { talk, files }
            }
        })
    }

    /// What was said before `heard`, with who said each word: in its thread by `talk`, or just before it in its place where
    /// it began one; `talk` is none where Slack does not show it. What is attached to `heard` stands behind it, an e-mail
    /// among its files too. The team decides whose words anybody reads.
    fn context(
        &self,
        heard: &Heard,
        room: &Room,
        talk: Option<Talk>,
    ) -> Result<ChatContext, SlackCallError> {
        let near = || match self.slack.just_before(heard, &self.own) {
            Err(error) if error.is_places_own() || error.is_final() => {
                tracing::warn!(%error, "slack: what stands before a message is not shown");
                Ok(None)
            }
            near => near.map(Some),
        };
        let is_here = |remark: &Remark| remark.time == heard.time;
        let (own, here, before) = match talk {
            Some(Talk { files, before }) => {
                let (here, before) = before.into_iter().partition(is_here);
                (files, here, Some(before))
            }
            None => (Vec::new(), Vec::new(), None),
        };
        let (seen, before) = match heard.thread == heard.time {
            true => (Seen::Place, near()?),
            false => (Seen::Thread, before),
        };
        let (seen, before) = match before {
            Some(before) => (seen, before),
            None => (Seen::Unread, Vec::new()),
        };
        let mut after: Vec<_> =
            before.iter().map(|remark| heard.at(remark.time)).collect();
        // What is attached to a message has its time.
        after.dedup();
        // Slack still shows a message that was forgotten here alone, and what was said after it may repeat it.
        // The team looks for one that Slack shows no more.
        let (seen, before) = match after.iter().any(|message| self.book().forgot(message))
        {
            true => (Seen::Forgotten, Vec::new()),
            false => (seen, before),
        };
        let said = before.into_iter().chain(here).flat_map(|remark| {
            let time = Some(remark.time);
            let mails = Self::mails(&remark.files, Before::Attached, remark.time);
            // Whoever sent an e-mail chose its name and those of the files inside it: they stand with its words.
            let beside = remark.files.iter().filter(|file| !file.is_of_mail());
            let (files, unnamed) = SlackFile::names(beside);
            let said = SaidBefore {
                by: match remark.by {
                    Speaker::Attached if is_here(&remark) => Before::AttachedHere,
                    Speaker::Attached => Before::Attached,
                    Speaker::Own => Before::Application,
                    Speaker::Program => Before::Program,
                    Speaker::Other(person) if person == heard.from => Before::Asker,
                    Speaker::Other(person) => Before::Person {
                        standing: room.standing(&person),
                        person: ChatPerson::Slack { person },
                    },
                },
                words: Some(ChatWords::from(remark.words)),
                time,
                files,
                unnamed,
                passed_on: remark.passed_on,
            };
            [said].into_iter().chain(mails)
        });
        let context = ChatContext {
            seen,
            before: said
                .chain(Self::mails(&own, Before::AttachedHere, heard.time))
                .collect(),
            after,
            ..ChatContext::default()
        };
        Ok(context.fitting())
    }

    /// A quote of each e-mail among `files`, beside the message of `time`. Its words, its name and the names of the files inside
    /// it are its sender's, `by` somebody else than who forwarded it.
    fn mails(files: &[SlackFile], by: Before, time: SlackTime) -> Vec<SaidBefore> {
        let quotes = SlackFile::mails(files).map(|(mail, files)| {
            let (files, unnamed) = SlackFile::names(files);
            SaidBefore {
                by: by.clone(),
                words: Some(ChatWords::from(mail.to_string())),
                time: Some(time),
                files,
                unnamed,
                passed_on: None,
            }
        });
        quotes.collect()
    }

    /// Asks the team what `asked` holds, and says what became of that; none where the question was forgotten. What was
    /// said before it goes along, and of the `files` the asker's.
    fn pass(
        &self,
        asked: Passing<'_>,
        room: &Room,
        settings: &SlackSettings,
        now: At,
    ) -> Result<Option<Utterance>, Unsettled> {
        let Passing {
            heard,
            talk,
            mut files,
        } = asked;
        let message = heard.message();
        if !self.step(&message, ChatStep::Passed, now)? {
            return Ok(None);
        }
        let context = self.context(heard, room, Some(talk))?;
        if context.seen == Seen::Forgotten {
            files.retain(|file| !file.earlier);
        }
        let files = self.clean(&message, files, settings);
        let asked = self.team.ask(&TeamQuestion {
            message: message.clone(),
            thread: heard.thread(),
            by: Self::asker(heard, room),
            words: ChatWords::from(heard.words.clone()),
            context,
            files: files.clone(),
        })?;
        let Some(asked) = asked else {
            self.forget(&message, now)?;
            return Ok(None);
        };
        Ok(Some(match asked {
            Asked::Taken => line(PASSED).with(&files),
            Asked::NoRight => line(UNKNOWN),
            Asked::Credential => line(CREDENTIAL),
            Asked::TooLong { most } => {
                let text = format!(
                    "I don't know that for sure. A question for the team has {most} characters at most. Please ask it again, shorter."
                );
                self.told(&text, Vec::new(), "This is too long for a question.")
            }
            Asked::TooMany => line(NO_MORE_QUESTIONS),
        }))
    }

    /// Does what `news` wants, once however often it comes.
    pub fn tell(&self, news: &News, now: At) -> Result<(), Unsettled> {
        match &news.what {
            NewsKind::Task(task) => self.say(news.id, task),
            NewsKind::Question(question) => self.bring(news.id, question, now),
            NewsKind::Forget { message } => self.forget(message, now),
        }
    }

    /// Says `news`, the piece `id`, in its task's thread.
    fn say(&self, id: NewsId, news: &TaskNews) -> Result<(), Unsettled> {
        let settings = self.team.settings()?;
        let Some(utterance) = self.news(&news.kind, &settings.sites) else {
            return Ok(());
        };
        self.post(id, &news.thread, &news.from, &utterance)?;
        Ok(())
    }

    /// Brings `news`, the piece `id`, to whoever asked, while they may still ask there. Where the question was forgotten
    /// nothing is said, and what was said meanwhile is taken back.
    fn bring(&self, id: NewsId, news: &QuestionNews, now: At) -> Result<(), Unsettled> {
        let question = &news.question;
        let is_over = |record: &ChatRecord| {
            matches!(record.step, ChatStep::Forgotten | ChatStep::Brought { .. })
        };
        let (is_heard, is_over) = {
            let book = self.book();
            let steps = book.steps(question);
            (!steps.is_empty(), steps.iter().any(is_over))
        };
        if is_over {
            return Ok(());
        }
        let ChatMessage::Slack { conversation, .. } = question;
        let ChatPerson::Slack { person } = &news.from;
        let room = match self.slack.room(conversation) {
            Err(error) if error.is_final() || error.is_places_own() => {
                tracing::warn!(news = %id, %error, "slack: the place of a question is gone");
                return Ok(());
            }
            room => room?,
        };
        let settings = self.team.settings()?;
        let right = settings.grant(person, room.standing(person), room.place());
        if !matches!(right, SlackRight::May(_)) {
            tracing::warn!(news = %id, "slack: whoever asked may not ask there any more");
            return Ok(());
        }
        let utterance = match &news.kind {
            QuestionNewsKind::Answered { words, requests } => {
                let proofs = requests.iter().cloned().map(Proof::Request).collect();
                match Leaving::of(words, proofs, [], &settings.sites, &self.approvals) {
                    Ok(leaving) => Utterance::Answer(leaving),
                    Err(why) => {
                        tracing::warn!(news = %id, %why, "slack: an answer of the team stays");
                        line(DECLINED)
                    }
                }
            }
            QuestionNewsKind::Declined => line(DECLINED),
        };
        let Some(answer) = self.post(id, &news.thread, &news.from, &utterance)? else {
            return Ok(());
        };
        let brought = ChatStep::Brought {
            answer: answer.clone(),
        };
        // A question that the record holds no more by its age keeps its answer.
        if is_heard && !self.step(question, brought, now)? {
            self.take_back(question, &answer)?;
        }
        Ok(())
    }

    /// Posts `utterance`, the piece of news `id`, in `thread`, and answers where it stands; none where it reaches nobody
    /// any more. Where somebody from outside reads along now, it goes to `from` alone; so it does where Slack takes
    /// nothing there or the thread may not be read.
    fn post(
        &self,
        id: NewsId,
        thread: &ChatMessage,
        from: &ChatPerson,
        utterance: &Utterance,
    ) -> Result<Option<ChatMessage>, Unsettled> {
        let ChatMessage::Slack { conversation, time } = thread;
        let spot = Spot {
            conversation: conversation.clone(),
            thread: *time,
            mark: id.to_string(),
        };
        let ChatPerson::Slack { person } = from;
        let said = match self.posted(&spot) {
            Ok(Some(post)) => Ok(post),
            Ok(None) => self.slack.say(&spot, utterance),
            Err(error) => Err(error.into()),
        };
        let said = match said {
            Err(Unsaid::Overheard) => self.slack.tell(person, &spot.mark, utterance),
            Err(Unsaid::Call(error)) if error.is_final() || error.is_places_own() => {
                self.slack.tell(person, &spot.mark, utterance)
            }
            said => said,
        };
        match said {
            Ok(post) => Ok(Some(post)),
            Err(Unsaid::Overheard) => {
                tracing::warn!(news = %id, "slack: nobody may hear a piece of news any more");
                Ok(None)
            }
            Err(Unsaid::Call(error)) if error.is_final() => {
                tracing::warn!(news = %id, %error, "slack: a piece of news reaches nobody any more");
                Ok(None)
            }
            Err(Unsaid::Call(error)) => Err(error.into()),
        }
    }

    /// `what` in words, which may name `sites`; none for a member's words that have to stay.
    fn news(&self, what: &TaskNewsKind, sites: &OwnSites) -> Option<Utterance> {
        Some(match what {
            TaskNewsKind::Opened { id } => {
                let text =
                    format!("It is open as {id}. I tell you here what becomes of it.");
                self.told(&text, Vec::new(), "It is open.")
            }
            TaskNewsKind::RequestOpened { request } => {
                let proofs = vec![Proof::Request(request.clone())];
                self.told(
                    "A pull request for it is open.",
                    proofs,
                    "A pull request for it is open.",
                )
            }
            TaskNewsKind::RequestMerged { request } => {
                let proofs = vec![Proof::Request(request.clone())];
                self.told(
                    "A pull request of it is merged.",
                    proofs,
                    "A pull request of it is merged.",
                )
            }
            TaskNewsKind::Done => line("It is done."),
            TaskNewsKind::Dropped => line("It is closed and was not done."),
            TaskNewsKind::Says { words } => {
                match Leaving::of(words, Vec::new(), [], sites, &self.approvals) {
                    Ok(leaving) => Utterance::Answer(leaving),
                    Err(why) => {
                        tracing::warn!(%why, "slack: a member's words stay");
                        return None;
                    }
                }
            }
        })
    }
}
