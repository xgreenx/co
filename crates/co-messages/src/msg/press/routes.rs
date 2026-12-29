//! A press as the daemon takes it: from the owner's browser alone, which proves itself with a pass that nobody else
//! holds. It is answered as soon as it is written down, and its act starts on a thread of its own.

use std::{
    sync::Arc,
    thread,
};

use co_core::{
    At,
    Refusal,
    TaskId,
    Way,
    daemon::{
        Route,
        Serves,
    },
};
use co_docker::{
    OwnersMachine,
    Wish,
};
use co_github::Part;
use co_ledger::decisions::RowName;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use super::{
    Begun,
    NotPressed,
    Pressing,
    judged::Judges,
};
use crate::{
    button::{
        Grade,
        Mark,
        Sent,
        Stand,
        list::{
            NotNow,
            PressedList,
        },
    },
    door::{
        Browser,
        Encoded,
        Pass,
        Purpose,
        SignInError,
        SignIns,
        Signed,
        Through,
    },
    msg::buttons::KeptButtons,
    queue::SelfMergeSwitch,
    word::{
        Came,
        WordMail,
        Worded,
    },
};

/// What the owner's browser sends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FromBrowser {
    /// The pass it presses with.
    pub pass: Pass,
    /// What the owner did.
    pub sent: Sent,
    /// What his passkey signed for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed: Option<Signed>,
}

/// What a press became by the time it is answered. No two shapes share a field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Became {
    /// Where the one button stands.
    One(Stand),
    /// How far the list came.
    List(PressedList),
    /// What the owner's word became. A press that is not taken is [`Worded::Refused`] too.
    Word(Worded),
    /// Things go from the disk.
    Freeing {
        /// When that began.
        freeing: At,
    },
    /// It is measured anew, which takes minutes: `disk.look` says when that is done.
    Measuring {
        /// What.
        measuring: Measured,
    },
    /// The machine that Docker runs in was asked for it. A start takes minutes, and `disk.look` says what became of it.
    Docker {
        /// What for.
        docker: Wish,
    },
    /// Whether complete merge lines merge by themselves was switched, or stood so already.
    SelfMerge {
        /// How it stands.
        self_merge: SelfMergeSwitch,
    },
    /// The talk of a task is marked as read, or was read as far already.
    Seen {
        /// The task.
        seen: TaskId,
    },
}

/// What a press has measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Measured {
    /// The machine's disk.
    Disk,
}

/// The owner presses a button or several, says how a list goes on, or says a word; none for a pass that no browser holds.
pub struct PressRoute;

impl Route for PressRoute {
    const NAME: &'static str = "press.send";
    type Ask = Through<FromBrowser>;
    type Answer = Option<Became>;
}

/// A browser asks what the owner's passkey signs for `ask.sent`, which it sends after; none where a click is enough: at
/// home, for what presses no button, and for a pass that no browser holds.
pub struct ChallengeRoute;

impl Route for ChallengeRoute {
    const NAME: &'static str = "press.challenge";
    type Ask = Through<FromBrowser>;
    type Answer = Option<Encoded>;
    const WRITES: bool = false;
}

/// What measures the machine's disk and deletes from it.
pub trait OwnersDisk: Send + Sync {
    /// Begins to delete what the owner read under `marks`, and answers when it began. While one run goes on, that one
    /// answers.
    fn free(&self, marks: &[Mark]) -> Result<At, Refusal>;

    /// Begins to measure, unless that goes on or comes by itself after a run.
    fn measure(&self) -> Result<(), Refusal>;
}

/// What keeps how far the owner read.
pub trait KeepsSeen: Send + Sync {
    /// Marks the talk of `task`, or that at its `row` alone, as read up to the entry at `place`.
    fn seen(
        &self,
        task: &TaskId,
        row: Option<&RowName>,
        place: &str,
    ) -> Result<(), Refusal>;

    /// What marking it became, for the page.
    fn became(&self, task: &TaskId, row: Option<&RowName>, place: &str) -> Became {
        match self.seen(task, row, place) {
            Ok(()) => Became::Seen { seen: task.clone() },
            Err(why) => Became::Word(Worded::Refused(why.to_string())),
        }
    }
}

/// The presses of the browsers that signed in.
#[derive(Clone)]
pub struct Presses {
    /// Who may press; nobody where the settings give the page no sign-in, and then each list waits.
    pub door: Option<Arc<SignIns>>,
    /// What a press does.
    pub pressing: Pressing,
    /// Where each button stands between two presses.
    pub buttons: Arc<KeptButtons>,
    /// Where the owner's words go.
    pub words: Arc<WordMail>,
    /// How far the owner read.
    pub seen: Arc<dyn KeepsSeen>,
    /// What deletes from the disk.
    pub disk: Arc<dyn OwnersDisk>,
    /// The machine that Docker runs in; none where no settings describe one.
    pub docker: Option<Arc<dyn OwnersMachine>>,
    /// What judges each answer before it leaves.
    pub judges: Judges,
}

/// Why a press has no answer.
#[derive(Debug, Error)]
pub enum Unanswered {
    /// The door does not say whose press it is.
    #[error(transparent)]
    Door(#[from] SignInError),
    /// It was taken, and where it stands names what the page never shows.
    #[error("the press was taken, and its answer holds what the page does not show")]
    Unshown,
}

impl Presses {
    /// Goes on with what came from the page: writes what the file of the sign-ins lacks, sends each word that has no
    /// message yet, reads again what became of each press that more is to come of, then runs each list as far as that
    /// lets it go, one beside the other.
    pub fn tend(&self) {
        if let Some(door) = &self.door {
            door.tend();
        }
        self.words.tend();
        self.pressing.read_again(|browser| match &self.door {
            Some(door) => door.holds(browser).map_err(Refusal::from),
            None => Ok(false),
        });
        for kept in self.pressing.open_lists() {
            self.run(None, Some(kept.list.list));
        }
    }

    /// Whether an item of list `list` may start: its browser is signed in. Where that ended since it pressed, its lists
    /// end.
    fn may_run(&self, list: u32) -> bool {
        let (Some(kept), Some(door)) = (self.pressing.list(list), &self.door) else {
            return false;
        };
        match door.holds(&kept.browser) {
            Ok(true) => true,
            Ok(false) => {
                self.pressing
                    .end_lists_of(|browser| *browser == kept.browser);
                false
            }
            Err(error) => {
                tracing::error!(%error, sign_in = "unknown", "a list waits: nobody can tell whether its browser is signed in");
                false
            }
        }
    }

    /// Writes down what `sent` of `browser`, which came by `way`, asks for and starts it. A press counts for `grade`.
    fn take(
        &self,
        (way, grade): (Way, Grade),
        browser: &Browser,
        sent: &Sent,
    ) -> Result<Became, NotPressed> {
        let (begun, list) = match sent {
            Sent::Ask { word, files } => {
                return Ok(Became::Word(self.words.ask(word, files)))
            }
            Sent::Word(form) => {
                let came = Came {
                    browser: &browser.name.to_string(),
                    way,
                };
                return Ok(Became::Word(self.words.say(came, form)));
            }
            Sent::FreeDisk { marks } => {
                return Ok(match self.disk.free(marks) {
                    Ok(freeing) => Became::Freeing { freeing },
                    Err(why) => Became::Word(Worded::Refused(why.to_string())),
                });
            }
            Sent::MeasureDisk => {
                return Ok(match self.disk.measure() {
                    Ok(()) => Became::Measuring {
                        measuring: Measured::Disk,
                    },
                    Err(why) => Became::Word(Worded::Refused(why.to_string())),
                });
            }
            Sent::Seen { task, row, place } => {
                return Ok(self.seen.became(task, row.as_ref(), place));
            }
            Sent::Docker { wish } => {
                let none = || Refusal::new("no settings describe a machine for Docker");
                let docker = self.docker.as_ref().ok_or_else(none);
                return Ok(match docker.and_then(|docker| docker.wish(*wish)) {
                    Ok(()) => Became::Docker { docker: *wish },
                    Err(why) => Became::Word(Worded::Refused(why.to_string())),
                });
            }
            Sent::SelfMerge { switch } => {
                self.pressing.self_merge(*switch, grade)?;
                return Ok(Became::SelfMerge {
                    self_merge: *switch,
                });
            }
            Sent::Press(press) => {
                let begun = self.pressing.press(press, browser, grade)?;
                let stand = begun.stand();
                self.run(Some(begun), None);
                return Ok(Became::One(stand));
            }
            Sent::TakeBack { item } => {
                return Ok(Became::One(self.pressing.take_back(*item)?));
            }
            Sent::GoOn { list, press } => (
                Some(self.pressing.go_on(*list, press, browser, grade)?),
                *list,
            ),
            Sent::PressList(press) => {
                (None, self.pressing.press_list(press, browser, grade)?)
            }
            Sent::Skip { list, item } => {
                self.pressing.skip(*list, *item)?;
                (None, *list)
            }
            Sent::End { list } => {
                self.pressing.end_list(*list)?;
                (None, *list)
            }
        };
        let kept = self.pressing.list(list);
        self.run(begun, Some(list));
        Ok(Became::List(kept.ok_or(NotNow::Ended)?.list))
    }

    /// What a press that came by `way` counts for: over the internet for each act once `signed` is the owner's passkey's word
    /// for exactly what `sent` presses. None where it is somebody else's word, or for something else.
    fn grade(
        door: &SignIns,
        way: Way,
        sent: &Sent,
        signed: Option<&Signed>,
    ) -> Result<Option<Grade>, SignInError> {
        match (way, signed, sent.mark()?) {
            (Way::Inside, _, _) => Ok(Some(Grade::Full)),
            (Way::Internet, Some(signed), Some(mark)) => {
                match door.signs(way, signed, mark) {
                    Ok(()) => Ok(Some(Grade::Full)),
                    Err(SignInError::Unlisted | SignInError::Passkey(_)) => Ok(None),
                    Err(error) => Err(error),
                }
            }
            (Way::Internet, _, _) => Ok(Some(Grade::Click)),
        }
    }

    /// Starts `begun`, then runs list `list`, on a thread of its own.
    fn run(&self, begun: Option<Begun>, list: Option<u32>) {
        let presses = self.clone();
        let run = move || {
            if let Some(begun) = begun {
                begun.finish();
            }
            if let Some(list) = list {
                presses.pressing.run_list(list, || presses.may_run(list));
            }
        };
        if let Err(error) = thread::Builder::new()
            .name("press".to_owned())
            .spawn(move || Part::here().does(run))
        {
            // The next look at what became of it says that it did not start.
            tracing::error!(%error, press = "not started", "a press was written down and not started");
        }
    }
}

/// Any peer of the socket may ask: the pass says whose press it is.
impl Serves for Presses {
    type Route = PressRoute;
    type Error = Unanswered;

    fn serve(
        &self,
        Through { way, ask }: Through<FromBrowser>,
    ) -> Result<Option<Became>, Unanswered> {
        let FromBrowser { pass, sent, signed } = ask;
        let Some(door) = &self.door else {
            return Ok(None)
        };
        let Some(browser) = door.press(way, &pass)? else {
            return Ok(None);
        };
        let grade = Presses::grade(door, way, &sent, signed.as_ref())?
            .ok_or(NotPressed::Unsigned);
        let took = grade.and_then(|grade| self.take((way, grade), &browser, &sent));
        let became = took.unwrap_or_else(|why| {
            let (items, why) = (sent.items(), self.pressing.told(&why));
            tracing::warn!(?items, %why, "co_messages::msg::press::routes::Presses: a press was refused");
            self.buttons.refused(&items);
            Became::Word(Worded::Refused(why))
        });
        let shown = self.judges.now(&self.pressing.room).passes(became);
        shown.map(Some).ok_or(Unanswered::Unshown)
    }
}

/// What the owner's passkey signs for a press.
pub struct Challenges(pub Arc<SignIns>);

/// Any peer of the socket may ask: the pass says whose press it is.
impl Serves for Challenges {
    type Route = ChallengeRoute;
    type Error = SignInError;

    fn serve(
        &self,
        Through { way, ask }: Through<FromBrowser>,
    ) -> Result<Option<Encoded>, SignInError> {
        let Challenges(door) = self;
        let mark = ask.sent.mark()?;
        match (way, door.press(way, &ask.pass)?, mark) {
            (Way::Internet, Some(_), Some(mark)) => {
                door.challenge(way, &Purpose::Act { mark }).map(Some)
            }
            _ => Ok(None),
        }
    }
}
