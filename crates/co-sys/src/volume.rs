//! A volume that macOS's disk arbitration mounts over a folder.

use std::{
    cell::Cell,
    ffi::{
        CString,
        c_void,
    },
    io,
    path::Path,
    ptr::{
        self,
        NonNull,
    },
};

use objc2_core_foundation::{
    CFRunLoop,
    CFURL,
    kCFRunLoopDefaultMode,
};
use objc2_disk_arbitration::{
    DADisk,
    DADissenter,
    DASession,
    kDADiskMountOptionDefault,
    kDAReturnSuccess,
};

/// The seconds in which an answer has to come, a hundred times what a mount takes.
const WAIT: f64 = 10.0;

/// A volume by its device, as `/dev/disk8s1`.
#[derive(Clone, Debug)]
pub struct Volume(CString);

/// What the arbitration answered: the status of its refusal, or that of a success. None until then.
type Answer = Cell<Option<i32>>;

/// Takes the answer into the [`Answer`] at `answer`, and ends the wait for it.
unsafe extern "C-unwind" fn answered(
    _: NonNull<DADisk>,
    refusal: *const DADissenter,
    answer: *mut c_void,
) {
    // SAFETY: `mounted_at` hands its own answer over, which outlives the wait, and this runs in that wait, on its thread.
    let answer = unsafe { &*answer.cast::<Answer>() };
    // SAFETY: the arbitration gives a refusal that lives as long as this call, or none.
    let refusal = unsafe { refusal.as_ref() };
    // SAFETY: the refusal is whole, as above.
    let status = refusal.map(|refusal| unsafe { refusal.status() });
    answer.set(Some(status.unwrap_or(kDAReturnSuccess)));
    if let Some(waits) = CFRunLoop::current() {
        waits.stop();
    }
}

impl Volume {
    /// That of the device at `path`.
    pub fn of(path: &str) -> io::Result<Volume> {
        Ok(Volume(CString::new(path)?))
    }

    /// Has it mounted over `folder`. A refusal says its status, which tells a sandbox's from another of macOS. The arbitration is
    /// asked for this volume alone; `diskutil` first asks it for every disk of the machine, and not each machine answers that.
    pub fn mounted_at(&self, folder: &Path) -> io::Result<()> {
        let lacks = |what: &str| io::Error::other(format!("no {what}"));
        let folder = CFURL::from_directory_path(folder).ok_or_else(|| lacks("folder"))?;
        let waits = CFRunLoop::current().ok_or_else(|| lacks("run loop"))?;
        // SAFETY: the framework sets this constant before any code of the program runs, and never again.
        let mode = unsafe { kCFRunLoopDefaultMode }.ok_or_else(|| lacks("mode"))?;
        // SAFETY: no allocator asks for the usual one.
        let session = unsafe { DASession::new(None) }.ok_or_else(|| lacks("session"))?;
        let device =
            NonNull::new(self.0.as_ptr().cast_mut()).ok_or_else(|| lacks("device"))?;
        // SAFETY: the device's name ends in a NUL and outlives the call, which only reads it.
        let disk = unsafe { DADisk::from_bsd_name(None, &session, device) }
            .ok_or_else(|| lacks("disk"))?;
        let answer = Answer::new(None);
        // SAFETY: the loop is this thread's own, and the session leaves it below.
        unsafe { session.schedule_with_run_loop(&waits, mode) };
        // SAFETY: `answered` has the callback's form. It runs in the wait below alone, which `answer` outlives.
        unsafe {
            disk.mount(
                Some(&folder),
                kDADiskMountOptionDefault,
                Some(answered),
                ptr::from_ref(&answer).cast_mut().cast(),
            );
        }
        CFRunLoop::run_in_mode(Some(mode), WAIT, false);
        // SAFETY: the session was put into this loop above. Out of it no callback reaches `answer`.
        unsafe { session.unschedule_from_run_loop(&waits, mode) };
        match answer.get() {
            Some(status) if status == kDAReturnSuccess => Ok(()),
            Some(status) => Err(io::Error::other(format!("refused: {status:#x}"))),
            None => Err(io::Error::from(io::ErrorKind::TimedOut)),
        }
    }
}
