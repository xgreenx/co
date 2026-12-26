//! `co docker` with docker's own words, over a stand-in of docker that prints what it is given.

use std::{
    env,
    error::Error,
    ffi::OsString,
    fs,
    path::Path,
    process::Command,
};

use co_fixtures::{
    Program as _,
    renamed::Renamed,
    tasks::TaskFolder,
};
use tempfile::TempDir;

use crate::{
    member::{
        Member,
        Takes as _,
    },
    ran::Ran,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// A docker that lists two options for `run --help`, and else prints its words and ends with 7.
const DOCKER: &str = "#!/bin/sh\n[ \"$1 $2\" != 'run --help' ] || { printf '  -v, --volume list  Bind\\n  --rm  Go\\n'; exit; }\n\
                      echo \"docker $*\"\nexit 7\n";
/// What containers see, and the labels they get.
const RULES: &str = "cores = 2\nmemory_gib = 2\nlongest = \"30m\"\nremind = \"5m\"\ngrace = \"5m\"\n\
                     [[mounts]]\npath = \"seen\"\nwritable = true\n";
const LABELS: &str = "[container]\ntest_of = \"shop.test-of\"\nkeep = \"shop.keep\"\nmember = \"shop.member\"\n";

/// A company of one developer, whose `PATH` has a stand-in of docker before the real one.
struct Desk {
    company: Renamed,
    home: TempDir,
    tasks: TaskFolder,
}

impl Desk {
    fn open() -> Outcome<Desk> {
        let desk = Desk {
            company: Renamed::open()?,
            home: tempfile::tempdir()?,
            tasks: TaskFolder::open(),
        };
        fs::write(desk.company.at("build/docker.toml"), RULES)?;
        fs::write(desk.company.at("build/shell.toml"), LABELS)?;
        desk.company
            .at("bin/co")
            .copy_of(Path::new(env!("CARGO_BIN_EXE_co")))?;
        for folder in ["real", "builds", "seen"] {
            fs::create_dir(desk.home.path().join(folder))?;
        }
        desk.home.path().join("real/docker").script(DOCKER)?;
        desk.home
            .path()
            .join("builds/docker")
            .script("#!/bin/sh\n# co shim\nexit 2\n")?;
        Ok(desk)
    }

    /// `co docker <words>`, typed at home in the session `session`.
    fn docker(&self, session: &str, words: &[&str]) -> Outcome<Ran> {
        let own = ["builds", "real"].map(|folder| self.home.path().join(folder));
        let others = env::var_os("PATH").unwrap_or_default();
        let path = own.into_iter().chain(env::split_paths(&others));
        let path: OsString = env::join_paths(path)?;
        let mut command = Command::new(self.company.at("bin/co"));
        command
            .arg("docker")
            .args(words)
            .env_clear()
            .env("PATH", path)
            .env("HOME", self.home.path())
            .env("CO_STORE", self.tasks.root())
            .env("CLAUDE_CODE_HOST_SESSION_ID", session)
            .current_dir(self.home.path());
        Ok(Ran::of(&mut command))
    }
}

/// Breaks: start the stand-in; answer with an exit code of co's own; change words that start no container; add nothing
/// where one starts; or name the task of the row its member took first, or of one that has ended.
#[test]
fn docker_gets_its_own_words_and_a_container_says_whose_it_is() -> Outcome {
    let desk = Desk::open()?;
    let member = Member {
        home: desk.home.path(),
        store: desk.tasks.root(),
        session: "local_developer",
    };
    member.hired("ada");
    let idle = desk.docker("local_developer", &["run", "postgres"])?;
    assert!(
        idle.out.contains("--label shop.member=ada") && !idle.out.contains("test-of"),
        "without a row: {} {}",
        idle.out,
        idle.err
    );
    desk.tasks.takes("ada", "The menu", "open")?;
    let task = desk.tasks.takes("ada", "The shop", "open")?;
    desk.tasks.takes("ada", "The page", "done")?;

    let listed = desk.docker("local_developer", &["ps", "-a", "--format", "{{.ID}}"])?;
    assert_eq!(
        (listed.code, listed.out.as_str()),
        (Some(7), "docker ps -a --format {{.ID}}\n"),
        "{}",
        listed.err
    );

    let started = desk.docker(
        "local_developer",
        &["run", "--rm", "-v", "seen:/x", "postgres", "psql", "--help"],
    )?;
    let named = started
        .out
        .strip_prefix(&format!("docker run --name ada-{task}-"));
    let (_, rest) = named
        .and_then(|rest| rest.split_once(' '))
        .ok_or(started.err)?;
    let labels = format!("--label shop.test-of={task} --label shop.member=ada");
    assert_eq!(
        rest,
        format!("{labels} --rm -v seen:/x postgres psql --help\n")
    );

    let nobody = desk.docker("local_somebody", &["run", "--rm", "postgres"])?;
    assert_eq!(nobody.out, "docker run --rm postgres\n", "{}", nobody.err);
    Ok(())
}

/// Break: hand the words on before they are judged.
#[test]
fn docker_does_not_start_with_words_that_are_not_for_it() -> Outcome {
    let desk = Desk::open()?;
    for (words, why) in [
        (&["run", "-v", "/etc:/x", "postgres"][..], "They see ~/seen"),
        (&["--context", "yard", "ps"][..], "leads to another Docker"),
    ] {
        let refused = desk.docker("local_somebody", words)?;
        assert_eq!(
            (refused.code, refused.out.as_str()),
            (Some(1), ""),
            "{words:?}"
        );
        assert!(refused.err.contains(why), "{}", refused.err);
    }
    let seen = desk.docker("local_somebody", &["run", "-v", "./seen:/x", "postgres"])?;
    assert_eq!(
        seen.out, "docker run -v ./seen:/x postgres\n",
        "{}",
        seen.err
    );
    Ok(())
}
