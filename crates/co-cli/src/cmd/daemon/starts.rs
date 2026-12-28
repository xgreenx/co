//! A program that somebody starts in a terminal as a member: `co start` asks, and its own process, which becomes the
//! program, is the one recorded.

use std::sync::{
    Arc,
    Mutex,
};

use co_core::{
    Build,
    Clock,
    MemberName,
    Pid,
    ProcessStart,
    Refusal,
    Whole as _,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route,
    },
};
use co_messages::members::KeptStaff;
use co_store::{
    roster::{
        Callers,
        Hire,
        Roster,
        STARTED,
        StartedPrograms,
    },
    store::Store,
};
use co_sys::Process;
use serde::{
    Deserialize,
    Serialize,
};
use serde_json::value::RawValue;

use crate::cmd::{
    hook::shelltoml::ShellToml,
    staff::HIRE,
};

/// `staff.start`: the asking process runs as a member from now on.
pub struct StartRoute;

impl Route for StartRoute {
    const NAME: &'static str = "staff.start";
    type Ask = Start;
    /// The member's name.
    type Answer = MemberName;
}

/// Which member the asking process becomes. Which process asks, the kernel says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    /// Its role, by its key or by what the company calls it.
    pub role: String,
    /// Its name; without one it takes its role's key and the first number that is free, such as `reviewer-1`.
    pub name: Option<MemberName>,
}

/// Records who runs as which member.
pub struct Starts {
    /// The staff's store.
    pub store: Arc<Store>,
    /// The members.
    pub staff: Arc<KeptStaff>,
    /// The company's settings.
    pub build: Build,
    /// Whose session runs a process, by the same records.
    pub callers: Callers,
    /// Those records of the started programs, which it writes.
    pub started: StartedPrograms,
    /// The clock of a hire.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// Held from the look at a name to its record.
    pub one: Mutex<()>,
}

impl Starts {
    fn start(&self, caller: &Caller, start: Start) -> Result<MemberName, Refusal> {
        let program = self.program(caller)?;
        let Start { role, name } = start;
        let one = self.one.lock().whole();
        let name = match name {
            Some(name) => name,
            None => self.free_name(&role)?,
        };
        self.leaves_free(&role, &name)?;
        if !self.has(&role, &name)? {
            self.hire(&role, &name)?;
        }
        let unkept = |error| {
            Refusal::new(format!("the program of {name} is not recorded: {error}"))
        };
        self.started.keep(&name, &program).map_err(unkept)?;
        drop(one);
        tracing::info!(%name, role, pid = caller.pid, "co daemon: a member is started");
        Ok(name)
    }

    /// The name of a member of `role` whose program ended, or else one that nobody has, by the lowest number.
    fn free_name(&self, role: &str) -> Result<MemberName, Refusal> {
        let names = self.build.role_names().map_err(Refusal::of)?;
        let key = names.key(role).unwrap_or(role);
        let roster = Roster::of(&**self.store.reading())?;
        let directory = self.staff.members()?.directory;
        for number in 1_u32.. {
            let name: MemberName =
                format!("{key}-{number}").parse().map_err(Refusal::of)?;
            let free = match roster.member(name.as_str()) {
                Some(member) => {
                    member.harness == STARTED
                        && member.role == key
                        && self.running(&name)?.is_none()
                }
                None => {
                    let session = StartedPrograms::session_of(&name);
                    directory
                        .loses(&Starts::as_hire(role, &name, &session))
                        .is_none()
                }
            };
            if free {
                return Ok(name);
            }
        }
        Err(Refusal::new(format!("no name is free for a {role}")))
    }

    fn running(&self, name: &MemberName) -> Result<Option<ProcessStart>, Refusal> {
        self.started.running(name).map_err(|error| {
            Refusal::new(format!("it is not known whether {name} runs: {error}"))
        })
    }

    /// The process that asks. A member's own has none: it would be a second member, who approves the work of the first.
    fn program(&self, caller: &Caller) -> Result<ProcessStart, Refusal> {
        let chain = Pid(caller.pid).ancestors();
        let sandboxed = Process(caller.pid).sandboxed();
        // Looked at last: a pid that another process took since the connect holds another version.
        let same = Process(caller.pid).version() == Some(caller.pid_version);
        let program = chain
            .first()
            .filter(|_| same)
            .ok_or_else(|| Refusal::new("the asking process ended: start it again"))?;
        if self.callers.session(&chain).is_some() {
            return Err(Refusal::new(
                "a member starts no other member: run `co start` in a terminal of your own",
            ));
        }
        // It tells a member's program that left its parents behind.
        if sandboxed {
            return Err(Refusal::new(
                "a sandbox of macOS holds this program, as the lock does a member's: run `co start` in a terminal of your own",
            ));
        }
        Ok(program.start())
    }

    /// Refuses a role that the company's lock leaves out: a program outside it would hold that role's rights.
    fn leaves_free(&self, role: &str, name: &MemberName) -> Result<(), Refusal> {
        let lock = ShellToml::of(&self.build).map_err(Refusal::of)?.lock;
        let names = self.build.role_names().map_err(Refusal::of)?;
        let key = names.key(role).unwrap_or(role);
        match lock {
            Some(lock) if lock.on && !lock.who.holds(name.as_str(), key) => {
                Err(Refusal::new(format!(
                    "`[lock]` of build/shell.toml leaves {role} out, so no program is started as one"
                )))
            }
            _ => Ok(()),
        }
    }

    /// Whether the member stands on the staff already, with no program that runs.
    fn has(&self, role: &str, name: &MemberName) -> Result<bool, Refusal> {
        let roster = Roster::of(&**self.store.reading())?;
        let Some(member) = roster.member(name.as_str()) else {
            return Ok(false);
        };
        let names = self.build.role_names().map_err(Refusal::of)?;
        if member.harness != STARTED {
            return Err(Refusal::new(format!(
                "{name} is a member who was not started here: give another name"
            )));
        }
        if names.key(role) != Some(member.role.as_str()) {
            return Err(Refusal::new(format!(
                "{name} is a {}: give another name, or first run `co staff fire {name}`",
                names.called(&member.role)
            )));
        }
        match self.running(name)? {
            Some(program) => Err(Refusal::new(format!(
                "{name} runs already, as process {}: end it first, or give another name",
                program.pid.0
            ))),
            None => Ok(true),
        }
    }

    fn as_hire<'h>(role: &'h str, name: &'h MemberName, session: &'h str) -> Hire<'h> {
        Hire {
            session,
            name: name.as_str(),
            role,
            harness: STARTED,
        }
    }

    fn hire(&self, role: &str, name: &MemberName) -> Result<(), Refusal> {
        let session = StartedPrograms::session_of(name);
        let hire = Starts::as_hire(role, name, &session);
        let directory = self.staff.members()?.directory;
        if let Some(holder) = directory.loses(&hire) {
            return Err(Refusal::new(format!(
                "{name} is session {holder} in an open task, whose messages the member would get: give another name"
            )));
        }
        self.store.write(|write| {
            let hired = Roster::of(write)?.hire(hire, &self.build, self.clock.now())?;
            Ok::<_, Refusal>(write.add_rows(&[hired], HIRE)?)
        })?;
        Ok(())
    }
}

impl Handler for Starts {
    fn routes(&self) -> &'static [&'static str] {
        &[StartRoute::NAME]
    }

    fn handle(&self, caller: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        StartRoute::reply(ask, |start| self.start(caller, start))
    }
}
