//! Members join the staff, get another persona and leave it: each change checked against the roster as it stands.

use co_core::{
    At,
    Build,
    MANAGER,
    Refusal,
    RoleNames,
};
use jiff::Timestamp;

use super::{
    Change,
    Member,
    Roster,
    Session,
};

/// A session to put on the staff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hire<'h> {
    /// Its session id.
    pub session: &'h str,
    /// The name it gets, its address for messages.
    pub name: &'h str,
    /// Its role, one of `roles.toml`'s, by its key or by what the company calls it.
    pub role: &'h str,
    /// The harness it runs in.
    pub harness: &'h str,
}

impl Roster {
    /// `hire`'s line at `now`, its role read in `build`. A message goes to a member's name before a role's, so a name
    /// that is a role's or the owner's is refused, and so is one co sends under; and the later hire of a name takes the
    /// place of the earlier, so a name on the staff is refused too.
    pub fn hire(
        &self,
        hire: Hire<'_>,
        build: &Build,
        now: Timestamp,
    ) -> Result<Change, Refusal> {
        let Hire {
            session,
            name,
            role,
            harness,
        } = hire;
        if !Session::is_id(session) {
            return Err(Refusal::new(format!(
                "{session:?} is no session id: {}",
                Session::ID_FORMS
            )));
        }
        if !Session::is_name(name) {
            return Err(Refusal::new(format!(
                "session name {name:?}: {}",
                Session::NAME_FORM
            )));
        }
        let (roles, names) = (build.staff_roles()?, build.role_names()?);
        let Some(key) = names.key(role).filter(|key| roles.contains(*key)) else {
            let roles: Vec<&str> = roles.iter().map(|key| names.called(key)).collect();
            return Err(Refusal::new(format!(
                "no member of the staff has the role {role:?}; roles: {}",
                roles.join(", ")
            )));
        };
        if names.key(name).is_some() || name == MANAGER || RoleNames::is_kept(name) {
            return Err(Refusal::new(format!(
                "{name} is the name of a role, of the owner or of co itself: give the member another"
            )));
        }
        if let Some(held) = self.member(name) {
            return Err(Refusal::new(format!(
                "{name} is session {} on the staff: give another name, or first run `co staff fire {name}`",
                held.session
            )));
        }
        if let Some(held) = self.by_session(session) {
            let held = &held.name;
            return Err(Refusal::new(format!(
                "session {session} is {held} on the staff: first run `co staff fire {held}`"
            )));
        }
        Ok(Change::Hired {
            at: At::exact(now),
            session: session.to_owned(),
            name: name.to_owned(),
            role: key.to_owned(),
            harness: harness.to_owned(),
        })
    }

    /// The line at `now` by which the member `name` leaves the staff; refused when it is not on it.
    pub fn fire(&self, name: &str, now: Timestamp) -> Result<Change, Refusal> {
        let member = self.on_staff(name)?;
        Ok(Change::Fired {
            at: At::exact(now),
            name: member.name.clone(),
        })
    }

    /// The member `name`; refused when it is not on the staff.
    pub fn on_staff(&self, name: &str) -> Result<&Member, Refusal> {
        self.member(name).ok_or_else(|| {
            Refusal::new(format!(
                "no member {name:?} on the staff: `co staff list` names them"
            ))
        })
    }
}

impl Member {
    /// The line at `now` by which a manager gives it the persona `text`.
    pub fn revised(&self, text: &str, now: Timestamp) -> Change {
        Change::Persona {
            at: At::exact(now),
            name: self.name.clone(),
            by: MANAGER.to_owned(),
            reason: "revised".to_owned(),
            text: text.to_owned(),
        }
    }
}
