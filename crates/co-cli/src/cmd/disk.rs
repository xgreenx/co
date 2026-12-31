//! `co disk`: what could go from the machine's disk, because it can be built or fetched again, the manager's word that it
//! goes, and the space that Docker gives back.

use std::{
    fs,
    process::ExitCode,
    time::Duration,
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
    Ran,
    Round,
    Users,
};
use co_docker::{
    Docker,
    GaveBack,
    LookRoute,
    Machine,
    UNHURRIED,
};
use co_messages::queue::QueueCheck;
use co_page::disk::asked::{
    FreeRoute,
    Frees,
};
use co_sys::Bytes;

use super::docker::LOOK;
use crate::{
    Checked,
    Command,
    Context,
};

/// How long the daemon may take to free the disk: it looks first, which takes minutes, and may wait for another run.
const FREES: Duration = Duration::from_secs(60 * 60);

/// `co disk`.
#[derive(Debug, Args)]
pub struct DiskArgs {
    /// Name what stays too, each with the reason.
    #[arg(long)]
    stays: bool,
    /// Give the machine the space that Docker no longer uses, and print how much that was.
    #[arg(long, conflicts_with = "stays")]
    give_back: bool,
    /// Name the members' folders of finished work that went at the last round, those that only their owner can end, and why
    /// each other one stays.
    #[arg(long, conflicts_with_all = ["stays", "give_back"])]
    finished: bool,
    /// Delete all that could go, or the one entry of this name, as `co disk` prints it. For the manager alone. Each is
    /// looked at again right before it goes: one that is in use or changed by then stays, and the answer says why.
    #[arg(long, value_name = "ENTRY", num_args = 0..=1, conflicts_with_all = ["stays", "give_back", "finished"])]
    free: Option<Option<String>>,
}

impl DiskArgs {
    /// What Docker gave back, once it did.
    fn given() -> Result<String, Refusal> {
        let given = Docker::of_account(&System::default()).give_back(UNHURRIED);
        let bytes = given.map_err(|error| Refusal::new(format!("co disk: {error}")))?;
        Ok(format!("Docker gave {} back.\n", Bytes(bytes)))
    }

    /// What went, once the daemon deleted what `entry` names, or all that could go.
    fn freed(ctx: &Context<'_>, entry: Option<String>) -> Result<String, Refusal> {
        let frees = entry.map_or(Frees::All, Frees::One);
        let ran = ask::<FreeRoute>(ctx.company.daemon()?, &frees, FREES)?;
        Ok(DiskArgs::told(&ran))
    }

    fn told(ran: &Ran) -> String {
        let bytes = ran.went.iter().map(|gone| gone.bytes).sum();
        let free = ran.free_after.unwrap_or(ran.free_before);
        let mut text = match ran.went.is_empty() {
            true => "Nothing went.".to_owned(),
            false => format!("{} came back.", Bytes(bytes)),
        };
        text += &format!(" {} are free now.\n", Bytes(free));
        for gone in &ran.went {
            let name = DiskArgs::name(gone.kind);
            text += &format!("  {:>9}  {name}: {}\n", Bytes(gone.bytes), gone.things);
        }
        for kept in &ran.stays {
            text += &format!("     stays  {}: {}\n", kept.stay.name, kept.stay.why);
        }
        match &ran.docker {
            Some(GaveBack::Bytes(bytes)) => {
                text += &format!("Docker gave {} back.\n", Bytes(*bytes));
            }
            Some(GaveBack::Nothing(why)) => {
                text += &format!("Docker gave nothing back: {why}\n");
            }
            None => {}
        }
        text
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

    fn name(kind: KindName) -> &'static str {
        match kind {
            KindName::Builds => "Build folders",
            KindName::Caches => "Caches",
            KindName::Packages => "Installed packages",
            KindName::Images => "Docker images",
            KindName::Folders => "Finished folders",
        }
    }

    fn kind(&self, kind: &Kind) -> String {
        let name = DiskArgs::name(kind.kind);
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
        let text = match &self.free {
            Some(entry) => DiskArgs::freed(ctx, entry.clone())?,
            None if self.give_back => DiskArgs::given()?,
            None if self.finished => DiskArgs::finished(ctx)?,
            None => self.looked(ctx)?,
        };
        ctx.out
            .write_all(text.as_bytes())
            .map_err(|error| Refusal::new(format!("co disk: {error}")))?;
        Ok(ExitCode::SUCCESS)
    }
}
