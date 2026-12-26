//! Who is in a place, as Slack says it at the moment of the asking. What cannot be read counts as an outsider.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::{
    SlackConversation,
    SlackPerson,
    SlackWorkspace,
};
use serde::{
    Deserialize,
    de::DeserializeOwned,
};

use crate::{
    call::{
        Slack,
        SlackCallError,
    },
    place::SlackPlace,
    settings::SlackStanding,
};

/// How many people one page of Slack's lists holds, as Slack advises.
pub(crate) const PAGE: &str = "200";
/// The most pages of one list: a company of ten thousand.
const PAGES: usize = 50;

/// A place and the people in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Room {
    place: SlackPlace,
    /// The people of the application's workspace, by their ids.
    people: BTreeMap<String, Kind>,
    /// Whether nobody outside the company reads what is said here.
    closed: bool,
}

/// What somebody in a workspace is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Member,
    Program,
    Outside,
}

impl Kind {
    /// Whether somebody of this kind, or of none that could be read, is a member.
    fn standing(kind: Option<&Kind>) -> SlackStanding {
        match kind {
            Some(Kind::Member) => SlackStanding::Member,
            Some(Kind::Program | Kind::Outside) | None => SlackStanding::Outside,
        }
    }
}

#[derive(Deserialize)]
struct Info {
    channel: Conversation,
}

/// A conversation. A field Slack leaves out says nothing against it; those that must be there are asked for.
#[derive(Deserialize)]
struct Conversation {
    id: String,
    #[serde(default)]
    is_im: bool,
    /// The other person of a direct message.
    user: Option<String>,
    #[serde(default)]
    is_shared: bool,
    #[serde(default)]
    is_ext_shared: bool,
    #[serde(default)]
    is_org_shared: bool,
    #[serde(default)]
    is_pending_ext_shared: bool,
    #[serde(default)]
    is_archived: bool,
}

impl Conversation {
    /// Whether another workspace reads along, or is about to.
    fn shared(&self) -> bool {
        self.is_shared
            || self.is_ext_shared
            || self.is_org_shared
            || self.is_pending_ext_shared
    }
}

#[derive(Default, Deserialize)]
pub(crate) struct Paging {
    #[serde(default)]
    next_cursor: String,
}

/// A page of one of Slack's lists.
pub(crate) trait Page {
    type Item;

    fn parts(self) -> (Vec<Self::Item>, Paging);
}

#[derive(Deserialize)]
struct Members {
    members: Vec<String>,
    #[serde(default)]
    response_metadata: Paging,
}

#[derive(Deserialize)]
struct Users {
    members: Vec<User>,
    #[serde(default)]
    response_metadata: Paging,
}

impl Page for Members {
    type Item = String;

    fn parts(self) -> (Vec<String>, Paging) {
        (self.members, self.response_metadata)
    }
}

impl Page for Users {
    type Item = User;

    fn parts(self) -> (Vec<User>, Paging) {
        (self.members, self.response_metadata)
    }
}

/// Somebody, as `users.list` has them. Slack leaves out or empties any field.
#[derive(Deserialize)]
struct User {
    id: String,
    team_id: Option<String>,
    deleted: Option<bool>,
    is_bot: Option<bool>,
    is_workflow_bot: Option<bool>,
    is_restricted: Option<bool>,
    is_ultra_restricted: Option<bool>,
    is_stranger: Option<bool>,
    is_external: Option<bool>,
    is_invited_user: Option<bool>,
}

impl User {
    fn kind(&self, workspace: &str) -> Kind {
        let outside = [
            self.deleted,
            self.is_restricted,
            self.is_ultra_restricted,
            self.is_stranger,
            self.is_external,
            self.is_invited_user,
        ];
        if self.team_id.as_deref() != Some(workspace) || outside.contains(&Some(true)) {
            return Kind::Outside;
        }
        match self.is_bot == Some(true) || self.is_workflow_bot == Some(true) {
            true => Kind::Program,
            // A full member's entry says that it is no guest's; one that says nothing is not read as one.
            false
                if self.is_restricted.is_none() || self.is_ultra_restricted.is_none() =>
            {
                Kind::Outside
            }
            false => Kind::Member,
        }
    }
}

impl Room {
    /// Where it is.
    pub fn place(&self) -> &SlackPlace {
        &self.place
    }

    /// Whether only the company reads what is said here: no guest, no stranger, no other company, and nobody who
    /// could not be read. A program that the company let in is none of these.
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// How Slack lists `person`.
    pub fn standing(&self, person: &SlackPerson) -> SlackStanding {
        Kind::standing(self.people.get(person.user()))
    }
}

impl Slack {
    /// The place `conversation` as it is now.
    pub fn room(&self, conversation: &SlackConversation) -> Result<Room, SlackCallError> {
        let asked = [("channel", conversation.id())];
        let Info { channel } = self.read("conversations.info", &asked)?;
        let place = SlackPlace::from(conversation.clone());
        let people = self.people(conversation.workspace())?;
        let present: Option<BTreeSet<String>> = match place {
            SlackPlace::Direct => channel.user.clone().map(|user| BTreeSet::from([user])),
            SlackPlace::Channel(_) => {
                let asked = [("channel", conversation.id()), ("limit", PAGE)];
                self.all::<Members>("conversations.members", &asked)?
                    .map(BTreeSet::from_iter)
            }
        };
        let known = |user: &String| {
            matches!(people.get(user), Some(Kind::Member | Kind::Program))
        };
        let closed = channel.id == conversation.id()
            && channel.is_im == (place == SlackPlace::Direct)
            && !channel.shared()
            && !channel.is_archived
            && present
                .is_some_and(|present| !present.is_empty() && present.iter().all(known));
        Ok(Room {
            place,
            people,
            closed,
        })
    }

    /// How Slack lists `person` now.
    pub(crate) fn standing(
        &self,
        person: &SlackPerson,
    ) -> Result<SlackStanding, SlackCallError> {
        let people = self.people(person.workspace())?;
        Ok(Kind::standing(people.get(person.user())))
    }

    /// Everybody in `workspace`, by their ids. It is empty where the list has no end.
    fn people(
        &self,
        workspace: &SlackWorkspace,
    ) -> Result<BTreeMap<String, Kind>, SlackCallError> {
        let workspace = workspace.to_string();
        let users = self.all::<Users>("users.list", &[("limit", PAGE)])?;
        let people = users
            .into_iter()
            .flatten()
            .map(|user| (user.kind(&workspace), user.id));
        Ok(people.map(|(kind, id)| (id, kind)).collect())
    }

    /// Every page of a list; none where it does not end within [`PAGES`].
    pub(crate) fn all<P: Page + DeserializeOwned>(
        &self,
        method: &'static str,
        asked: &[(&str, &str)],
    ) -> Result<Option<Vec<P::Item>>, SlackCallError> {
        let mut all = Vec::new();
        let mut cursor = String::new();
        for _ in 0..PAGES {
            let mut asked = asked.to_vec();
            if !cursor.is_empty() {
                asked.push(("cursor", &cursor));
            }
            let (items, paging) = self.read::<P>(method, &asked)?.parts();
            all.extend(items);
            if paging.next_cursor.is_empty() {
                return Ok(Some(all));
            }
            cursor = paging.next_cursor;
        }
        Ok(None)
    }
}
