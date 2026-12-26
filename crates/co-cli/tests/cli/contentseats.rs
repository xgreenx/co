//! The duty that reads each head of a linked request once for what it holds.

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        Mutex,
    },
};

use co_cli::cmd::daemon::contentseats::{
    ContentSeats,
    HeadsRead,
    LinkedHeads,
    TagsByContent,
};
use co_core::{
    PullRequestRef,
    Refusal,
    Sha,
    TEAM_LEAD,
    Whole as _,
};
use co_fixtures::tasks::{
    BASE_TIP,
    HEAD,
    URL,
    commit_id,
    pull,
};
use co_review::answers::ByContent;
use co_watch::duty::{
    Duty as _,
    Tell,
};
use jiff::Timestamp;

/// The open requests and what a look at each gives, with each look kept.
#[derive(Clone, Default)]
struct Requests {
    heads: Arc<Mutex<BTreeMap<PullRequestRef, Sha>>>,
    found: Arc<Mutex<Option<ByContent>>>,
    looked: Arc<Mutex<Vec<Sha>>>,
}

impl LinkedHeads for Requests {
    fn linked_heads(&self) -> BTreeMap<PullRequestRef, Sha> {
        self.heads.lock().whole().clone()
    }
}

impl TagsByContent for Requests {
    fn tag_by_content(
        &self,
        _: &PullRequestRef,
        head: &Sha,
    ) -> Result<ByContent, Refusal> {
        self.looked.lock().whole().push(head.clone());
        let found = self.found.lock().whole().clone();
        found.ok_or_else(|| Refusal::new("GitHub is down"))
    }
}

impl Requests {
    fn push(&self, head: &str) {
        let heads = BTreeMap::from([(pull(URL), commit_id(head))]);
        *self.heads.lock().whole() = heads;
    }

    fn looks(&self) -> usize {
        self.looked.lock().whole().len()
    }
}

/// Breaks: keep no head that was read; keep one that was not; forget them all while no request is known; or tell the
/// author nothing of a tag.
#[test]
fn each_head_is_read_once_and_one_that_failed_again() {
    let requests = Requests::default();
    let mut duty = ContentSeats::of(requests.clone(), Arc::new(requests.clone()));
    let mut told = HeadsRead::default();
    let now = Timestamp::now();
    let mut pass = |told: &mut HeadsRead| -> (Vec<Tell>, bool) {
        let tells = duty.pass(told, now).expect("a pass");
        (tells, duty.next(now).is_some())
    };
    requests.push(HEAD);
    assert_eq!(pass(&mut told), (Vec::new(), true), "it looks again soon");

    *requests.found.lock().whole() = Some(ByContent {
        tagged: [("design".to_owned(), "stored-shape: a.rs:1".to_owned())].into(),
        author: Some("local_developer".to_owned()),
        unread: vec!["b.rs".to_owned()],
    });
    let (tells, again) = pass(&mut told);
    let [author, lead] = tells.as_slice() else {
        panic!("one to its author, one to a team lead: {tells:?}")
    };
    assert!(!again && author.notice && lead.notice);
    assert_eq!(
        (author.address.as_str(), lead.address.as_str()),
        ("local_developer", TEAM_LEAD)
    );
    assert!(
        author.text.contains("stored-shape: a.rs:1"),
        "{}",
        author.text
    );
    assert!(lead.text.contains("b.rs"), "{}", lead.text);
    assert_eq!(requests.looks(), 2);

    pass(&mut told);
    requests.heads.lock().whole().clear();
    pass(&mut told);
    requests.push(HEAD);
    pass(&mut told);
    assert_eq!(requests.looks(), 2, "a head is read once");
    requests.push(BASE_TIP);
    pass(&mut told);
    assert_eq!(requests.looks(), 3, "a push is read");
}
