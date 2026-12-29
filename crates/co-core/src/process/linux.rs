//! Linux: /proc gives every process's parent, start, executable, argv and environment.

use rustix::param::clock_ticks_per_second;
use std::{
    collections::BTreeMap,
    fs,
    path::{
        Path,
        PathBuf,
    },
};

use super::{
    Pid,
    Proc,
};

impl Pid {
    fn folder(self) -> PathBuf {
        Path::new("/proc").join(self.0.to_string())
    }

    /// The fields of its `stat` after the program's name, which may hold spaces and parentheses.
    fn stat(self) -> Option<Vec<String>> {
        let text = fs::read_to_string(self.folder().join("stat")).ok()?;
        let (_, rest) = text.rsplit_once(')')?;
        Some(rest.split_whitespace().map(str::to_owned).collect())
    }

    /// The process, or none when no such process runs.
    pub fn read(self) -> Option<Proc> {
        let folder = self.folder();
        let stat = self.stat()?;
        // A process that exited stays a zombie until its parent waits on it, and an orphan's reaper may never wait.
        if matches!(stat.first()?.as_str(), "Z" | "X") {
            return None;
        }
        let ppid = Pid(stat.get(1)?.parse().ok()?);
        let ticks: i64 = stat.get(19)?.parse().ok()?;
        let argv = nul_words(&fs::read(folder.join("cmdline")).ok()?);
        let booted: i64 = fs::read_to_string("/proc/stat")
            .ok()?
            .lines()
            .find_map(|line| line.strip_prefix("btime")?.trim().parse().ok())?;
        let exe = fs::read_link(folder.join("exe"))
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let env: BTreeMap<String, String> = fs::read(folder.join("environ"))
            .map(|raw| {
                nul_words(&raw)
                    .into_iter()
                    .filter_map(|e| {
                        e.split_once('=').map(|(k, v)| (k.to_owned(), v.to_owned()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let hertz = i64::try_from(clock_ticks_per_second())
            .unwrap_or(100)
            .max(1);
        let since = booted + ticks / hertz;
        Some(Proc {
            pid: self,
            ppid,
            exe,
            argv,
            env: (!env.is_empty()).then_some(env),
            since,
        })
    }
}

impl Proc {
    /// Each process that this user may read.
    pub fn every() -> Vec<Proc> {
        let named = fs::read_dir("/proc").into_iter().flatten().flatten();
        named
            .filter_map(|entry| Pid(entry.file_name().to_str()?.parse().ok()?).read())
            .collect()
    }
}

fn nul_words(raw: &[u8]) -> Vec<String> {
    let mut words: Vec<String> = raw
        .split(|&b| b == 0)
        .map(|w| String::from_utf8_lossy(w).into_owned())
        .collect();
    words.pop();
    words
}
