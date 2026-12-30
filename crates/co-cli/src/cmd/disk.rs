//! `co disk`: what could go from the machine's disk, because it can be built or fetched again, and the space that Docker
//! gives back.

use std::{
    fs,
    process::ExitCode,
};

use clap::Args;
use co_core::{
    Clock as _,
    IfThere as _,
    Refusal,
    System,
    SystemClock,
    daemon::ask,
};
use co_disk::{
    Disk,
    DiskRules,
    Kind,
    KindName,
    Look,
    Round,
    Users,
};
use co_docker::{
    Docker,
    LookRoute,
    Machine,
    UNHURRIED,
};
use co_messages::queue::QueueCheck;
use co_sys::Bytes;

use super::docker::LOOK;
use crate::{
    Checked,
    Command,
    Context,
};

/// `co disk`.
#[derive(Debug, Args)]
pub struct DiskArgs {
    /// Name what stays too, each with the reason.
    #[arg(long)]
    stays: bool,
    /// Give the machine the space that Docker no longer uses, and print how much that was.
    #[arg(long, conflicts_with = "stays")]
    give_back: bool,
    /// Name the members' folders of finished work that went at the last round, those whose owners are asked, and why each
    /// other one stays.
    #[arg(long, conflicts_with_all = ["stays", "give_back"])]
    finished: bool,
}

impl DiskArgs {
    /// What Docker gave back, once it did.
    fn given() -> Result<String, Refusal> {
        let given = Docker::of_account(&System::default()).give_back(UNHURRIED);
        let bytes = given.map_err(|error| Refusal::new(format!("co disk: {error}")))?;
        Ok(format!("Docker gave {} back.\n", Bytes(bytes)))
    }

    /// What the daemon's last round over the members' folders came to.
    fn finished(ctx: &Context<'_>) -> Result<String, Refusal> {
        let file = ctx.company.state_dir()?.join(Round::FILE);
        let unread =
            |why: String| Refusal::new(format!("co disk: {}: {why}", file.display()));
        let text = fs::read(&file).if_there();
        let Some(text) = text.map_err(|error| unread(error.to_string()))? else {
            return Ok("No round over the members' folders ended yet.\n".to_owned());
        };
        let round: Round =
            serde_json::from_slice(&text).map_err(|error| unread(error.to_string()))?;
        let went = match round.only_names {
            true => "would go, and nothing went",
            false => "went",
        };
        let mut text = format!("{}: {} {went}\n", round.at, round.ends.len());
        for gone in &round.ends {
            let bytes = gone.bytes.map(|bytes| Bytes(bytes).to_string());
            let bytes = bytes.unwrap_or_default();
            text += &format!("  {bytes:>9}  {}: {}\n", gone.name, gone.why);
        }
        text += &format!("\n{} wait for their owners\n", round.asks.len());
        for ask in &round.asks {
            let unsaved = ask.unsaved.as_deref();
            let unsaved = unsaved.unwrap_or("no repository on GitHub has it");
            let bytes = Bytes(ask.bytes);
            text += &format!("  {bytes:>9}  {}: {unsaved}\n", ask.name);
        }
        text += &format!("\n{} stay\n", round.stays.len());
        for stay in &round.stays {
            text += &format!("  {}: {}\n", stay.name, stay.why);
        }
        Ok(text)
    }

    fn looked(&self, ctx: &Context<'_>) -> Result<String, Refusal> {
        let rules = DiskRules::of(ctx.company.build())?;
        let disk = Disk {
            rules: &rules,
            home: ctx.company.home()?.path(),
            runner: &System::default(),
            unpressed: None,
        };
        let machine = Machine {
            runner: &System::default(),
            home: ctx.company.home()?,
        };
        // Without a daemon nobody knows whether the machine is off.
        let daemon = ctx.company.daemon().ok();
        let next = daemon
            .and_then(|daemon| ask::<LookRoute>(daemon, &(), LOOK).ok())
            .and_then(|stands| stands.sees_next(&machine));
        let users = Users::now(&System::default(), next);
        let look = disk
            .look(SystemClock.now().into(), &users)
            .map_err(|error| Refusal::new(format!("co disk: {error}")))?;
        let off = match users.is_ok_and(|users| users.docker_off) {
            true => {
                "Docker is off: a folder that its containers can see once it is on stays, and so do its images.\n"
            }
            false => "",
        };
        let kept = rules.told_of_keep(disk.home);
        let kept = kept.map_or_else(String::new, |told| {
            format!("build/{}: {told}\n", DiskRules::FILE)
        });
        Ok(kept + &self.printed(&look) + off)
    }

    fn printed(&self, look: &Look) -> String {
        let mut text =
            format!("{} are free. Nothing is deleted here.\n", Bytes(look.free));
        for kind in &look.kinds {
            text += &self.kind(kind);
        }
        text
    }

    fn kind(&self, kind: &Kind) -> String {
        let name = match kind.kind {
            KindName::Builds => "Build folders",
            KindName::Caches => "Caches",
            KindName::Packages => "Installed packages",
            KindName::Images => "Docker images",
            KindName::Folders => "Finished folders",
        };
        let mut text = format!(
            "\n{name}: {} could go from {}, {} stay\n",
            Bytes(kind.bytes()),
            kind.goes.len(),
            kind.stays.len()
        );
        for thing in &kind.goes {
            text += &format!("  {:>9}  {}\n", Bytes(thing.bytes), thing.name);
        }
        for stay in kind.stays.iter().filter(|_| self.stays) {
            text += &format!("     stays  {}: {}\n", stay.name, stay.why);
        }
        text
    }
}

impl Command for DiskArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let text = match (self.give_back, self.finished) {
            (true, _) => DiskArgs::given()?,
            (false, true) => DiskArgs::finished(ctx)?,
            (false, false) => self.looked(ctx)?,
        };
        ctx.out
            .write_all(text.as_bytes())
            .map_err(|error| Refusal::new(format!("co disk: {error}")))?;
        Ok(ExitCode::SUCCESS)
    }
}
