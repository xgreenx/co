//! The owner's words over a copy of a store, and how far they read, where no press starts anything.

use std::sync::Arc;

use co_core::{
    Way,
    daemon::Serves,
};

use super::{
    judged::Judges,
    routes::{
        Became,
        FromBrowser,
        KeepsSeen,
        PressRoute,
    },
};
use crate::{
    button::Sent,
    door::{
        Browser,
        SignInError,
        SignIns,
        Through,
    },
    word::{
        Came,
        WordMail,
        Worded,
    },
};

/// What each press is refused with.
const A_COPY: &str = "This is a test copy of the page: buttons do nothing here.";

/// What takes the owner's words into a copy of a store. It holds nothing that could start an act or free the disk.
#[derive(Clone)]
pub struct WordsAlone {
    /// Who may say one.
    pub door: Arc<SignIns>,
    /// Where they go.
    pub words: Arc<WordMail>,
    /// How far the owner read.
    pub seen: Arc<dyn KeepsSeen>,
    /// What judges each answer before it leaves.
    pub judges: Judges,
}

impl WordsAlone {
    /// What `sent` of `browser`, which came by `way`, became.
    fn take(&self, way: Way, browser: &Browser, sent: &Sent) -> Became {
        let worded = match sent {
            Sent::Seen { task, row, place } => {
                return self.seen.became(task, row.as_ref(), place)
            }
            Sent::Ask { word, files } => self.words.ask(word, files),
            Sent::Word(form) => {
                let came = Came {
                    browser: &browser.name.to_string(),
                    way,
                };
                self.words.say(came, form)
            }
            Sent::Press(_)
            | Sent::PressList(_)
            | Sent::GoOn { .. }
            | Sent::Skip { .. }
            | Sent::TakeBack { .. }
            | Sent::FreeDisk { .. }
            | Sent::MeasureDisk
            | Sent::Docker { .. }
            | Sent::SelfMerge { .. }
            | Sent::End { .. } => Worded::Refused(A_COPY.to_owned()),
        };
        Became::Word(self.judges.now(&self.words.room).word(worded))
    }
}

/// Any peer of the socket may ask: the pass says whose word it is.
impl Serves for WordsAlone {
    type Route = PressRoute;
    type Error = SignInError;

    fn serve(
        &self,
        Through { way, ask }: Through<FromBrowser>,
    ) -> Result<Option<Became>, SignInError> {
        let Some(browser) = self.door.press(way, &ask.pass)? else {
            return Ok(None);
        };
        Ok(Some(self.take(way, &browser, &ask.sent)))
    }
}
