//! macOS: sysinfo reads a process of this user (its parent, start, executable, argv and environment).

use std::{
    collections::BTreeMap,
    ffi::OsStr,
};

use sysinfo::{
    Pid as SysPid,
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
        let kind = ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_environ(UpdateKind::Always)
            .with_exe(UpdateKind::Always);
        let mut table = Table::new();
        table.refresh_processes_specifics(ProcessesToUpdate::Some(&[id]), true, kind);
        let process = table.process(id)?;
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
            pid: self,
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
