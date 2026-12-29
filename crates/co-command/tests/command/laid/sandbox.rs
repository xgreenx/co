//! The sandbox of the application in Slack: what it can reach on the machine. A sandbox starts in no other, so on a member's
//! Mac these tests run outside of any, as the user of that Mac: only a test that starts a sandbox belongs in this module.

use std::{
    error::Error,
    fs,
    net::{
        TcpListener,
        UdpSocket,
    },
    os::unix::net::UnixListener,
    path::{
        Path,
        PathBuf,
    },
    process::{
        self,
        Command,
        Output,
    },
};

use co_command::laid::Laid;
use co_core::company::CHECKOUT;
use tempfile::TempDir;

use super::CompanyText as _;

type Outcome = Result<(), Box<dyn Error>>;

/// A made-up home with a file in each folder that counts here, the socket of the door, and the sandbox co lays.
struct Home {
    folder: PathBuf,
    door: UnixListener,
    sandbox: PathBuf,
    _kept: TempDir,
}

impl Home {
    fn open() -> Result<Home, Box<dyn Error>> {
        // A socket's path has room for 103 bytes: the folder for temporary files takes most of them.
        let kept = TempDir::new_in("/private/tmp")?;
        let folder = kept.path().canonicalize()?;
        for own in [
            ".config/co/slack",
            ".config/co/page",
            ".local/share/co/slack",
            "work",
        ] {
            fs::create_dir_all(folder.join(own))?;
            fs::write(folder.join(own).join("a"), "made up")?;
        }
        let sandbox = folder.join("sandbox");
        fs::write(&sandbox, Laid::SlackSandbox.company_text())?;
        Ok(Home {
            door: UnixListener::bind(folder.join("door"))?,
            sandbox,
            folder,
            _kept: kept,
        })
    }

    fn at(&self, path: &str) -> String {
        self.folder.join(path).display().to_string()
    }

    /// Whether `program` does its work with `args`, in the sandbox as the application.
    fn does(&self, program: &str, args: &[&str]) -> Result<bool, Box<dyn Error>> {
        self.does_beside(Path::new(program), program, args)
    }

    /// [`Home::does`] where `co` stands at another path than `program`.
    fn does_beside(
        &self,
        co: &Path,
        program: &str,
        args: &[&str],
    ) -> Result<bool, Box<dyn Error>> {
        Ok(self.runs(co, program, args)?.status.success())
    }

    /// Whether the sandbox itself refuses a connection to port 443 of `host`.
    fn refuses(&self, host: &str) -> Result<bool, Box<dyn Error>> {
        let curl = "/usr/bin/curl";
        let url = format!("https://{host}/");
        let done = self.runs(
            Path::new(curl),
            curl,
            &["-gsv", "--connect-timeout", "1", &url],
        )?;
        Ok(String::from_utf8(done.stderr)?.contains("Operation not permitted"))
    }

    fn runs(
        &self,
        co: &Path,
        program: &str,
        args: &[&str],
    ) -> Result<Output, Box<dyn Error>> {
        let names = [
            ("HOME", self.folder.as_path()),
            ("CO", co),
            ("GIT", Path::new("/bin/date")),
            ("CLAUDE", Path::new("/bin/echo")),
            ("DOOR", &self.folder.join("door")),
        ];
        let done = Command::new("sandbox-exec")
            .args(names.iter().flat_map(|(name, path)| {
                ["-D".to_owned(), format!("{name}={}", path.display())]
            }))
            .arg("-f")
            .arg(&self.sandbox)
            .arg(program)
            .args(args)
            .env_clear()
            .output()?;
        let said = String::from_utf8_lossy(&done.stderr);
        assert!(!said.contains("sandbox-exec:"), "{said}");
        Ok(done)
    }
}

/// Break: leave one of the four files out of the sandbox, or open the folder of one.
#[test]
fn the_application_in_slack_reads_what_co_reads_at_its_start() -> Outcome {
    let home = Home::open()?;
    let co = home.folder.join("work/co-1");
    let build = format!("{CHECKOUT}/build");
    fs::create_dir_all(home.folder.join(&build))?;
    let read = |file: &str| {
        fs::write(home.folder.join(file), "made up")?;
        home.does_beside(
            &co,
            "/usr/bin/curl",
            &["-sf", &format!("file://{}", home.at(file))],
        )
    };
    for file in [
        "work/co-1.toml".to_owned(),
        format!("{build}/routing.toml"),
        format!("{build}/approvals.toml"),
        format!("{build}/roles.toml"),
    ] {
        assert!(read(&file)?, "{file} stays closed");
    }
    for file in ["work/co-2.toml".to_owned(), format!("{build}/page.toml")] {
        assert!(!read(&file)?, "{file} is open");
    }
    Ok(())
}

/// Break: take out the `deny` of files, `network*`, `mach-lookup`, `process-exec*` or `signal`, or open one folder more.
/// The others are not tried alone: `mach-lookup` stops what `lsopen` and `user-preference*` do.
#[test]
fn the_application_in_slack_reaches_its_own_folder_the_clones_and_the_door() -> Outcome {
    let home = Home::open()?;
    let beside = UnixListener::bind(home.folder.join("beside"))?;
    let local = TcpListener::bind("127.0.0.1:0")?;
    let port = local.local_addr()?.port().to_string();

    assert!(home.does("/bin/cat", &[&home.at(".config/co/slack/a")])?);
    assert!(home.does("/bin/cat", &[&home.at(".local/share/co/slack/a")])?);
    assert!(!home.does("/bin/cat", &[&home.at(".config/co/page/a")])?);
    assert!(!home.does("/bin/cat", &[&home.at("work/a")])?);
    assert!(!home.does("/bin/ls", &[&home.at("")])?);

    assert!(home.does("/usr/bin/touch", &[&home.at(".config/co/slack/b")])?);
    assert!(!home.does("/usr/bin/touch", &[&home.at(".local/share/co/slack/b")])?);
    assert!(!home.does("/usr/bin/touch", &[&home.at("work/b")])?);

    for (started, starts) in [
        ("/bin/date", true),
        ("/bin/echo", true),
        ("/usr/bin/true", false),
    ] {
        assert_eq!(home.does("/usr/bin/env", &[started])?, starts, "{started}");
    }
    // macOS starts an application outside the sandbox.
    let application = home.folder.join(".config/co/slack/A.app/Contents/MacOS");
    fs::create_dir_all(&application)?;
    fs::copy("/usr/bin/true", application.join("A"))?;
    assert!(!home.does("/usr/bin/open", &["-g", &home.at(".config/co/slack/A.app")])?);

    // The accounts' names are open. Closed are a service that says more of them, the settings of other programs, and a
    // process outside.
    let own = String::from_utf8(Command::new("/usr/bin/id").arg("-un").output()?.stdout)?;
    assert!(home.does("/usr/bin/id", &["-u", own.trim()])?, "{own}");
    assert!(!home.does(
        "/usr/bin/dscl",
        &[".", "-read", "/Groups/wheel", "PrimaryGroupID"]
    )?);
    assert!(!home.does("/usr/bin/defaults", &["read", "-g", "AppleLanguages"])?);
    // A write may end well and keep nothing: only a read from outside tells.
    let setting = ["co.made-up", "a"];
    home.does(
        "/usr/bin/defaults",
        &[&["write"], &setting[..], &["1"]].concat(),
    )?;
    let kept = Command::new("/usr/bin/defaults")
        .arg("read")
        .args(setting)
        .output()?;
    if kept.status.success() {
        Command::new("/usr/bin/defaults")
            .arg("delete")
            .args(setting)
            .status()?;
        panic!("a setting was written outside");
    }
    assert!(!home.does("/bin/kill", &["-0", &process::id().to_string()])?);

    assert!(!home.does("/usr/bin/nc", &["-z", "127.0.0.1", &port])?);
    home.door.set_nonblocking(true)?;
    beside.set_nonblocking(true)?;
    home.does("/usr/bin/nc", &["-zU", &home.at("door")])?;
    home.does("/usr/bin/nc", &["-zU", &home.at("beside")])?;
    assert!(home.door.accept().is_ok(), "the door stays closed");
    assert!(beside.accept().is_err(), "another program's socket is open");
    Ok(())
}

/// Break: open `tcp` in place of `tcp4`, or move the line of the sockets below the two of the servers.
#[test]
fn the_application_in_slack_reaches_no_server_of_this_mac() -> Outcome {
    let home = Home::open()?;
    // Connecting sends nothing: it picks the address that this machine has outside.
    let outside = UdpSocket::bind("0.0.0.0:0")?;
    outside.connect("192.0.2.1:9")?;
    let own = outside.local_addr()?.ip().to_string();
    let mapped = format!("[::ffff:{own}]");
    for host in [
        "localhost",
        "127.0.0.1",
        "[::1]",
        "[::ffff:127.0.0.1]",
        &own,
        &mapped,
    ] {
        assert!(home.refuses(host)?, "{host} is open");
    }
    // An address set aside for documents, where nothing answers.
    assert!(!home.refuses("192.0.2.1")?, "another machine is closed");
    Ok(())
}
