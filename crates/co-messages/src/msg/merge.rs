//! A merge on the owner's list that no member put there: its author's merge line asks for it, and only the owner's word is
//! missing.

use co_core::{
    At,
    LONGEST_TEXT,
    MANAGER,
    PullRequestRef,
    Refusal,
    Sha,
    ShortSha as _,
    WATCHER,
    company::OWNER,
    details::{
        Details,
        His,
        Say,
    },
};

use crate::{
    awaited::{
        Item,
        Link,
    },
    button::Act,
    messages::{
        WatcherNotice,
        mailroom::{
            Mailroom,
            MailroomError,
        },
        presses::PressedAct,
        record::{
            Awaited,
            AwaitedDone,
            Ending,
            MergeLine,
            Record,
            Wake,
            What,
        },
        room::Unappended,
    },
    send::Sending,
};

/// A merge as the owner reads it before the press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// What the press does: the merge, or the approval that GitHub merges on by itself.
    pub act: Act,
    /// What gets better with it and for whom, in its author's words.
    pub what: String,
    /// The answer that lets it merge.
    pub recommend: Say,
    /// What the owner needs to decide on it.
    pub details: Details,
}

/// Whose merge a line asks for, and whether it can be pressed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Whose {
    /// The company's. Only another approve or another line changes that.
    Company,
    /// The owner's or nobody's yet: something else than the owner's word is missing, or the line can't tell.
    NotYet,
    /// Whoever merges it: nothing is missing but what the lints say of its last commit, which no event of the request tells.
    Unread,
    /// Not yet, and no event tells when that ends: GitHub works out whether it merges, or the owner stops all work.
    Untold,
    /// The owner's, whose list it can't join: its author does not say what gets better and for whom.
    Unsaid,
    /// The owner's, whose list it can't join: the files its merge makes have faults that main lacks, in words.
    Faulty(String),
    /// The owner's, and nothing else is missing.
    Owner(Box<Offer>),
}

/// Why a line of the owner's merge is not on the owner's list, which its author mends.
#[derive(Clone, Copy, Debug)]
pub enum Returned<'a> {
    /// It does not say what gets better and for whom.
    Unsaid,
    /// The files its merge makes have these faults.
    Faulty(&'a str),
}

impl Sending {
    /// Puts `offer` on the owner's list for `line`, and tells the managers in the same write. None, and nothing is
    /// written, where the line is answered or its author sent a later one, a member holds the pull request, an item of the list
    /// waits on it already, or the list ever had a button for this head. An item whose button is for another head gives
    /// its place up, whoever added it.
    pub fn offer_merge(
        &self,
        line: &MergeLine,
        offer: Offer,
    ) -> Result<Option<Item>, Refusal> {
        let Offer {
            act,
            what,
            recommend,
            details,
        } = offer;
        self.sentence(&what)?;
        self.check(&details.texts().collect::<Vec<&str>>().join("\n"))?;
        self.pressable(&act)?;
        let managers = self.staff.reach()?.directory.resolve(MANAGER)?;
        let pr = &line.pr;
        let at: At = self.clock.now().into();
        let staged = |mailroom: &Mailroom| {
            let (past, listed): (Vec<&Awaited>, Vec<&Awaited>) = mailroom
                .items_on(pr)
                .partition(|item| mailroom.is_past(item, pr, act.head()));
            let offered = !listed.is_empty() || mailroom.was_offered(pr, act.head());
            if !mailroom.line_stands(line) || offered || !mailroom.pr_holds(pr).is_empty()
            {
                return Ok::<_, Refusal>((Vec::new(), None));
            }
            let places: Vec<String> =
                past.iter().map(|item| format!("item {}", item.n)).collect();
            let place = match places.is_empty() {
                true => String::new(),
                false => format!(
                    ", in place of {}, which was for another commit",
                    places.join(" and ")
                ),
            };
            let mut records: Vec<Record> =
                past.into_iter().map(|item| item.taken_off(at)).collect();
            let item = Awaited {
                n: mailroom.next_item(),
                by: line.by.clone(),
                at,
                what,
                recommend,
                link: Some(pr.clone()),
                run: None,
                details: Some(details),
                button: Some(act),
            };
            let n = item.n;
            let told = WatcherNotice {
                address: MANAGER.to_owned(),
                to: managers,
                text: format!(
                    "{pr} is on {OWNER}'s list as item {n}{place}: its author asks for the merge, and that is {OWNER}'s. \
                     `co wait done {n}` takes it off."
                ),
                at,
                wake: Wake::Ride,
            };
            let added = mailroom.item(&item);
            records.extend([
                Record::from(item),
                Record::Sent(told.sent(mailroom.next_id())),
            ]);
            Ok((records, Some(added)))
        };
        let added = self.room.append(staged, |_, added| added).map_err(|e| {
            e.or(|e| Refusal::new(format!("the merge's item did not log: {e}")))
        })?;
        if added.is_some() {
            self.ended_meanwhile(&Link::PullRequest(pr.clone()));
        }
        Ok(added)
    }

    /// Tells the author of `line`, once for each reason, why the merge is not on the owner's list: nothing where an item
    /// of the list waits on it already. A repeat is known by the notice's first line, which names the line and the reason
    /// alone, whatever the faults say.
    pub fn return_merge(
        &self,
        line: &MergeLine,
        why: Returned<'_>,
    ) -> Result<(), Refusal> {
        let unread = |e: MailroomError| {
            Refusal::new(format!("the daemon cannot read its log: {e}"))
        };
        let waiting = |mailroom: &Mailroom| {
            let listed = mailroom.items_on(&line.pr).next().is_some();
            mailroom.line(line.id).filter(|_| !listed)
        };
        let Some(sent) = self.room.read(waiting) else {
            return Ok(());
        };
        let sent = sent.message().map_err(unread)?;
        let MergeLine {
            id, by, pr, sha, ..
        } = line;
        let short = sha.short_sha();
        let text = match why {
            Returned::Unsaid => format!(
                "{pr} at {short} waits for {OWNER}'s yes and is not on {OWNER}'s list: {id} does not say what gets better \
                 and for whom. Send the line again, the same `co msg send {} --merge {pr} --sha {sha} --body-file -`, with \
                 one plain sentence of at most {LONGEST_TEXT} characters that holds no link:\n{}",
                sent.address,
                What::EXAMPLE
            ),
            Returned::Faulty(faults) => format!(
                "{pr} at {short} waits for {OWNER}'s yes and is not on {OWNER}'s list: the files of {id}'s merge have \
                 faults.\n{faults}\nMend them in a new commit and send a merge line for it."
            ),
        };
        let reason = text.lines().next();
        let told = self.room.read(|mailroom| mailroom.watcher_lines(sent.at));
        if told
            .heard()
            .map_err(unread)?
            .keys()
            .any(|heard| heard.lines().next() == reason)
        {
            return Ok(());
        }
        let notice =
            WatcherNotice::to_member(by, text, self.clock.now().into(), Wake::Now);
        notice.post(&self.room, &self.staff.reach()?.directory)?;
        Ok(())
    }

    /// Takes off the owner's list each merge that [`Sending::offer_merge`] put there for another head of `pr` than
    /// `head`, but for one whose press still runs.
    pub fn merge_moved(
        &self,
        pr: &PullRequestRef,
        head: &Sha,
    ) -> Result<(), MailroomError> {
        let at: At = self.clock.now().into();
        let staged = |mailroom: &Mailroom| {
            let past = mailroom
                .offers()
                .filter(|item| mailroom.is_past(item, pr, head));
            Ok((past.map(|item| item.taken_off(at)).collect(), ()))
        };
        self.room
            .append(staged, |_, ()| ())
            .map_err(Unappended::flat)
    }
}

impl Mailroom {
    /// The merges that a merge line put on the owner's list.
    pub fn offers(&self) -> impl Iterator<Item = &Awaited> {
        self.awaited_items().filter(|item| {
            let his = item
                .details
                .as_ref()
                .and_then(|details| details.his.as_ref());
            matches!(his, Some(His::Act(_)))
        })
    }

    /// Whether the button of `item` merges or approves `pr` at another head than `head`, and no press of it runs.
    fn is_past(&self, item: &Awaited, pr: &PullRequestRef, head: &Sha) -> bool {
        let moved = |act: &Act| act.pr() == Some(pr) && act.head() != head;
        item.button.as_ref().is_some_and(moved)
            && !self.press(item.n).is_some_and(PressedAct::is_open)
    }
}

impl Awaited {
    /// What takes it off the owner's list at `at`, by no member's hand.
    fn taken_off(&self, at: At) -> Record {
        Record::AwaitedDone(AwaitedDone {
            n: self.n,
            at,
            ending: Ending::Removed(WATCHER.to_owned()),
        })
    }
}
