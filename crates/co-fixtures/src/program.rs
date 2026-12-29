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
    path::{
        Path,
        PathBuf,
    },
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

    /// The script `text` for `/bin/sh`, which stays in this place: it is a link to a program that is there since the build,
    /// and its text stands beside it. macOS checks each new program at its first start, one after another, so where many
    /// tests run one waits for longer than `gh` may take.
    fn stand_in(&self, text: &str) -> io::Result<()>;

    /// The text of the script or stand-in here.
    fn text(&self) -> io::Result<String>;

    /// A copy of the program `from`.
    fn copy_of(&self, from: &Path) -> io::Result<()>;

    /// The login in `home` that nobody may read, and this `gh`, a script, then ends before it does anything where it would
    /// read its settings there, as the real one does with a token too.
    fn login_closes(&self, home: &Path) -> io::Result<()>;
}

impl Program for Path {
    fn stand_in(&self, text: &str) -> io::Result<()> {
        if !text.starts_with("#!/bin/sh\n") {
            return Err(io::Error::other("a stand-in is a script for /bin/sh"));
        }
        fs::write(beside(self)?, text)?;
        Writer::link(self)?.end()
    }

    fn script(&self, text: &str) -> io::Result<()> {
        let beside = beside(self)?;
        if beside.exists() {
            fs::remove_file(beside)?;
        }
        let mut writer = Writer::start(self, Stdio::piped())?;
        if let Some(mut input) = writer.0.stdin.take() {
            input.write_all(text.as_bytes())?;
        }
        writer.end()
    }

    fn text(&self) -> io::Result<String> {
        let beside = beside(self)?;
        fs::read_to_string(if beside.exists() { &beside } else { self })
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
        self.stand_in(&self.text()?.replacen("#!/bin/sh\n", reads, 1))
    }
}

/// Where the text of the script at `path` stands.
fn beside(path: &Path) -> io::Result<PathBuf> {
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    Ok(path.with_file_name(format!(".{}.text", name.display())))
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

    /// One that puts the program of every stand-in at `path`: a link, or a copy on another disk.
    fn link(path: &Path) -> io::Result<Self> {
        let link = r#"rm -f "$2" && { ln "$1" "$2" 2>/dev/null || cp "$1" "$2"; }"#;
        let child = Command::new("/bin/sh")
            .args(["-c", link, "sh", concat!(env!("OUT_DIR"), "/stand-in")])
            .arg(path)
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
