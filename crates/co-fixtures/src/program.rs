//! `Program`: a program a test puts at a path and runs.

use std::{
    fs::{
        self,
        File,
        Permissions,
    },
    io::{
        self,
        Write,
    },
    os::unix::fs::PermissionsExt as _,
    path::Path,
    process::{
        Child,
        Command,
        Stdio,
    },
};

/// Puts an executable program at this path, a new file a process of its own writes. A file the test itself opens for
/// writing, even earlier at this path, goes to every child another of its threads forks meanwhile, and Linux runs no
/// file that is open for writing ("Text file busy").
pub trait Program {
    /// The script `text`.
    fn script(&self, text: &str) -> io::Result<()>;

    /// A copy of the program `from`.
    fn copy_of(&self, from: &Path) -> io::Result<()>;

    /// The login in `home` that nobody may read, and this `gh`, a script, then ends before it does anything where it would
    /// read its settings there, as the real one does with a token too.
    fn login_closes(&self, home: &Path) -> io::Result<()>;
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

    fn login_closes(&self, home: &Path) -> io::Result<()> {
        let settings = home.join(".config/gh");
        fs::create_dir_all(&settings)?;
        let login = settings.join("hosts.yml");
        fs::write(&login, "github.com:\n")?;
        fs::set_permissions(&login, Permissions::from_mode(0o000))?;
        let reads = "#!/bin/sh\nlogin=${GH_CONFIG_DIR:-$HOME/.config/gh}/hosts.yml\n\
                     if [ -e \"$login\" ] && [ ! -r \"$login\" ]; then\n\
                     echo \"failed to read configuration: open $login: permission denied\" >&2; exit 1\nfi\n";
        self.script(&fs::read_to_string(self)?.replacen("#!/bin/sh\n", reads, 1))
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
            return Err(io::Error::other(format!(
                "a test's program was not written: {ended}"
            )));
        }
        Ok(())
    }
}
