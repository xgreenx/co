//! The queue check, its proof and the store it opens: only [`Context::run_within`] makes a [`Checked`], and only a check
//! that is no read opens the company's store to write.

use super::{
    About,
    Command,
    Company,
    Context,
    Copied,
    ExitCode,
    Held,
    QueueCheck,
    Refusal,
    Shared,
};
use crate::{
    cmd::msg::{
        ANSWER,
        Reads,
        Show,
    },
    handing::ToDaemon,
    landing::Landing,
};
use co_core::{
    Env,
    System,
    daemon::ask,
};
use co_messages::{
    envelope::{
        MessageId,
        ShowRoute,
    },
    queue::Item,
};
use co_store::store::{
    REPAIR,
    ReadStore,
    Store,
    Way,
};
use std::{
    cell::OnceCell,
    ffi::OsStr,
    marker::PhantomData,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

/// Proof that [`Context::run_within`] checked the command `C` against its caller's queue, at the level `C` declared,
/// and let it run. Only `Context::run_within` makes one, and [`Checked::hand`] passes it on only at the same level.
///
/// No other code makes one:
///
/// ```compile_fail,E0451
/// fn forge<C>() -> co_cli::Checked<C> {
///     co_cli::Checked { level: todo!(), command: std::marker::PhantomData }
/// }
/// ```
///
/// nor copies one:
///
/// ```compile_fail,E0599
/// fn twice<C>(checked: co_cli::Checked<C>) -> (co_cli::Checked<C>, co_cli::Checked<C>) {
///     (checked.clone(), checked)
/// }
/// ```
///
/// and a stop's check runs no forward step's body:
///
/// ```compile_fail,E0308
/// use co_cli::cmd::{company::ForwardArgs, question::BlockArgs};
/// use co_cli::{Checked, Command, Context};
///
/// fn reuse(ctx: &mut Context<'_>, checked: Checked<BlockArgs>, step: ForwardArgs) {
///     step.run(ctx, checked).ok();
/// }
/// ```
pub struct Checked<C> {
    level: QueueCheck,
    command: PhantomData<fn() -> C>,
}

impl<C> Checked<C> {
    /// Runs `part` on this check, when `part` declares the level it passed at: how a command whose variants are
    /// commands of their own runs one without a second check. A part of another level is refused, so no stop's
    /// or resolution's check runs a forward step, and no read's runs a write.
    pub fn hand<P: Command>(
        self,
        ctx: &mut Context<'_>,
        part: P,
    ) -> Result<ExitCode, Refusal> {
        let level = part.queue();
        if level != self.level {
            return Err(Refusal::new(format!(
                "a command checked as {:?} cannot run one that declares {level:?}",
                self.level
            )));
        }
        part.run(ctx, Checked::at(level))
    }

    /// The proof of a check passed at `level`.
    fn at(level: QueueCheck) -> Checked<C> {
        Checked {
            level,
            command: PhantomData,
        }
    }
}

impl Context<'_> {
    /// Runs `command` as its caller's queue allows: a forward step only while the daemon names no open item of
    /// the caller's that holds a step but those it passes, and refused when the daemon cannot say; the first
    /// write of a new store, a stop, a resolution or a read at once. While only messages its transcript holds are
    /// open, the step waits for the model's line there.
    pub fn run<C: Command>(&mut self, command: C) -> Result<ExitCode, Refusal> {
        self.run_within(command, Landing::DEADLINE)
    }

    /// [`Context::run`], the step waiting for the model's line no longer than `deadline`.
    pub fn run_within<C: Command>(
        &mut self,
        command: C,
        deadline: Duration,
    ) -> Result<ExitCode, Refusal> {
        let level = command.queue();
        // A store that holds nothing holds no item either, and its first write may come before its daemon.
        if level == QueueCheck::Forward && !self.company.writer()?.is_new()? {
            let look = || -> Result<Vec<Item>, Refusal> {
                let mut open = self.company.queue()?;
                open.retain(|item| item.holds_a_step() && !command.passes(item));
                Ok(open)
            };
            let mut open = look()?;
            if let Some(landing) = Landing::of(&open) {
                open = landing.wait(deadline, look)?;
            }
            if let Some(about) = command.about() {
                open = self.over(about, open)?;
            }
            if !open.is_empty() {
                return Err(Refusal::of(self.held(open)));
            }
        }
        if let Some(on) = command.acts_on() {
            self.company.in_its_chat(&on)?;
        }
        command.run(self, Checked::at(level))
    }

    /// What of `open` still holds a step on `about`. Each unread message about something else is printed, and marked
    /// read where the caller reads the command's output; else it comes with its next call.
    fn over(&mut self, about: About, open: Vec<Item>) -> Result<Vec<Item>, Refusal> {
        if !open.iter().any(|item| matches!(item, Item::Unread { .. })) {
            return Ok(open);
        }
        let about = about.whole(&self.company)?;
        let reads = self.company.reads();
        let mut held = Vec::new();
        for item in open {
            let Item::Unread { id, .. } = &item else {
                held.push(item);
                continue;
            };
            let shown = ask::<ShowRoute>(self.company.daemon()?, id, ANSWER);
            let passed = shown.is_ok_and(|received| !about.stopped_by(&received.message));
            if !passed || reads != Reads::Nothing && self.show(*id, reads).is_err() {
                held.push(item);
            }
        }
        Ok(held)
    }

    /// What `open` refuses a step with: each unread message is printed, unless the caller reads nothing of that, and
    /// marked read where it reads the command's output. The refusal names one that stays unread.
    fn held(&mut self, open: Vec<Item>) -> Held {
        let reads = self.company.reads();
        let (shown, open) = open.into_iter().partition(|item| match item {
            Item::Unread { id, .. } if reads != Reads::Nothing => {
                self.show(*id, reads).unwrap_or_else(|error| {
                    tracing::warn!(%id, %error, "an unread message does not show");
                    false
                })
            }
            Item::Unread { .. } | Item::Ask { .. } | Item::Learned { .. } => false,
        });
        Held { shown, open }
    }

    /// Prints the caller's message `id` where it `reads` it, and marks it read: whether it did. One printed to the
    /// errors stays unread, since those may go to a file that nobody opens, and so does one whose reader left.
    fn show(&mut self, id: MessageId, reads: Reads) -> Result<bool, Refusal> {
        let (daemon, home) = (self.company.daemon()?, self.company.home()?);
        match reads {
            Reads::Out | Reads::Nothing => {
                let marked = Show { id }.print(daemon, home, &mut *self.out)?;
                Ok(marked.is_some())
            }
            Reads::Errors => {
                Show { id }.tell(daemon, home, &mut std::io::stderr())?;
                Ok(false)
            }
        }
    }
}

/// Who lands what a command writes to the company's store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lands {
    /// The daemon, to which the command hands it.
    ByDaemon,
    /// The command itself, under the store's lock.
    Here,
}

impl Lands {
    /// The daemon, but for the first write of a `new` store, which comes before its daemon, and for a repair, whose reason
    /// [`REPAIR`] holds in `env`. A repair is refused to whoever is no `lead` and at no terminal.
    pub fn of(
        new: bool,
        env: &Env,
        lead: impl FnOnce() -> Result<bool, Refusal>,
    ) -> Result<Lands, Refusal> {
        let why = env.0.get(OsStr::new(REPAIR));
        if why.is_none_or(|why| why.is_empty()) {
            return Ok(match new {
                true => Lands::Here,
                false => Lands::ByDaemon,
            });
        }
        match lead()? {
            true => Ok(Lands::Here),
            false => Err(Refusal::new(format!(
                "{REPAIR}: a team lead or the manager repairs the task store"
            ))),
        }
    }

    /// `store` with its writes landed so: the way to the `daemon` is asked for only where they go there.
    pub fn on<W: Way + 'static>(
        self,
        store: Store,
        daemon: impl FnOnce() -> Result<W, Refusal>,
    ) -> Result<Store, Refusal> {
        Ok(match self {
            Lands::ByDaemon => store.handing(daemon()?),
            Lands::Here => store,
        })
    }
}

/// The company's store, opened on first use in each of its two modes, which stay apart: a read run inside a
/// writing command, or after one, still gets the store open to read.
#[derive(Default)]
pub(crate) struct Stores {
    writer: OnceCell<Arc<Store>>,
    reader: OnceCell<Arc<ReadStore>>,
}

impl Company<'_> {
    /// The company's store to write, for `checked`'s command: a forward step, a stop, a resolution or the store's upkeep. A command
    /// that declares `Read` skipped the check of its open messages, so it gets none.
    pub fn store<C>(&self, checked: &Checked<C>) -> Result<&Arc<Store>, Refusal> {
        match checked.level {
            QueueCheck::Read => Err(Refusal::new(
                "this command only reads, so nothing writes through it.",
            )),
            QueueCheck::Forward
            | QueueCheck::Stop(_)
            | QueueCheck::Resolve
            | QueueCheck::Upkeep => self.writer(),
        }
    }

    /// The company's store to read, which any code may do. It loads no settings, so a settings file that does not
    /// read stops no command that only reads.
    pub fn reader(&self) -> Result<&Arc<ReadStore>, Refusal> {
        if let Some(store) = self.stores.reader.get() {
            return Ok(store);
        }
        let store = match self.copy()? {
            Some(Copied { folder, .. }) => ReadStore::folder(folder),
            None => ReadStore::company(&self.own_store()?, System::default()),
        };
        let store = Arc::new(store.with_clock(Shared(Arc::clone(&self.clock))));
        Ok(self.stores.reader.get_or_init(|| store))
    }

    /// The company's store, writable, its folder made when it is missing. The daemon applies each write; a new store's
    /// first one, which comes before its daemon, and those of a repair land here, and start `co publish`.
    fn writer(&self) -> Result<&Arc<Store>, Refusal> {
        if let Some(store) = self.stores.writer.get() {
            return Ok(store);
        }
        let copy = self.copy()?;
        let own = copy.is_none();
        let store = match copy {
            Some(Copied {
                folder,
                live: Some(live),
            }) => Store::folder(folder).beside(live),
            Some(Copied { folder, live: None }) => Store::folder(folder),
            None => Store::company(
                &self.own_store()?,
                &self.config()?.approvals,
                System::default(),
            ),
        };
        store.start()?;
        let lands = match own {
            true => {
                Lands::of(store.is_new()?, self.env(), || self.is_lead_or_terminal())?
            }
            false => Lands::Here,
        };
        if own && lands == Lands::Here {
            store.writes_itself()?;
        }
        let store = lands.on(store, || Ok(ToDaemon(self.socket()?.clone())))?;
        // The publisher's log is named by the store's folder, which has to stand.
        let store = match own.then(|| self.publish(store.root())).flatten() {
            Some(publish) => store.publishing(publish),
            None => store,
        };
        let store = Arc::new(store.with_clock(Shared(Arc::clone(&self.clock))));
        Ok(self.stores.writer.get_or_init(|| store))
    }

    /// The main checkout, whose store this build may open.
    fn own_store(&self) -> Result<PathBuf, Refusal> {
        let main = self.main_checkout()?;
        Company::serves_one()?;
        Ok(main)
    }
}
