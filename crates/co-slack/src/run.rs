//! The application at work: it stays connected, catches up on what was said while it was not, settles several messages
//! at a time, and tells the team's news.

use std::{
    convert::Infallible,
    path::Path,
    sync::Arc,
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    Deadline as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::{
    attendant::{
        Attendant,
        Unsettled,
    },
    book::Noted,
    call::SlackCallError,
    event::Heard,
    mind::Mind,
    missed::{
        Look,
        Missed,
    },
    news::Newest,
    queue::{
        Due,
        Dues,
    },
    socket::Pushed,
    team::Team,
};

/// How long a message that fails again and again is tried.
const TRIED: SignedDuration = SignedDuration::from_hours(24);
/// How often something is tried whose answer does not read, while others wait behind it.
const UNREAD: u32 = 5;
/// How far back a thread is looked through for what was missed.
const LOOKED: SignedDuration = SignedDuration::from_hours(72);
/// How long the application waits.
#[derive(Clone, Copy, Debug)]
pub struct Patience {
    /// How long Slack may be silent before it is asked whether it is there.
    pub quiet: Duration,
    /// How long to wait after a first failure. Each further one doubles it.
    pub first: Duration,
    /// The longest wait after a failure.
    pub most: Duration,
}

impl Default for Patience {
    fn default() -> Patience {
        Patience {
            quiet: Duration::from_secs(30),
            first: Duration::from_secs(5),
            most: Duration::from_secs(300),
        }
    }
}

impl Patience {
    /// How long to wait after `error`, the `tries`th in a row, counted from none.
    fn after(&self, tries: u32, error: &Unsettled) -> Duration {
        let wait = self
            .first
            .saturating_mul(2_u32.saturating_pow(tries))
            .min(self.most);
        match error {
            Unsettled::Slack(SlackCallError::Busy { after, .. }) => wait.max(*after),
            _ => wait,
        }
    }
}

impl Unsettled {
    /// Whether this one thing is given up after `tries` failures before, so that the next has its turn.
    fn is_over(&self, tries: u32) -> bool {
        let Unsettled::Slack(error) = self else {
            return false;
        };
        error.is_final() || (!error.is_general() && tries >= UNREAD)
    }

    /// Whether the application may not read the one place it asked for.
    fn is_places_own(&self) -> bool {
        matches!(self, Unsettled::Slack(error) if error.is_places_own())
    }
}

fn now() -> At {
    At::from(Timestamp::now())
}

/// Waits for `wait` at least. Nothing announces that a machine elsewhere is back.
fn pause(wait: Duration) {
    let until = Instant::now() + wait;
    while let Some(left) = until.left() {
        thread::park_timeout(left);
    }
}

impl<T: Team + 'static, M: Mind + 'static> Attendant<T, M> {
    /// Works until the record can't be written any more, with `folder` for what it keeps besides. Whoever started the
    /// process starts it again then: a death between any two steps loses nothing.
    pub fn run(
        self: &Arc<Self>,
        folder: &Path,
        patience: Patience,
    ) -> Result<Infallible, Unsettled> {
        let dues = Arc::new(Dues::default());
        for heard in self.book().waiting() {
            dues.add(heard, 0, Duration::ZERO);
        }
        for _ in 0..self.team.settings()?.limits.at_once.get() {
            let (this, dues) = (Arc::clone(self), Arc::clone(&dues));
            thread::spawn(move || {
                loop {
                    this.work(dues.next(), &dues, patience);
                }
            });
        }
        let (this, newest) = (Arc::clone(self), Newest::of(folder));
        thread::spawn(move || this.tell_all(&newest, patience));
        let missed = Arc::new(Missed::of(folder));
        let (this, looks, heard) =
            (Arc::clone(self), Arc::clone(&missed), Arc::clone(&dues));
        thread::spawn(move || this.catch_up(&looks, &heard, patience));
        let mut tries = 0;
        loop {
            let begun = Instant::now();
            match self.listen(&missed, &dues, patience) {
                Ok(()) => tries = 0,
                Err(error @ Unsettled::Book(_)) => return Err(error),
                Err(error) => {
                    if begun.elapsed() > patience.most {
                        tries = 0;
                    }
                    tracing::warn!(%error, "slack: no connection");
                    pause(patience.after(tries, &error));
                    tries += 1;
                }
            }
        }
    }

    /// Hears what Slack pushes, until it wants a new connection.
    fn listen(
        &self,
        missed: &Missed,
        dues: &Dues,
        patience: Patience,
    ) -> Result<(), Unsettled> {
        let mut connection = self.slack.connect(patience.quiet)?;
        // Before anything new is heard: that would hide what was missed.
        self.note_missed(missed)?;
        loop {
            match connection.pushed()? {
                Pushed::Refresh => return Ok(()),
                Pushed::Event(delivery) => {
                    let noted = match delivery.heard(&self.own) {
                        Ok(heard) => self.hear(heard, dues)?,
                        Err(ignored) => ignored.noted(),
                    };
                    connection.acknowledge(&delivery, noted)?;
                }
            }
        }
    }

    /// Writes `heard` down, and has it settled where it is new.
    fn hear(&self, heard: Heard, dues: &Dues) -> Result<Noted, Unsettled> {
        let noted = self.book().take(&heard, now())?;
        if noted.is_fresh() {
            dues.add(heard, 0, Duration::ZERO);
        }
        Ok(noted)
    }

    /// Has the places and threads it was spoken to before looked through for what was said without a connection.
    fn note_missed(&self, missed: &Missed) -> Result<(), Unsettled> {
        let since = Timestamp::now() - LOOKED;
        let mut book = self.book();
        book.expire(now())?;
        let places = book.places().into_iter();
        let places = places.map(|(place, last)| Look::of(place, None, last));
        let threads = book.threads(since).into_iter();
        let threads =
            threads.map(|((place, thread), last)| Look::of(place, Some(thread), last));
        missed.add(places.chain(threads));
        Ok(())
    }

    /// Hears what was missed, one place or thread after the other.
    fn catch_up(&self, missed: &Missed, dues: &Dues, patience: Patience) {
        let mut tries = 0;
        loop {
            let look = missed.first();
            match self.look(&look, dues) {
                Ok(()) => {}
                // The next connection asks for it again, from the newest message heard there: a right given meanwhile
                // brings back what was missed after that one alone.
                Err(error) if error.is_places_own() || error.is_over(tries) => {
                    let place = &look.conversation;
                    tracing::warn!(%place, %error, "slack: what was missed in one place stays unheard");
                }
                Err(error) => {
                    tracing::warn!(%error, "slack: what was missed waits");
                    pause(patience.after(tries, &error));
                    tries = tries.saturating_add(1);
                    continue;
                }
            }
            tries = 0;
            missed.done(&look);
        }
    }

    fn look(&self, look: &Look, dues: &Dues) -> Result<(), Unsettled> {
        let missed = match look.thread {
            None => self.slack.missed(&look.conversation, look.last, &self.own),
            Some(thread) => {
                self.slack
                    .missed_in((&look.conversation, thread), look.last, &self.own)
            }
        };
        for heard in missed? {
            self.hear(heard, dues)?;
        }
        Ok(())
    }

    /// Settles `due`, or has it tried again later.
    fn work(&self, due: Due, dues: &Dues, patience: Patience) {
        let Due { heard, tries, .. } = due;
        let Err(error) = self.settle(&heard, now()) else {
            return;
        };
        let message = heard.message();
        let taken = self.book().steps(&message).first().map(|taken| taken.at);
        let is_old =
            taken.is_none_or(|at| Timestamp::now().duration_since(at.into()) > TRIED);
        if is_old {
            tracing::warn!(%error, "slack: a message stays without an answer");
            if let Err(error) = self.done(&message, None, now()) {
                tracing::warn!(%error, "slack: its end is not written down");
            }
            return;
        }
        tracing::warn!(%error, tries, "slack: a message is tried again");
        dues.add(
            heard,
            tries.saturating_add(1),
            patience.after(tries, &error),
        );
    }

    /// Tells the team's news, each once and in its order.
    fn tell_all(&self, newest: &Newest, patience: Patience) {
        let mut after = newest.read();
        let mut tries = 0;
        loop {
            let told = self.team.news(after).map_err(Unsettled::from).and_then(|news| {
                for news in news {
                    match self.tell(&news, now()) {
                        Err(error) if error.is_over(tries) => {
                            tracing::warn!(news = %news.id, %error, "slack: a task's news stays untold");
                        }
                        told => told?,
                    }
                    tries = 0;
                    after = Some(news.id);
                    if let Err(error) = newest.write(news.id) {
                        tracing::warn!(%error, "slack: the newest news is not written down");
                    }
                }
                Ok(())
            });
            match told {
                Ok(()) => tries = 0,
                Err(error) => {
                    tracing::warn!(%error, "slack: news waits");
                    pause(patience.after(tries, &error));
                    tries = tries.saturating_add(1);
                }
            }
        }
    }
}
