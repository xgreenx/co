//! macOS's system-wide notifications: a program posts a name, and each process registered for it hears so.

use std::{
    ffi::{
        CStr,
        c_char,
        c_int,
    },
    fs::File,
    io::{
        self,
        Read,
    },
    mem::ManuallyDrop,
    os::fd::FromRawFd,
};

unsafe extern "C" {
    fn notify_register_file_descriptor(
        name: *const c_char,
        notify_fd: *mut c_int,
        flags: c_int,
        out_token: *mut c_int,
    ) -> u32;
    fn notify_cancel(token: c_int) -> u32;
}

/// This process's registration for one name, from the time it is made until it is dropped.
#[derive(Debug)]
pub struct Notifications {
    // The library closes the descriptor when the registration is cancelled.
    posts: ManuallyDrop<File>,
    token: c_int,
}

impl Notifications {
    /// Hears of each post of `name` from now on.
    pub fn of(name: &CStr) -> io::Result<Notifications> {
        let (mut fd, mut token) = (-1, 0);
        // SAFETY: `name` ends in a NUL and outlives the call; the call writes one int to each of two locals of ours.
        let status = unsafe {
            notify_register_file_descriptor(name.as_ptr(), &mut fd, 0, &mut token)
        };
        if status != 0 {
            return Err(io::Error::other(format!(
                "{name:?} is not heard: notify status {status}"
            )));
        }
        // SAFETY: the call succeeded, so `fd` is open; `ManuallyDrop` leaves its closing to `notify_cancel`.
        let posts = ManuallyDrop::new(unsafe { File::from_raw_fd(fd) });
        Ok(Notifications { posts, token })
    }

    /// Waits for the next post; one made since the last wait ends it at once.
    pub fn wait(&mut self) -> io::Result<()> {
        self.posts.read_exact(&mut [0; size_of::<c_int>()])
    }
}

impl Drop for Notifications {
    fn drop(&mut self) {
        // SAFETY: the token is this registration's own and is cancelled once; nothing reads the descriptor after it.
        unsafe { notify_cancel(self.token) };
    }
}
