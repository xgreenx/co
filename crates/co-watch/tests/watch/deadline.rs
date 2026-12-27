use std::time::{
    Duration,
    Instant,
};

use co_watch::deadline::Deadlines;

#[test]
fn the_earliest_deadline_is_next_and_due_ones_come_in_time_order() {
    let start = Instant::now();
    let mut deadlines = Deadlines::new();
    deadlines.set("ci", start + Duration::from_secs(30));
    deadlines.set("disk", start + Duration::from_secs(600));
    deadlines.set("prs", start + Duration::from_secs(300));
    assert_eq!(deadlines.next(), Some(start + Duration::from_secs(30)));
    assert_eq!(
        deadlines.due(start + Duration::from_secs(29)),
        Vec::<&str>::new()
    );
    assert_eq!(
        deadlines.due(start + Duration::from_secs(300)),
        vec!["ci", "prs"]
    );
    assert_eq!(deadlines.next(), Some(start + Duration::from_secs(600)));
}

#[test]
fn setting_a_key_again_moves_its_deadline_and_cancel_drops_it() {
    let start = Instant::now();
    let mut deadlines = Deadlines::new();
    deadlines.set("ci", start + Duration::from_secs(30));
    deadlines.set("ci", start + Duration::from_secs(90));
    assert_eq!(
        deadlines.due(start + Duration::from_secs(60)),
        Vec::<&str>::new()
    );
    assert_eq!(deadlines.next(), Some(start + Duration::from_secs(90)));
    deadlines.cancel(&"ci");
    assert_eq!(deadlines.next(), None);
    assert_eq!(
        deadlines.due(start + Duration::from_secs(120)),
        Vec::<&str>::new()
    );
}
