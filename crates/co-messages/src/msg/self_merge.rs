//! `self_merge.switch` and `self_merge.standing`: whether complete merge lines merge by themselves.

use co_core::{MANAGER, Refusal};
use co_store::called::called;
use co_store::roster::Directory;

use crate::answer::{Answer, Asking};
use crate::messages::mailroom::Mailroom;
use crate::messages::record::{Record, Switch};
use crate::queue::{SelfMerge, SelfMergeRoute, SelfMergeSwitch, SelfMergeSwitchRoute};
use crate::send::Sending;

impl Answer<SelfMergeSwitchRoute> for Sending {
    /// Turns it on for a manager, as the daemon knows the caller, and off for any member. A switch to what stands
    /// already logs nothing.
    fn answer(&self, asking: &Asking, switch: SelfMergeSwitch) -> Result<SelfMerge, Refusal> {
        let reach = self.staff.reach()?;
        let directory = &reach.directory;
        let member = asking.member.as_str();
        if switch == SelfMergeSwitch::On && !directory.is_manager(member) {
            return Err(Refusal::new(format!(
                "a {} alone lets merge lines merge by themselves",
                called(MANAGER)
            )));
        }
        let by = Switch {
            by: member.to_owned(),
            at: self.clock.now().into(),
        };
        let staged = |mailroom: &Mailroom| {
            Ok::<_, Refusal>((
                match (switch, mailroom.self_merge()) {
                    (SelfMergeSwitch::On, None) => vec![Record::SelfMergeOn(by)],
                    (SelfMergeSwitch::Off, Some(_)) => vec![Record::SelfMergeOff(by)],
                    (SelfMergeSwitch::On, Some(_)) | (SelfMergeSwitch::Off, None) => Vec::new(),
                },
                (),
            ))
        };
        self.room
            .append(staged, |mailroom, ()| SelfMerge::of(mailroom.self_merge(), directory))
            .map_err(|e| e.or(|unlogged| Refusal::new(format!("it did not switch: {unlogged}"))))
    }
}

impl Answer<SelfMergeRoute> for Sending {
    /// How it stands, for any caller.
    fn answer(&self, _asking: &Asking, (): ()) -> Result<SelfMerge, Refusal> {
        let reach = self.staff.reach()?;
        Ok(self
            .room
            .read(|mailroom| SelfMerge::of(mailroom.self_merge(), &reach.directory)))
    }
}

impl SelfMerge {
    /// How `on`, the switch that stands, reads with its member's name in `directory`.
    fn of(on: Option<&Switch>, directory: &Directory) -> SelfMerge {
        match on {
            Some(Switch { by, at }) => SelfMerge::On {
                by: directory.label(by).to_owned(),
                at: *at,
            },
            None => SelfMerge::Off,
        }
    }
}
