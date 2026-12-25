//! A process by its pid: the pid version it runs with now, the file it runs, and its process table entry.

#[cfg(target_os = "macos")]
use std::ffi::OsString;
#[cfg(target_os = "macos")]
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

/// `PROC_PIDUNIQIDENTIFIERINFO`, `proc_pidinfo`'s flavor that answers a process's ids, its pid version among them.
#[cfg(target_os = "macos")]
const UNIQUE_IDS: libc::c_int = 17;

/// xnu's `struct proc_uniqidentifierinfo`; `idversion` is the pid version a process's audit token carries.
#[cfg(target_os = "macos")]
#[repr(C)]
#[derive(Default)]
struct UniqueIds {
    uuid: [u8; 16],
    unique_id: u64,
    parent_unique_id: u64,
    idversion: i32,
    orig_parent_idversion: i32,
    reserved: [u64; 2],
}

/// A process by its pid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Process(pub i32);

/// What the process table holds of a process, read without its memory: when it started, whether it exited, and its
/// name. An exec keeps the pid and the start but names the new program.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Entry {
    /// When it started, in seconds since the epoch.
    pub since: i64,
    /// Whether it exited and waits for its parent to reap it.
    pub exited: bool,
    /// The name the kernel gave it from its program at exec.
    pub name: String,
}

impl Process {
    /// The pid version of the process at this pid now, as its audit token names it; none when no process runs at
    /// it or it is another user's.
    #[cfg(target_os = "macos")]
    pub fn version(self) -> Option<i32> {
        let mut ids = UniqueIds::default();
        let size = size_of::<UniqueIds>() as libc::c_int;
        // SAFETY: `ids` is a `repr(C)` struct of `size` bytes that outlives the call; proc_pidinfo writes at most
        // `size` bytes into it and returns how many it wrote.
        let written = unsafe { libc::proc_pidinfo(self.0, UNIQUE_IDS, 0, (&raw mut ids).cast(), size) };
        (written == size).then_some(ids.idversion)
    }

    /// The process's entry in the process table: `proc_pidinfo`'s `PROC_PIDTBSDINFO`. None when no process runs at
    /// this pid or it is another user's.
    #[cfg(target_os = "macos")]
    pub fn entry(self) -> Option<Entry> {
        // SAFETY: `proc_bsdinfo` is plain C data, for which all-zero bytes are a value.
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = size_of::<libc::proc_bsdinfo>() as libc::c_int;
        // SAFETY: `info` is a `repr(C)` struct of `size` bytes that outlives the call; proc_pidinfo writes at most
        // `size` bytes into it and returns how many it wrote.
        let written = unsafe { libc::proc_pidinfo(self.0, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
        if written != size {
            return None;
        }
        let text = |chars: &[libc::c_char]| {
            let bytes: Vec<u8> = chars
                .iter()
                .take_while(|c| **c != 0)
                .map(|c| c.to_ne_bytes()[0])
                .collect();
            String::from_utf8_lossy(&bytes).into_owned()
        };
        let name = Some(text(&info.pbi_name))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| text(&info.pbi_comm));
        Some(Entry {
            since: i64::try_from(info.pbi_start_tvsec).ok()?,
            exited: info.pbi_status == libc::SZOMB,
            name,
        })
    }

    /// The process's entry in the process table: `/proc/<pid>/stat`. None when no process runs at this pid.
    #[cfg(not(target_os = "macos"))]
    pub fn entry(self) -> Option<Entry> {
        let stat = std::fs::read_to_string(format!("/proc/{}/stat", self.0)).ok()?;
        // `pid (name) state ppid …`: the name may hold spaces and parentheses, so it ends at the last `)`.
        let (head, rest) = stat.rsplit_once(')')?;
        let name = head.split_once('(')?.1.to_owned();
        let fields: Vec<&str> = rest.split_whitespace().collect();
        // After the name, the state is the first field and the start, in clock ticks since boot, the twentieth.
        let exited = matches!(*fields.first()?, "Z" | "X");
        let ticks: i64 = fields.get(19)?.parse().ok()?;
        let booted: i64 = std::fs::read_to_string("/proc/stat")
            .ok()?
            .lines()
            .find_map(|line| line.strip_prefix("btime")?.trim().parse().ok())?;
        // SAFETY: sysconf reads a constant of the system and writes no memory.
        let hertz: i64 = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1);
        Some(Entry {
            since: booted + ticks / hertz,
            exited,
            name,
        })
    }

    /// The memory the process holds, in bytes, as Activity Monitor and `footprint` count it: what is its own, the
    /// compressed part too. None when no process runs at this pid or it is another user's.
    #[cfg(target_os = "macos")]
    pub fn memory(self) -> Option<u64> {
        // SAFETY: `rusage_info_v4` is plain C data, for which all-zero bytes are a value.
        let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
        // SAFETY: `info` is the `repr(C)` struct of the flavor asked for and outlives the call; proc_pid_rusage writes
        // that struct alone and returns 0 once it has.
        let failed = unsafe { libc::proc_pid_rusage(self.0, libc::RUSAGE_INFO_V4, (&raw mut info).cast()) };
        (failed == 0).then_some(info.ri_phys_footprint)
    }

    /// The memory the process holds, in bytes: what is its own, the swapped part too. None when no process runs at this
    /// pid.
    #[cfg(not(target_os = "macos"))]
    pub fn memory(self) -> Option<u64> {
        let status = std::fs::read_to_string(format!("/proc/{}/status", self.0)).ok()?;
        let kib = |name: &str| -> Option<u64> {
            let line = status.lines().find_map(|line| line.strip_prefix(name))?;
            line.split_whitespace().next()?.parse().ok()
        };
        Some((kib("RssAnon:")? + kib("VmSwap:")?) * 1024)
    }

    /// Off macOS no pid version is read.
    #[cfg(not(target_os = "macos"))]
    pub fn version(self) -> Option<i32> {
        None
    }

    /// The file the process runs, as the kernel holds it: a link it was started through is resolved, so a link
    /// turned since names another file. None when no process runs at this pid or it is another user's.
    #[cfg(target_os = "macos")]
    pub fn file(self) -> Option<PathBuf> {
        let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        let size = u32::try_from(path.len()).ok()?;
        // SAFETY: `path` is a buffer of `size` bytes that outlives the call; proc_pidpath writes at most `size` bytes
        // into it and returns how many it wrote, or 0 on failure.
        let written = unsafe { libc::proc_pidpath(self.0, path.as_mut_ptr().cast(), size) };
        let written = usize::try_from(written).ok().filter(|written| *written > 0)?;
        path.truncate(written);
        Some(PathBuf::from(OsString::from_vec(path)))
    }

    /// The file the process runs, as the kernel holds it: a link it was started through is resolved, so a link
    /// turned since names another file. None when no process runs at this pid or it is another user's.
    #[cfg(not(target_os = "macos"))]
    pub fn file(self) -> Option<PathBuf> {
        std::fs::read_link(format!("/proc/{}/exe", self.0)).ok()
    }
}
