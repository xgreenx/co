//! Who may ask for the open requests of people that no task reviews.

use std::sync::Arc;

use co_cli::cmd::company::theirs::{
    LetsIn,
    TheirsAsk,
    TheirsRoute,
};
use co_core::{
    PullRequestRef,
    Refusal,
    StaffLimits,
};
use co_fixtures::{
    github::FakeGitHub,
    settings::settings,
};
use co_github::Head;
use co_messages::{
    answer::Answer,
    members::KeptStaff,
    messages::room::Room,
};
use co_watch::theirs::{
    OpensReviews,
    TheirRequests,
};

use super::Case;
use crate::chat_members::member;

/// Opens none.
struct Nothing;

impl OpensReviews for Nothing {
    fn opens(
        &self,
        pr: &PullRequestRef,
        _: &Head,
        _: (&str, &str),
    ) -> Result<Option<String>, Refusal> {
        Err(Refusal::new(format!("nobody opens {pr}")))
    }
}

/// Breaks: answer whoever asks, and any member lets a request in; or refuse a manager whom the staff log does not name.
#[test]
fn a_lead_alone_reads_the_requests_of_people() {
    let case = Case::new();
    case.hire("dev-9", "developer");
    case.hire("lead-9", "team-lead");
    let staff = KeptStaff::of(Arc::clone(case.folder.store().reading()));
    let lets_in = LetsIn {
        theirs: TheirRequests {
            opens: Arc::new(Nothing),
            staff: Arc::new(staff),
            room: Arc::new(Room::opening()),
            settings: settings(StaffLimits::default()),
            standing: None.into(),
        },
        github: Arc::new(FakeGitHub::new()),
    };
    let asks = |session: &str| {
        let asking = member(session).expect("a member");
        Answer::<TheirsRoute>::answer(&lets_in, &asking, TheirsAsk { begins: None })
            .map_err(|refused| refused.to_string())
    };
    let refused = asks("local_dev-9").expect_err("a developer");
    assert!(refused.contains("you are neither"), "{refused}");
    let told = asks("local_lead-9").expect("a team lead");
    assert!(told.contains("no `[theirs]`"), "{told}");
    let told = asks("local_manager").expect("the manager of a task");
    assert!(told.contains("no `[theirs]`"), "{told}");
}
