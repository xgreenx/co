//! A program that is not the installed co, which a test names as the caller.

use std::{
    io::{
        Read as _,
        Write as _,
    },
    process::{
        Child,
        Command,
        Stdio,
    },
};

/// `/bin/cat`, which runs until it is dropped.
pub(crate) struct OtherProgram(Child);

impl OtherProgram {
    /// One that runs. Linux may still name the file of its parent for a program just started, so it has to answer first.
    pub(crate) fn runs() -> OtherProgram {
        let mut cat = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("another program");
        let input = cat.stdin.as_mut().expect("its input");
        input.write_all(b"a").expect("a word");
        let mut said = [0];
        let output = cat.stdout.as_mut().expect("its output");
        output.read_exact(&mut said).expect("the word back");
        OtherProgram(cat)
    }

    /// The number of its process.
    pub(crate) fn id(&self) -> u32 {
        self.0.id()
    }
}

impl Drop for OtherProgram {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        self.0.wait().expect("it ends");
    }
}
