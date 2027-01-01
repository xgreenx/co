//! The programs that run as members outside Claude Code, each started by hand in a terminal by `co start`.

use std::{
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    IfThere as _,
    MemberName,
    OfPath as _,
    Proc,
    ProcessStart,
    Replace as _,
    daemon::StoreId,
};

/// Who runs as which member: a file for each in the daemon's own folder, named by the member, that holds its program's
/// pid and start. A record counts while that very process runs.
#[derive(Clone, Debug)]
pub struct StartedPrograms {
    folder: PathBuf,
}

impl StartedPrograms {
    /// Those in `state`, the daemon's own folder.
    pub fn of(state: &Path) -> StartedPrograms {
        StartedPrograms {
            folder: state.join("started"),
        }
    }

    /// The session of the member started under this name.
    pub fn session_of(member: &MemberName) -> String {
        format!("local_{member}")
    }

    /// The session of the member whose program is the nearest one in `chain`, a process and those above it as the kernel
    /// gives them.
    pub fn session(&self, chain: &[Proc]) -> Option<String> {
        let records = self
            .all()
            .inspect_err(|error| tracing::warn!(folder = %self.folder.display(), %error, "co_store::roster::StartedPrograms::session: no started program names its member"))
            .ok()?;
        chain.iter().find_map(|proc| {
            let start = proc.start();
            let (member, _) = records.iter().find(|(_, program)| *program == start)?;
            Some(StartedPrograms::session_of(member))
        })
    }

    /// Whether a program of `chain` runs as a member of any store, whose daemons' folders are those of `state`. A record
    /// that does not read refuses the answer in the store at `own` alone, and so does that store where it is there and
    /// does not open: a record of another store is passed over and logged. The own store is read first, so a member found in
    /// another one hides no such refusal.
    pub fn any(state: &Path, own: Option<&Path>, chain: &[Proc]) -> io::Result<bool> {
        let own = own.map(|own| {
            let id = StoreId::of(own).map_err(|error| error.source);
            id.if_there().of(own)
        });
        let own = own.transpose()?.flatten();
        let runs = |records: Vec<(MemberName, ProcessStart)>| {
            let mut programs = records.iter().map(|(_, program)| program);
            programs.any(|program| chain.iter().any(|proc| proc.start() == *program))
        };
        if let Some(own) = &own
            && runs(StartedPrograms::of(&state.join(own.as_str())).all()?)
        {
            return Ok(true);
        }
        let Some(stores) = fs::read_dir(state).if_there()? else {
            return Ok(false);
        };
        for store in stores {
            let store = store?;
            let is_own = own
                .as_ref()
                .is_some_and(|own| store.file_name() == own.as_str());
            if is_own || !store.file_type()?.is_dir() {
                continue;
            }
            if runs(StartedPrograms::of(&store.path()).readable()) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The program that runs as `member` now.
    pub fn running(&self, member: &MemberName) -> io::Result<Option<ProcessStart>> {
        let read = StartedPrograms::read(&self.folder.join(member.as_str()))?;
        Ok(read.filter(ProcessStart::runs))
    }

    /// Records that `program` runs as `member`, in the place of the one before.
    pub fn keep(&self, member: &MemberName, program: &ProcessStart) -> io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        self.folder
            .join(member.as_str())
            .replace_with(&serde_json::to_vec(program)?)
    }

    fn all(&self) -> io::Result<Vec<(MemberName, ProcessStart)>> {
        self.each()?.into_iter().collect()
    }

    /// Those whose record reads; each other is logged.
    fn readable(&self) -> Vec<(MemberName, ProcessStart)> {
        let each = self.each().unwrap_or_else(|error| vec![Err(error)]);
        let read = each.into_iter().filter_map(|record| {
            record
                .inspect_err(|error| tracing::warn!(%error, "co_store::roster::StartedPrograms::readable: a record of another store is passed over"))
                .ok()
        });
        read.collect()
    }

    /// Each record, or why it does not read.
    fn each(&self) -> io::Result<Vec<io::Result<(MemberName, ProcessStart)>>> {
        let Some(entries) = fs::read_dir(&self.folder).if_there().of(&self.folder)?
        else {
            return Ok(Vec::new());
        };
        let mut records = Vec::new();
        for entry in entries {
            let entry = entry?;
            // A write under way stands beside the records under a name that is no member's.
            let name = entry.file_name().into_string().ok();
            let Some(member) = name.and_then(|name| name.parse().ok()) else {
                continue;
            };
            let read = StartedPrograms::read(&entry.path()).transpose();
            records.extend(read.map(|read| read.map(|program| (member, program))));
        }
        Ok(records)
    }

    fn read(path: &Path) -> io::Result<Option<ProcessStart>> {
        let read = fs::read(path).if_there().of(path)?;
        let program = read.map(|read| serde_json::from_slice(&read)).transpose();
        program.map_err(io::Error::from).of(path)
    }
}
