//! The power duty: at which levels it tells and once each, and what `pmset` prints.

use std::sync::{Arc, Mutex};

use co_core::{Command, CommandRunner, Done, MANAGER, RunError, TEAM_LEAD};
use co_messages::messages::record::Wake;
use co_watch::duty::{Duty, Tell};
use co_watch::power::{Pmset, Power, PowerTold};
use jiff::Timestamp;

/// A `pmset` that prints the text it was last given.
#[derive(Clone, Default)]
struct Printed(Arc<Mutex<String>>);

impl CommandRunner for Printed {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        Ok(Done {
            program: command.argv()[0].clone(),
            code: Some(0),
            signal: None,
            stdout: self.0.lock().expect("the text").clone().into(),
            stderr: Vec::new(),
        })
    }
}

/// The duty over a `pmset` of the test's, with what it told.
struct Mac {
    pmset: Printed,
    duty: Power<Pmset<Printed>>,
    told: PowerTold,
}

impl Mac {
    fn new() -> Mac {
        let pmset = Printed::default();
        let supply = Pmset { runner: pmset.clone() };
        Mac {
            pmset,
            duty: Power { supply },
            told: PowerTold::default(),
        }
    }

    /// A pass once `pmset` prints `text`.
    fn reads(&mut self, text: &str) -> Vec<Tell> {
        text.clone_into(&mut self.pmset.0.lock().expect("the text"));
        self.duty.pass(&mut self.told, Timestamp::now()).expect("a pass")
    }

    /// How many messages go out with `percent` left on `source`.
    fn tells(&mut self, source: &str, percent: u8) -> usize {
        let battery =
            format!(" -InternalBattery-0 (id=1234567)\t{percent}%; discharging; 0:40 remaining present: true\n");
        self.reads(&format!("Now drawing from '{source}'\n{battery}")).len()
    }
}

/// Break: tell at `level >=` the last one, and 99% is told again; forget the level at 30%, and 29% is; or keep it with
/// power, and the next outage goes untold.
#[test]
fn each_level_is_told_once_until_the_mac_has_power_again() {
    let mut mac = Mac::new();
    let (mains, battery) = ("AC Power", "Battery Power");
    assert_eq!(mac.tells(mains, 100), 0);
    assert_eq!(mac.tells(battery, 100), 2);
    assert_eq!(mac.tells(battery, 31), 0);
    assert_eq!(mac.tells(battery, 30), 2);
    assert_eq!(mac.tells(battery, 11), 0);
    assert_eq!(mac.tells(battery, 10), 2);
    assert_eq!(mac.tells(battery, 1), 0);
    assert_eq!(mac.tells(mains, 1), 2);
    assert_eq!(mac.tells(mains, 5), 0);
    assert_eq!(mac.tells(battery, 5), 2);
}

/// Break: address the lead alone, and the manager hears nothing.
#[test]
fn a_message_goes_to_the_manager_and_a_lead_with_what_is_left() {
    let mut mac = Mac::new();
    let tells = mac.reads(
        "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1234567)\t25%; discharging; 0:33 remaining present: true\n",
    );
    let addresses: Vec<_> = tells.iter().map(|tell| tell.address.as_str()).collect();
    assert_eq!(addresses, [MANAGER, TEAM_LEAD]);
    assert!(tells.iter().all(|tell| tell.notice && tell.wake == Wake::Now));
    assert!(tells[0].text.starts_with("**The Mac runs on its battery, 25% left.**"));
    let back = mac.reads(
        "Now drawing from 'AC Power'\n -InternalBattery-0 (id=1234567)\t1%; charging; (no estimate) present: true\n",
    );
    assert_eq!(back[0].text, "**The Mac has power again, 1% left.**");
}

/// Break: take a missing percent for 0, and a UPS without one is told as nearly empty.
#[test]
fn a_mac_without_a_battery_tells_nothing_and_a_ups_without_a_percent_that_it_runs_on_it() {
    let mut mac = Mac::new();
    assert_eq!(mac.reads("Now drawing from 'AC Power'\n"), []);
    let tells = mac.reads("Now drawing from 'UPS Power'\n");
    assert!(tells[0].text.starts_with("**The Mac runs on its battery.**"));
}

/// Break: take an answer that names no source for power, and the last level is forgotten.
#[test]
fn an_answer_that_names_no_source_fails_the_pass() {
    let mac = Mac::new();
    let mut duty = mac.duty;
    assert!(duty.pass(&mut PowerTold::default(), Timestamp::now()).is_err());
}
