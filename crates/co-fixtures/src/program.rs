//! `Program`: a program a test puts at a path and runs.

use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// Puts an executable program at this path, a new file a process of its own writes. A file the test itself opens for
/// writing, even earlier at this path, goes to every child another of its threads forks meanwhile, and Linux runs no
/// file that is open for writing ("Text file busy").
pub trait Program {
    /// The script `text`.
    fn script(&self, text: &str) -> io::Result<()>;

    /// A copy of the program `from`.
    fn copy_of(&self, from: &Path) -> io::Result<()>;
}

impl Program for Path {
    fn script(&self, text: &str) -> io::Result<()> {
        let mut writer = Writer::start(self, Stdio::piped())?;
        if let Some(mut input) = writer.0.stdin.take() {
            input.write_all(text.as_bytes())?;
        }
        writer.end()
    }

    fn copy_of(&self, from: &Path) -> io::Result<()> {
        Writer::start(self, File::open(from)?.into())?.end()
    }
}

/// The process that writes a program.
struct Writer(Child);

impl Writer {
    /// One that writes `input` to `path`.
    fn start(path: &Path, input: Stdio) -> io::Result<Self> {
        let write = r#"rm -f "$1" && cat > "$1" && chmod 755 "$1""#;
        let child = Command::new("/bin/sh")
            .args(["-c", write, "sh"])
            .arg(path)
            .stdin(input)
            .spawn()?;
        Ok(Self(child))
    }

    /// Waits for it to end.
    fn end(mut self) -> io::Result<()> {
        let ended = self.0.wait()?;
        if !ended.success() {
            return Err(io::Error::other(format!("a test's program was not written: {ended}")));
        }
        Ok(())
    }
}
