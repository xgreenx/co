//! The duty by which the main checkout follows main.

use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use co_core::{Refusal, Repo, Whole as _};
use co_watch::duty::{Duty as _, Tell};
use co_watch::event::GitHubEvent;
use co_watch::followmain::{FollowMain, FollowTold, Followed, Follows, MainNews};
use co_watch::hook::Kind;
use co_watch::prs::Hears as _;
use jiff::Timestamp;

use crate::deploys::event;

/// A checkout that stands as the test says.
#[derive(Clone)]
struct Stands(Arc<Mutex<Followed>>);

impl Follows for Stands {
    fn follow(&self) -> Result<Followed, Refusal> {
        Ok(self.0.lock().whole().clone())
    }
}

fn repo(name: &str) -> Repo {
    name.parse().expect("a repository")
}

/// Breaks: tell a cause at its first look, or at each; keep it told once the checkout moved; look again an hour later alone;
/// tell what ends by itself, or forget by it what was told.
#[test]
fn a_lead_hears_once_of_each_cause_that_holds_the_checkout_back() {
    let stands = Stands(Arc::new(Mutex::new(Followed::AtMain)));
    let (_, bell) = MainNews::of(repo("acme/company"));
    let mut duty = FollowMain::of(stands.clone(), bell);
    let mut told = FollowTold::default();
    let (hour, soon) = (Duration::from_secs(3600), Duration::from_secs(300));
    let mut now = Timestamp::UNIX_EPOCH;
    let mut pass = |followed: Followed| -> (Vec<Tell>, Duration) {
        now += soon;
        *stands.0.lock().whole() = followed;
        let tells = duty.pass(&mut told, now).expect("a pass");
        (tells, duty.every(now))
    };
    let held = |why: &str| Followed::Held(why.to_owned());

    let version = || Followed::Waits("a version is on its way.".to_owned());
    let (by_hand, other) = ("a.toml was changed there.", "b.toml was changed there.");

    assert_eq!(pass(Followed::AtMain), (Vec::new(), hour));
    assert_eq!(
        pass(held(by_hand)),
        (Vec::new(), soon),
        "it may be over by the next look"
    );
    let (first, next) = pass(held(by_hand));
    let [tell] = first.as_slice() else { panic!("{first:?}") };
    assert!(tell.text.contains(by_hand), "{}", tell.text);
    assert_eq!(next, soon);
    assert_eq!(pass(held(by_hand)), (Vec::new(), soon));
    assert_eq!(pass(version()), (Vec::new(), soon));
    assert_eq!(pass(held(other)), (Vec::new(), soon));
    assert_eq!(pass(held(by_hand)), (Vec::new(), soon));
    assert_eq!(pass(held(by_hand)), (Vec::new(), soon), "it is told already");
    assert_eq!(pass(held(other)).0.len(), 0);
    assert_eq!(pass(held(other)).0.len(), 1);
    assert_eq!(pass(Followed::AtMain), (Vec::new(), hour));
    assert_eq!(pass(held(other)).0.len(), 0);
    assert_eq!(pass(held(other)).0.len(), 1);
}

/// A push and the end of a look for a version bring two looks a second apart, and GitHub may tell of the merge after both.
/// Breaks: count the looks and not the time; or count from the last look, and a cause looked at often is never told.
#[test]
fn a_cause_is_told_once_it_has_stood_however_often_it_was_looked_at() {
    let stands = Stands(Arc::new(Mutex::new(Followed::Held("Nobody merged it.".to_owned()))));
    let (_, bell) = MainNews::of(repo("acme/company"));
    let mut duty = FollowMain::of(stands, bell);
    let mut told = FollowTold::default();
    let tells = [0, 1, 2, 200, 299, 300, 301].map(|second| {
        let now = Timestamp::UNIX_EPOCH + Duration::from_secs(second);
        duty.pass(&mut told, now).expect("a pass").len()
    });
    assert_eq!(tells, [0, 0, 0, 0, 0, 1, 0]);
}

/// Breaks: ring at a push to another branch or repository; ring at none.
#[test]
fn a_push_to_the_companys_main_alone_rings() {
    for (repository, branch, rings) in [
        ("acme/company", "work", false),
        ("acme/other", "main", false),
        ("acme/company", "main", true),
    ] {
        let (news, bell) = MainNews::of(repo("acme/company"));
        let duty = FollowMain::of(Stands(Arc::new(Mutex::new(Followed::AtMain))), bell);
        let mut bell = duty.news().expect("the news").expect("a bell");
        news.hear(&GitHubEvent {
            branch: Some(branch.to_owned()),
            ..event(Kind::Push, repository, "a")
        });
        // Nobody rings from here on, so a wait ends.
        drop(news);
        assert_eq!(bell.wait().is_ok(), rings, "{repository} {branch}");
    }
}

/// The look for a next version starts at the same push and holds the checkout back while it runs. Breaks: ring at its start;
/// ring at none.
#[test]
fn the_end_of_a_look_for_a_version_rings() {
    let (news, bell) = MainNews::of(repo("acme/company"));
    let duty = FollowMain::of(Stands(Arc::new(Mutex::new(Followed::AtMain))), bell);
    let mut bell = duty.news().expect("the news").expect("a bell");
    let runs = Duration::from_millis(200);
    let began = Instant::now();
    let look = Command::new("sleep").arg(runs.as_secs_f64().to_string()).spawn();
    Arc::new(news)
        .after(look.expect("a look"))
        .expect("somebody waits for its end");
    bell.wait().expect("its end rings");
    assert!(began.elapsed() >= runs, "it rang while the look ran");
}
