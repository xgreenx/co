//! A process by its pid: the pid version it runs with now, the file it runs, and its process table entry.

#[cfg(target_os = "macos")]
use std::ffi::OsString;
#[cfg(target_os = "linux")]
use std::os::fd::{
    AsRawFd as _,
    BorrowedFd,
    FromRawFd as _,
    OwnedFd,
};
#[cfg(target_os = "macos")]
use std::os::unix::ffi::OsStringExt;
#[cfg(target_os = "linux")]
use std::os::unix::fs::MetadataExt as _;
#[cfg(target_os = "macos")]
use std::ptr;
use std::{
    ffi::CStr,
    io,
    path::PathBuf,
    time::Duration,
};

#[cfg(target_os = "linux")]
use rustix::event::{
    PollFd,
    PollFlags,
    Timespec,
    poll,
};
#[cfg(target_os = "linux")]
use rustix::process::getuid;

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

/// `SANDBOX_FILTER_GLOBAL_NAME` of libsystem_sandbox: the question is of a service's name.
#[cfg(target_os = "macos")]
const GLOBAL_NAME: libc::c_int = 2;

/// `PROC_UID_ONLY`, `proc_listpids`'s kind that answers the processes of one user.
#[cfg(target_os = "macos")]
const OF_USER: u32 = 4;

#[cfg(target_os = "macos")]
unsafe extern "C" {
    /// The flag by which a question is not written to the system's log.
    static SANDBOX_CHECK_NO_REPORT: libc::c_int;

    /// Asks the kernel whether the sandbox of `pid` allows `operation`: 0 where it does or where it has none, 1 where it
    /// does not, -1 where there is no answer. libsystem_sandbox, which every program is linked with, holds it.
    fn sandbox_check(
        pid: libc::c_int,
        operation: *const libc::c_char,
        filter: libc::c_int,
        ...
    ) -> libc::c_int;
}

/// The program that tells the open files and ports of each process. macOS keeps it where the search path of a program that
/// launchd starts does not look.
pub const LSOF: &str = if cfg!(target_os = "macos") {
    "/usr/sbin/lsof"
} else {
    "lsof"
};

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

/// A socket whose other end is another program.
#[cfg(target_os = "linux")]
trait Peered {
    /// What the kernel holds of the peer under `option`.
    fn peer_option<T: Copy>(&self, option: libc::c_int) -> io::Result<T>;
}

#[cfg(target_os = "linux")]
impl Peered for BorrowedFd<'_> {
    fn peer_option<T: Copy>(&self, option: libc::c_int) -> io::Result<T> {
        let mut value = std::mem::MaybeUninit::<T>::uninit();
        let size = size_of::<T>() as libc::socklen_t;
        let mut written = size;
        // SAFETY: `value` has room for `size` bytes and outlives the call; the kernel writes at most `written` bytes into it
        // and says there how many it wrote.
        let failed = unsafe {
            libc::getsockopt(
                self.as_raw_fd(),
                libc::SOL_SOCKET,
                option,
                value.as_mut_ptr().cast(),
                &raw mut written,
            )
        };
        if failed != 0 {
            return Err(io::Error::last_os_error());
        }
        if written != size {
            return Err(io::Error::other(
                "the kernel answers another size for the socket's peer",
            ));
        }
        // SAFETY: the kernel wrote all `size` bytes, and each caller's `T` is plain C data.
        Ok(unsafe { value.assume_init() })
    }
}

impl Process {
    /// Each process of this user.
    #[cfg(target_os = "macos")]
    pub fn of_user() -> io::Result<Vec<Process>> {
        // SAFETY: getuid takes nothing and cannot fail.
        let user = unsafe { libc::getuid() };
        // SAFETY: without a buffer the call writes nothing and answers how many bytes the pids take.
        let bytes = unsafe { libc::proc_listpids(OF_USER, user, ptr::null_mut(), 0) };
        let size = size_of::<libc::pid_t>();
        // Room for those that start meanwhile.
        let mut pids =
            vec![0 as libc::pid_t; usize::try_from(bytes).unwrap_or(0) / size + 256];
        let room = libc::c_int::try_from(pids.len() * size).map_err(io::Error::other)?;
        // SAFETY: `pids` has `room` bytes and outlives the call, which writes at most those and answers how many it wrote.
        let written =
            unsafe { libc::proc_listpids(OF_USER, user, pids.as_mut_ptr().cast(), room) };
        if written <= 0 {
            return Err(io::Error::last_os_error());
        }
        pids.truncate(usize::try_from(written).unwrap_or(0) / size);
        Ok(pids
            .into_iter()
            .filter(|pid| *pid > 0)
            .map(Process)
            .collect())
    }

    /// Each process of this user: the folders of `/proc` that are theirs.
    #[cfg(target_os = "linux")]
    pub fn of_user() -> io::Result<Vec<Process>> {
        let user = getuid().as_raw();
        let entries = std::fs::read_dir("/proc")?.flatten();
        Ok(entries
            .filter(|entry| entry.metadata().is_ok_and(|held| held.uid() == user))
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok().map(Process))
            .collect())
    }

    /// Whether its sandbox lets it look up the service `name`; true too where it runs in none. None where no process runs
    /// at this pid.
    #[cfg(target_os = "macos")]
    pub fn may_look_up(self, name: &CStr) -> Option<bool> {
        // SAFETY: the library sets it once, before any code of the program runs.
        let quiet = unsafe { SANDBOX_CHECK_NO_REPORT };
        // SAFETY: both texts end with a zero byte and outlive the call, which reads them alone; the filter says that one
        // text follows.
        let answer = unsafe {
            sandbox_check(
                self.0,
                c"mach-lookup".as_ptr(),
                GLOBAL_NAME | quiet,
                name.as_ptr(),
            )
        };
        match answer {
            0 => Some(true),
            1 => Some(false),
            _ => None,
        }
    }

    /// Whether its sandbox lets it look up the service `name`: Linux has neither, so nothing forbids it.
    #[cfg(target_os = "linux")]
    pub fn may_look_up(self, _name: &CStr) -> Option<bool> {
        self.entry().map(|_| true)
    }

    /// Whether a sandbox of macOS holds this process, or none runs at the pid. Each program that a held one starts is
    /// held too, also once its parents are gone.
    #[cfg(target_os = "macos")]
    pub fn sandboxed(self) -> bool {
        // SAFETY: with no operation the call reads no further argument; it reads the kernel's answer on the pid alone.
        unsafe { sandbox_check(self.0, ptr::null(), 0) != 0 }
    }

    /// Whether a sandbox of macOS holds this process: nowhere else.
    #[cfg(not(target_os = "macos"))]
    pub fn sandboxed(self) -> bool {
        false
    }

    /// The pid version of the process at this pid now, as its audit token names it; none when no process runs at
    /// it or it is another user's.
    #[cfg(target_os = "macos")]
    pub fn version(self) -> Option<i32> {
        let mut ids = UniqueIds::default();
        let size = size_of::<UniqueIds>() as libc::c_int;
        // SAFETY: `ids` is a `repr(C)` struct of `size` bytes that outlives the call; proc_pidinfo writes at most
        // `size` bytes into it and returns how many it wrote.
        let written = unsafe {
            libc::proc_pidinfo(self.0, UNIQUE_IDS, 0, (&raw mut ids).cast(), size)
        };
        (written == size).then_some(ids.idversion)
    }

    /// The process's entry in the process table: `proc_pidinfo`'s `PROC_PIDTBSDINFO`. None when no process runs at
    /// this pid or it is another user's.
    #[cfg(target_os = "macos")]
    pub fn entry(self) -> Option<Entry> {
        let info = self.table()?;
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

    /// The process that started it, or the one that took it over once that was gone. None when no process runs at this pid or
    /// it is another user's.
    #[cfg(target_os = "macos")]
    pub(crate) fn parent(self) -> Option<Process> {
        let parent = self.table()?.pbi_ppid;
        i32::try_from(parent).ok().map(Process)
    }

    /// The process that started it, or the one that took it over once that was gone. None when no process runs at this pid.
    #[cfg(not(target_os = "macos"))]
    pub(crate) fn parent(self) -> Option<Process> {
        let stat = std::fs::read_to_string(format!("/proc/{}/stat", self.0)).ok()?;
        // After the name, which ends at the last `)`, the parent is the second field.
        let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
        fields.nth(1)?.parse().ok().map(Process)
    }

    /// The memory the process holds, in bytes, as Activity Monitor and `footprint` count it: what is its own, the
    /// compressed part too. None when no process runs at this pid or it is another user's.
    #[cfg(target_os = "macos")]
    pub fn memory(self) -> Option<u64> {
        self.usage().map(|usage| usage.ri_phys_footprint)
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

    /// What the process table holds of it.
    #[cfg(target_os = "macos")]
    fn table(self) -> Option<libc::proc_bsdinfo> {
        // SAFETY: `proc_bsdinfo` is plain C data, for which all-zero bytes are a value.
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = size_of::<libc::proc_bsdinfo>() as libc::c_int;
        // SAFETY: `info` is a `repr(C)` struct of `size` bytes that outlives the call; proc_pidinfo writes at most
        // `size` bytes into it and returns how many it wrote.
        let written = unsafe {
            libc::proc_pidinfo(
                self.0,
                libc::PROC_PIDTBSDINFO,
                0,
                (&raw mut info).cast(),
                size,
            )
        };
        (written == size).then_some(info)
    }

    /// Whether the process is in the background class, whose threads macOS keeps on the slow cores and at the lowest
    /// priority. None when no process runs at this pid or it is another user's.
    #[cfg(target_os = "macos")]
    pub fn background(self) -> Option<bool> {
        /// xnu's `PROC_FLAG_DARWINBG` and `PROC_FLAG_EXT_DARWINBG`: it entered the class itself, or another put it there. The
        /// priority of its task does not tell: a server that left its starter has the usual one, and threads at the lowest.
        const BACKGROUND: u32 = 0x8000 | 0x1_0000;
        self.table().map(|info| info.pbi_flags & BACKGROUND != 0)
    }

    /// What the kernel counts of the process, also once it exited, until its parent waits on it.
    #[cfg(target_os = "macos")]
    fn usage(self) -> Option<libc::rusage_info_v4> {
        // SAFETY: `rusage_info_v4` is plain C data, for which all-zero bytes are a value.
        let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
        // SAFETY: `info` is the `repr(C)` struct of the flavor asked for and outlives the call; proc_pid_rusage writes
        // that struct alone and returns 0 once it has.
        let failed = unsafe {
            libc::proc_pid_rusage(self.0, libc::RUSAGE_INFO_V4, (&raw mut info).cast())
        };
        (failed == 0).then_some(info)
    }

    /// What the process has used, also once it exited, until its parent waits on it. None when no process has this pid or
    /// it is another user's.
    #[cfg(target_os = "macos")]
    pub fn spent(self) -> Option<Spent> {
        let info = self.usage()?;
        Some(Spent {
            own: Ticks(info.ri_user_time + info.ri_system_time).time()?,
            children: Ticks(info.ri_child_user_time + info.ri_child_system_time)
                .time()?,
            read: info.ri_diskio_bytesread,
        })
    }

    /// What the process has used, also once it exited, until its parent waits on it: `/proc/<pid>`. None when no process
    /// has this pid.
    #[cfg(not(target_os = "macos"))]
    pub fn spent(self) -> Option<Spent> {
        let stat = std::fs::read_to_string(format!("/proc/{}/stat", self.0)).ok()?;
        // After the name, which ends at the last `)`, the times are the twelfth field to the fifteenth, in clock ticks.
        let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
        let ticks = |at: usize| -> Option<u64> { fields.get(at)?.parse().ok() };
        // SAFETY: sysconf reads a constant of the system and writes no memory.
        let hertz = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) })
            .ok()?
            .max(1);
        let time = |ticks: u64| Duration::from_millis(ticks * 1000 / hertz);
        // An exited process's reads are told to nobody.
        let io =
            std::fs::read_to_string(format!("/proc/{}/io", self.0)).unwrap_or_default();
        let read = io
            .lines()
            .find_map(|line| line.strip_prefix("read_bytes: ")?.parse().ok());
        Some(Spent {
            own: time(ticks(11)? + ticks(12)?),
            children: time(ticks(13)? + ticks(14)?),
            read: read.unwrap_or_default(),
        })
    }

    /// The pid version of the process at this pid now: its start in clock ticks since boot, by its low bits, since Linux
    /// counts no uses of a pid. A pid comes round again only after every other one, long past one tick. None when no
    /// process runs at it.
    #[cfg(not(target_os = "macos"))]
    pub fn version(self) -> Option<i32> {
        let stat = std::fs::read_to_string(format!("/proc/{}/stat", self.0)).ok()?;
        Process::version_in(&stat)
    }

    /// The pid version in the text of a `/proc/<pid>/stat`.
    #[cfg(not(target_os = "macos"))]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the low bits tell two uses of a pid apart"
    )]
    fn version_in(stat: &str) -> Option<i32> {
        // After the name, which ends at the last `)`, the start is the twentieth field.
        let ticks: u64 = stat
            .rsplit_once(')')?
            .1
            .split_whitespace()
            .nth(19)?
            .parse()
            .ok()?;
        Some(ticks as i32)
    }

    /// The process that connected `socket`, and its pid version. The kernel's handle on it, `SO_PEERPIDFD`, shows that
    /// it still runs once its version is read, so the version is no later process's. An error where it exited, and
    /// [`io::ErrorKind::Unsupported`] where the kernel is older than Linux 6.5 and gives no handle.
    #[cfg(target_os = "linux")]
    pub fn connected(socket: BorrowedFd<'_>) -> io::Result<(Process, i32)> {
        let peer: libc::ucred = socket.peer_option(libc::SO_PEERCRED)?;
        let handle = socket.peer_option::<libc::c_int>(libc::SO_PEERPIDFD).map_err(|error| {
            if error.raw_os_error() == Some(libc::ENOPROTOOPT) {
                let needs = "this kernel does not tell which process connected: co needs Linux 6.5 or later";
                return io::Error::new(io::ErrorKind::Unsupported, needs);
            }
            error
        })?;
        // SAFETY: the kernel opened `handle` for this call, and nothing else holds it.
        let handle = unsafe { OwnedFd::from_raw_fd(handle) };
        let process = Process(peer.pid);
        let version = Process::version_in(&std::fs::read_to_string(format!(
            "/proc/{}/stat",
            peer.pid
        ))?);
        // The handle is readable once its process exited.
        let now = Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        let exited = poll(&mut [PollFd::new(&handle, PollFlags::IN)], Some(&now))? > 0;
        version
            .filter(|_| !exited)
            .map(|version| (process, version))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "the process that connected has exited",
                )
            })
    }

    /// The file the process runs, as the kernel holds it: a link it was started through is resolved, so a link
    /// turned since names another file. None when no process runs at this pid or it is another user's.
    #[cfg(target_os = "macos")]
    pub fn file(self) -> Option<PathBuf> {
        let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        let size = u32::try_from(path.len()).ok()?;
        // SAFETY: `path` is a buffer of `size` bytes that outlives the call; proc_pidpath writes at most `size` bytes
        // into it and returns how many it wrote, or 0 on failure.
        let written =
            unsafe { libc::proc_pidpath(self.0, path.as_mut_ptr().cast(), size) };
        let written = usize::try_from(written)
            .ok()
            .filter(|written| *written > 0)?;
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

/// What a process has used of the machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spent {
    /// Its own processor time.
    pub own: Duration,
    /// That of the programs it started and waited for, and of theirs.
    pub children: Duration,
    /// The bytes it read from a disk itself: what was still in memory counts for nothing.
    pub read: u64,
}

/// A time as the kernel of macOS counts it, in units that differ from one processor to the next.
#[cfg(target_os = "macos")]
struct Ticks(u64);

#[cfg(target_os = "macos")]
impl Ticks {
    #[expect(deprecated, reason = "libc names another crate for this one call")]
    fn time(&self) -> Option<Duration> {
        let mut unit = libc::mach_timebase_info { numer: 0, denom: 0 };
        // SAFETY: the call writes the two numbers of `unit`, which outlives it.
        let failed = unsafe { libc::mach_timebase_info(&raw mut unit) };
        if failed != 0 || unit.denom == 0 {
            return None;
        }
        let nanos = u128::from(self.0) * u128::from(unit.numer) / u128::from(unit.denom);
        u64::try_from(nanos).ok().map(Duration::from_nanos)
    }
}
