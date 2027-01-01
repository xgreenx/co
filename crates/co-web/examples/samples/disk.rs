//! `disk.look`: what a machine could delete, with the sizes of one that has been at work.

use std::{
    fs::{
        self,
        File,
    },
    path::Path,
    sync::Arc,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    Refusal,
    RunError,
    daemon::Serves as _,
};
use co_disk::{
    Closes,
    IsClosed,
};
use co_fixtures::{
    AnySystem,
    github::Repo as _,
};
use co_messages::msg::press::routes::OwnersDisk as _;
use co_page::disk::{
    DiskLooker,
    DiskLooks,
    DiskStands,
};

use crate::{
    Company,
    Hand,
    MEMBERS,
    NOW,
    Outcome,
};

const RULES: &str = r#"
repos = ["acme/site"]
clones = ["work"]
[[caches]]
path = "downloads/npm"
"#;
/// The clones whose build folder holds something, and how much, the biggest first.
const BUILT: [(&str, usize); 3] =
    [("site", 40_000), ("timetable", 12_000), ("calendar", 8_000)];
/// The clone in which a build runs.
const BUILDING: &str = "calendar";
/// What the machine's disk has free.
const FREE: u64 = 61_203_283_968;
/// What each folder that may go holds, by its name.
const SIZES: [(&str, u64); 4] = [
    ("work/site/target", 40_000_000_000),
    ("work/timetable/target", 12_000_000_000),
    ("downloads/npm", 4_300_000_000),
    ("work/site/node_modules", 12_400_000_000),
];

/// git as it is, on a machine where no process and no container uses a folder.
struct Quiet;

impl Closes for Quiet {
    fn closed(&self) -> Result<IsClosed, Refusal> {
        Ok(Box::new(|_| false))
    }
}

impl CommandRunner for Quiet {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let program = command.argv()[0].clone();
        let stdout = match program.as_str() {
            // By its place on macOS.
            lsof if lsof.ends_with("lsof") => "p1\ncinit\nn/\n",
            "docker" => "",
            _ => return AnySystem.run(command),
        };
        Ok(Done {
            program,
            code: Some(0),
            signal: None,
            stdout: stdout.into(),
            stderr: Vec::new(),
        })
    }
}

/// A file of the made-up machine.
trait Filled {
    /// Writes it with `bytes` in it, its folders made.
    fn fill(&self, bytes: usize) -> Outcome;
}

impl Filled for Path {
    fn fill(&self, bytes: usize) -> Outcome {
        if let Some(folder) = self.parent() {
            fs::create_dir_all(folder)?;
        }
        Ok(fs::write(self, "x".repeat(bytes))?)
    }
}

pub(crate) fn sample() -> Outcome<DiskStands> {
    let company = Company::of(&MEMBERS)?;
    let home = company.home.path();
    company.set("disk.toml", RULES)?;
    home.init("main");
    home.git(&["add", "build/disk.toml"])?;
    home.git(&["commit", "-qm", "The settings"])?;
    home.git(&["update-ref", "refs/remotes/origin/main", "HEAD"])?;
    for (name, bytes) in BUILT {
        let clone = home.join("work").join(name);
        clone.init("main");
        clone.git(&[
            "remote",
            "add",
            "origin",
            "https://github.com/acme/site.git",
        ])?;
        let target = clone.join("target");
        target.join("CACHEDIR.TAG").fill(1)?;
        target.join(".rustc_info.json").fill(1)?;
        target.join("debug/.cargo-lock").fill(0)?;
        target.join("debug/deps/shop").fill(bytes)?;
    }
    let site = home.join("work/site");
    site.join("package-lock.json").fill(1)?;
    site.git(&["add", "package-lock.json"])?;
    site.git(&["commit", "-qm", "The packages"])?;
    site.join("node_modules/paint/index.js").fill(1_000)?;
    home.join("downloads/npm/paint.tgz").fill(1_000)?;
    let build = File::open(
        home.join("work")
            .join(BUILDING)
            .join("target/debug/.cargo-lock"),
    )?;
    build.lock()?;

    let room = company.room(Vec::new())?;
    let looks = DiskLooks::of(DiskLooker {
        build: company.build(),
        home: home.to_owned(),
        runner: Arc::new(Quiet),
        clock: Arc::new(Hand::at(NOW)?),
        room: Arc::clone(&room),
        store: Arc::clone(company.store().reading()),
        log: home.join("runs"),
        screens: company.screens(),
        docker: None,
        closes: Arc::new(Quiet),
    });
    looks.measure()?;
    let looked = |_: &_| looks.serve(()).ok().filter(|stands| !stands.facts.looking);
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut stands = room.wait(deadline, looked).ok_or("the look did not end")?;
    drop(build);
    stands.facts.free = FREE;
    for kind in &mut stands.kinds {
        for thing in &mut kind.goes {
            let size = SIZES.iter().find(|(name, _)| *name == thing.name);
            thing.bytes = size.ok_or_else(|| format!("{} has no size", thing.name))?.1;
        }
        kind.bytes = kind.goes.iter().map(|thing| thing.bytes).sum();
    }
    Ok(stands)
}
