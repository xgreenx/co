//! macOS: sysinfo reads a process of this user (its parent, start, executable, argv and environment).

use std::{
    collections::BTreeMap,
    ffi::OsStr,
};

use sysinfo::{
    Pid as SysPid,
    Process,
    ProcessRefreshKind,
    ProcessStatus,
    ProcessesToUpdate,
    System as Table,
    UpdateKind,
};

use super::{
    Pid,
    Proc,
};

impl Pid {
    /// The process, or none when no such process runs.
    pub fn read(self) -> Option<Proc> {
        let id = SysPid::from_u32(u32::try_from(self.0).ok()?);
        let table = Proc::table(ProcessesToUpdate::Some(&[id]));
        Proc::of(self, table.process(id)?)
    }
}

impl Proc {
    /// Each process that this user may read.
    pub fn every() -> Vec<Proc> {
        let table = Proc::table(ProcessesToUpdate::All);
        let read = table.processes().iter().filter_map(|(id, process)| {
            Proc::of(Pid(i32::try_from(id.as_u32()).ok()?), process)
        });
        read.collect()
    }

    /// `which` as the system has them now.
    fn table(which: ProcessesToUpdate<'_>) -> Table {
        let kind = ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_environ(UpdateKind::Always)
            .with_exe(UpdateKind::Always);
        let mut table = Table::new();
        table.refresh_processes_specifics(which, true, kind);
        table
    }

    /// What `process`, of the id `pid`, is; none once it exited.
    fn of(pid: Pid, process: &Process) -> Option<Proc> {
        // A process that exited stays a zombie until its parent waits on it, and an orphan's reaper may never wait.
        if process.status() == ProcessStatus::Zombie {
            return None;
        }
        let ppid = Pid(process
            .parent()
            .and_then(|p| i32::try_from(p.as_u32()).ok())?);
        let since = i64::try_from(process.start_time()).ok()?;
        let text = |w: &OsStr| w.to_string_lossy().into_owned();
        let env: BTreeMap<String, String> = process
            .environ()
            .iter()
            .filter_map(|e| {
                let entry = text(e);
                let (name, value) = entry.split_once('=')?;
                Some((name.to_owned(), value.to_owned()))
            })
            .collect();
        Some(Proc {
            pid,
            ppid,
            exe: process
                .exe()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            argv: process.cmd().iter().map(|w| text(w)).collect(),
            env: (!env.is_empty()).then_some(env),
            since,
        })
    }
}
