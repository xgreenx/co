//! `self_merge.switch` and `self_merge.standing`: whether complete merge lines merge by themselves.

use co_core::Refusal;
use co_core::company::OWNER_WORD;
use co_store::roster::Directory;

use crate::answer::{Answer, Asking};
use crate::button::Grade;
use crate::messages::mailroom::Mailroom;
use crate::messages::record::Switch;
use crate::msg::press::{NotPressed, Pressing};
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
            return Err(Refusal::new("a manager alone lets merge lines merge by themselves"));
        }
        let by = Switch {
            by: member.to_owned(),
            at: self.clock.now().into(),
        };
        let staged = |mailroom: &Mailroom| Ok::<_, Refusal>((mailroom.self_merge_to(switch, by), ()));
        self.room
            .append(staged, |mailroom, ()| SelfMerge::of(mailroom.self_merge(), directory))
            .map_err(|e| e.or(|unlogged| Refusal::new(format!("it did not switch: {unlogged}"))))
    }
}

impl Pressing {
    /// The owner turns it `to`. On takes a press that counts for each act: what merges from there on, nobody presses any
    /// more. A switch to what stands already logs nothing.
    pub(crate) fn self_merge(&self, to: SelfMergeSwitch, grade: Grade) -> Result<(), NotPressed> {
        if to == SelfMergeSwitch::On && !grade.is_full() {
            return Err(NotPressed::OnTakesPasskey);
        }
        let by = Switch {
            by: OWNER_WORD.to_owned(),
            at: self.clock.now().into(),
        };
        let staged = |mailroom: &Mailroom| Ok::<_, NotPressed>((mailroom.self_merge_to(to, by), ()));
        self.room
            .append(staged, |_, ()| ())
            .map_err(|e| e.or(NotPressed::Unlogged))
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
