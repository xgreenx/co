//! `co disk`: what could go from the machine's disk, because it can be built or fetched again, and the space that Docker
//! gives back.

use std::fmt;
use std::process::ExitCode;

use clap::Args;
use co_core::{Clock as _, Refusal, System, SystemClock};
use co_disk::{Disk, Kind, KindName, Look, Users};
use co_docker::{Docker, UNHURRIED};
use co_messages::queue::QueueCheck;

use crate::{Checked, Command, Context};

/// Bytes, printed in gigabytes of a thousand million with one decimal.
struct Gigabytes(u64);

impl fmt::Display for Gigabytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tenths = self.0 / 100_000_000;
        f.pad(&format!("{}.{} GB", tenths / 10, tenths % 10))
    }
}

/// `co disk`.
#[derive(Debug, Args)]
pub struct DiskArgs {
    /// Name what stays too, each with the reason.
    #[arg(long)]
    stays: bool,
    /// Give the machine the space that Docker no longer uses, and print how much that was.
    #[arg(long, conflicts_with = "stays")]
    give_back: bool,
}

impl DiskArgs {
    /// What Docker gave back, once it did.
    fn given() -> Result<String, Refusal> {
        let given = Docker::of_account(&System::default()).give_back(UNHURRIED);
        let bytes = given.map_err(|error| Refusal::new(format!("co disk: {error}")))?;
        Ok(format!("Docker gave {} back.\n", Gigabytes(bytes)))
    }

    fn looked(&self, ctx: &Context<'_>) -> Result<String, Refusal> {
        let rules = ctx.company.build().disk()?;
        let disk = Disk {
            rules: &rules,
            home: ctx.company.home()?.path(),
            runner: &System::default(),
        };
        let look = disk
            .look(SystemClock.now().into(), &Users::now(&System::default()))
            .map_err(|error| Refusal::new(format!("co disk: {error}")))?;
        Ok(self.printed(&look))
    }

    fn printed(&self, look: &Look) -> String {
        let mut text = format!("{} are free. Nothing is deleted here.\n", Gigabytes(look.free));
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
        };
        let mut text = format!(
            "\n{name}: {} could go from {}, {} stay\n",
            Gigabytes(kind.bytes()),
            kind.goes.len(),
            kind.stays.len()
        );
        for thing in &kind.goes {
            text += &format!("  {:>9}  {}\n", Gigabytes(thing.bytes), thing.name);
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

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let text = match self.give_back {
            true => DiskArgs::given()?,
            false => self.looked(ctx)?,
        };
        ctx.out
            .write_all(text.as_bytes())
            .map_err(|error| Refusal::new(format!("co disk: {error}")))?;
        Ok(ExitCode::SUCCESS)
    }
}
