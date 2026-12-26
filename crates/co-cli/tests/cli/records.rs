//! The records of the daemon's duties, as the version before wrote them.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::sync::Arc;

use co_cli::cmd::daemon::closedplaces::ClosedPlaces;
use co_cli::cmd::daemon::locked::LockedSessions;
use co_cli::cmd::daemon::needing::Needing;
use co_cli::cmd::daemon::present::{AtLimits, Present};
use co_cli::cmd::daemon::pressing::{LiveLines, LiveLooks};
use co_cli::cmd::daemon::spent::TallySpending;
use co_cli::cmd::daemon::staffed::{StoreStaffed, WakeGiven};
use co_cli::cmd::daemon::untaken::LeftFree;
use co_cli::cmd::offer::LiveOffers;
use co_cli::cmd::update::duties::OldRehearsals;
use co_core::System;
use co_fixtures::github::FakeGitHub;
use co_github::Gh;
use co_watch::alertwatch::{DailyLine, Kubectl, SiteAlerts};
use co_watch::approved::Approved;
use co_watch::authorless::Authorless;
use co_watch::callersindex::CallersIndex;
use co_watch::calls::Calls;
use co_watch::checks::Checks;
use co_watch::conflicts::Conflicts;
use co_watch::costs::Costs;
use co_watch::crowded::Crowded;
use co_watch::dayreader::ReadDays;
use co_watch::deploys::Deploys;
use co_watch::diskspace::{DiskOf, DiskSpace};
use co_watch::duty::{Duty, Records};
use co_watch::githubcalls::GitHubCalls;
use co_watch::gripes::TopGripes;
use co_watch::lastmerge::LastMerge;
use co_watch::leadlast::LeadLast;
use co_watch::leadless::Leadless;
use co_watch::leftapprovals::LeftApprovalsDuty;
use co_watch::leftrows::LeftRows;
use co_watch::notesources::NoteSources;
use co_watch::offers::Offers;
use co_watch::overtime::Overtime;
use co_watch::ownlogin::OwnLogin;
use co_watch::pace::Pace;
use co_watch::passedkeys::PassedKeys;
use co_watch::power::{Pmset, Power};
use co_watch::published::Releases;
use co_watch::quiet::SlowBuilds;
use co_watch::reminders::DueReminders;
use co_watch::resolved::Resolved;
use co_watch::rowfree::Rowfree;
use co_watch::runends::RunEnds;
use co_watch::runsover::RunsOver;
use co_watch::runwatch::Runs;
use co_watch::safeguards::Safeguards;
use co_watch::selfmerge::SelfMerging;
use co_watch::stillneeded::StillNeeded;
use co_watch::storelink::StoreLink;
use co_watch::stuck::Stuck;
use co_watch::toolless::Toolless;
use co_watch::tried::Starts;
use co_watch::unbegun::Unbegun;
use co_watch::unjudged::Unjudged;
use co_watch::unnamed::LostEntries;
use co_watch::weekly::WeeklyRuns;
use serde_json::value::RawValue;
use tempfile::TempDir;

/// The records of a version, and what this one makes of them.
struct Before {
    records: Records,
    /// The duties whose records nobody read yet.
    left: BTreeSet<String>,
    /// Those that this version can't read, with the reason.
    unread: Vec<String>,
}

impl Before {
    /// Reads the record of duty `D` as its turn does.
    fn read<D: Duty>(&mut self) {
        assert!(self.left.remove(D::NAME), "no record of {} stands here", D::NAME);
        if let Err(error) = self.records.told::<D>() {
            self.unread.push(format!("{}: {error}", D::NAME));
        }
    }
}

/// A version can't start its trial with a record that it doesn't read, and a duty whose record doesn't read stands
/// still. The records are of the state `58e8b77e` of main, which served; what they hold is made up. A duty that is new gets
/// its line here, and its record once a version that served has written one. Breaks: rename a field that a duty remembers;
/// or have a duty that kept nothing expect a map.
#[test]
fn every_duty_reads_what_the_version_before_remembered() -> Result<(), Box<dyn std::error::Error>> {
    let folder = TempDir::new()?;
    let kept: BTreeMap<String, Box<RawValue>> = serde_json::from_str(include_str!("records/before.json"))?;
    for (duty, record) in &kept {
        fs::write(folder.path().join(format!("{duty}.json")), record.get())?;
    }
    let mut before = Before {
        records: Records {
            folder: folder.path().to_owned(),
        },
        left: kept.into_keys().collect(),
        unread: Vec::new(),
    };

    before.read::<Approved<Gh>>();
    before.read::<Authorless<Gh>>();
    before.read::<CallersIndex<Gh>>();
    before.read::<Calls<Gh, Present>>();
    before.read::<Checks<System>>();
    before.read::<ClosedPlaces>();
    before.read::<Conflicts<Gh>>();
    before.read::<Costs>();
    before.read::<Crowded<Gh>>();
    before.read::<DailyLine<Kubectl>>();
    before.read::<Deploys<Gh, StoreStaffed>>();
    before.read::<DiskSpace<DiskOf>>();
    before.read::<DueReminders>();
    before.read::<GitHubCalls>();
    before.read::<LastMerge<Gh>>();
    before.read::<LeadLast<Gh>>();
    before.read::<Leadless>();
    before.read::<LeftApprovalsDuty<FakeGitHub>>();
    before.read::<LeftFree>();
    before.read::<LeftRows>();
    before.read::<LockedSessions>();
    before.read::<LostEntries>();
    before.read::<NoteSources<Gh>>();
    before.read::<Offers<Gh, LiveLooks>>();
    before.read::<OldRehearsals>();
    before.read::<Overtime>();
    before.read::<OwnLogin>();
    before.read::<Pace<TallySpending>>();
    before.read::<PassedKeys>();
    before.read::<Power<Pmset<System>>>();
    before.read::<ReadDays<StoreStaffed>>();
    before.read::<Releases<Gh>>();
    before.read::<Resolved<LiveOffers>>();
    before.read::<Rowfree<AtLimits, LiveLooks>>();
    before.read::<RunEnds>();
    before.read::<Runs<Arc<Gh>>>();
    before.read::<RunsOver>();
    before.read::<Safeguards<StoreStaffed>>();
    before.read::<SelfMerging<Gh, LiveLines, FakeGitHub>>();
    before.read::<SiteAlerts<Kubectl>>();
    before.read::<SlowBuilds>();
    before.read::<Starts>();
    before.read::<StillNeeded<Needing>>();
    before.read::<StoreLink>();
    before.read::<Stuck<Present, StoreStaffed>>();
    before.read::<Toolless<StoreStaffed, WakeGiven>>();
    before.read::<TopGripes>();
    before.read::<Unbegun<Present>>();
    before.read::<Unjudged<Present>>();
    before.read::<WeeklyRuns>();

    assert_eq!(before.unread, Vec::<String>::new());
    assert_eq!(before.left, BTreeSet::new(), "records that no duty here reads");
    Ok(())
}
