//! Whom `co roles brief` names as the one a member reports to.

use std::fs;

use co_core::{
    Build,
    RoleNames,
};
use co_roles::roles::{
    Catalog,
    Members,
};
use co_store::task::Tasks;
use tempfile::TempDir;

use super::{
    fixture::Outcome,
    staffed::Staffed,
};

/// A task of this checkout's catalog and whom its members report to.
struct Above {
    staffed: Staffed,
    catalog: Catalog,
    called: RoleNames,
    task: String,
}

impl Above {
    fn open() -> Outcome<Above> {
        let staffed = Staffed::open();
        let task = staffed.task();
        Ok(Above {
            staffed,
            catalog: Catalog::load(&Build::compiled())?,
            called: RoleNames::default(),
            task,
        })
    }

    fn assign(&self, role: &str, member: &str, name: &str) -> Outcome {
        self.staffed.assign(&self.task, role, member, name)
    }

    /// Whom `role`'s member `name` reports to, `reports` naming one.
    fn superior(
        &self,
        role: &str,
        name: &str,
        reports: Option<&str>,
    ) -> Outcome<Option<String>> {
        let members = Members {
            store: self.staffed.folder.store(),
            catalog: &self.catalog,
            called: self.called.clone(),
        };
        let task = members.store.load(&self.task)?;
        Ok(members.superior(self.catalog.role(role)?, &task, name, reports)?)
    }

    /// Why naming `reports` is refused.
    fn refused(&self, reports: &str) -> Outcome<String> {
        match self.superior("developer", "dev-9", Some(reports)) {
            Ok(found) => Err(format!("--reports {reports} named {found:?}").into()),
            Err(e) => Ok(e.to_string()),
        }
    }
}

#[test]
fn the_default_is_the_tasks_member_in_the_position_above() -> Outcome {
    let above = Above::open()?;
    assert_eq!(
        above.superior("developer", "dev-9", None)?,
        None,
        "no team lead: the manager"
    );
    above.assign("architect", "local_a", "arch-9")?;
    above.assign("team-lead", "local_l", "lead-9")?;
    above.assign("team-lead", "local_k", "lead-8")?;
    let lead = Some("lead-9".to_owned());
    assert_eq!(above.superior("developer", "dev-9", None)?, lead);
    assert_eq!(
        above.superior("reviewer", "dev-9", None)?,
        lead,
        "a peer reviewer holds the developer's position"
    );
    for role in ["team-lead", "architect", "release-operator", "manager"] {
        assert_eq!(above.superior(role, "dev-9", None)?, None, "{role}");
    }
    Ok(())
}

#[test]
fn a_member_fired_or_the_briefed_one_is_passed_over() -> Outcome {
    let above = Above::open()?;
    above.staffed.hire("team-lead", "local_l", "lead-9")?;
    above.assign("team-lead", "local_l", "lead-9")?;
    above.assign("team-lead", "local_k", "lead-8")?;
    let next = Some("lead-8".to_owned());
    assert_eq!(above.superior("developer", "lead-9", None)?, next);
    above.staffed.fire("lead-9")?;
    assert_eq!(above.superior("developer", "dev-9", None)?, next);
    Ok(())
}

/// Break: resolve among members that know no role by what it is called, and `designer` is nobody.
#[test]
fn reports_names_one_known_member() -> Outcome {
    let build = TempDir::new()?;
    fs::write(
        build.path().join("roles.toml"),
        "[role.architect]\ncalled = \"designer\"\n",
    )?;
    let above = Above {
        called: Build::at(build.path()).role_names()?,
        ..Above::open()?
    };
    above.assign("team-lead", "local_l", "lead-9")?;
    above.assign("architect", "local_a", "arch-9")?;
    let architect = Some("arch-9".to_owned());
    assert_eq!(
        above.superior("developer", "dev-9", Some("arch-9"))?,
        architect
    );
    assert_eq!(
        above.superior("developer", "dev-9", Some("local_a"))?,
        architect
    );
    assert_eq!(
        above.superior("developer", "dev-9", Some("designer"))?,
        architect
    );
    let unknown = above.refused("nobody")?;
    assert!(
        unknown.contains("no member, session name or role \"nobody\""),
        "{unknown}"
    );
    above.assign("architect", "local_b", "arch-8")?;
    let two = above.refused("architect")?;
    assert!(
        two.contains("--reports architect names 2 members who work here"),
        "{two}"
    );
    Ok(())
}

#[test]
fn reports_names_nobody_fired() -> Outcome {
    let above = Above::open()?;
    above.assign("architect", "local_a", "arch-9")?;
    above.staffed.hire("architect", "local_b", "arch-8")?;
    above.assign("architect", "local_b", "arch-8")?;
    above.staffed.fire("arch-8")?;
    let fired = above.refused("arch-8")?;
    assert!(
        fired.contains("no member, session name or role \"arch-8\""),
        "{fired}"
    );
    let architect = Some("arch-9".to_owned());
    assert_eq!(
        above.superior("developer", "dev-9", Some("architect"))?,
        architect
    );
    Ok(())
}
