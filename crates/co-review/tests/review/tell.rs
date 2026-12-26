//! Who lets a task be told of in a chat, and who keeps it back.

use co_store::task::{
    Tasks as _,
    Telling,
};

use crate::fixture::{
    Desk,
    Outcome,
    Refused as _,
};

/// The last word counts. Break: keep the first one.
#[test]
fn a_task_is_told_of_as_somebody_said_last() -> Outcome {
    let desk = Desk::open()?;
    assert_eq!(desk.store().load(&desk.task)?.telling, None);
    for telling in [Telling::Released, Telling::KeptBack, Telling::Released] {
        desk.co("manager").tell(&desk.task, telling)?;
        assert_eq!(desk.store().load(&desk.task)?.telling, Some(telling));
    }
    Ok(())
}

/// Break: let any member of the task release it, or a security auditor.
#[test]
fn the_manager_and_the_team_lead_alone_release_a_task() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("aud-9", "security-auditor", "claude")?;
    for key in ["developer", "security-auditor", "aud-9", "stranger"] {
        let refused = desk.co(key).tell(&desk.task, Telling::Released).refused();
        let whole = format!("its manager or its team lead releases {}.", desk.task);
        assert_eq!(refused, whole, "{key}");
    }
    assert_eq!(desk.store().load(&desk.task)?.telling, None);
    desk.co("team-lead").tell(&desk.task, Telling::Released)?;
    Ok(())
}

/// A security auditor stops it at once, on the task or not. Break: ask for a role on the task.
#[test]
fn a_security_auditor_keeps_back_any_task() -> Outcome {
    for key in ["manager", "team-lead", "security-auditor", "aud-9"] {
        let desk = Desk::open()?;
        desk.hire("aud-9", "security-auditor", "claude")?;
        desk.co("manager").tell(&desk.task, Telling::Released)?;
        desk.co(key).tell(&desk.task, Telling::KeptBack)?;
        assert_eq!(
            desk.store().load(&desk.task)?.telling,
            Some(Telling::KeptBack),
            "{key}"
        );
    }
    let desk = Desk::open()?;
    let refused = desk
        .co("developer")
        .tell(&desk.task, Telling::KeptBack)
        .refused();
    let whole = "its manager, its team lead or a security auditor keeps back";
    assert_eq!(refused, format!("{whole} {}.", desk.task));
    Ok(())
}

/// A lead's own keep-back is the lead's to undo, and hides no auditor's. Break: let the last keep-back alone count.
#[test]
fn what_a_security_auditor_kept_back_the_manager_alone_releases() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("aud-9", "security-auditor", "claude")?;
    desk.co("team-lead").tell(&desk.task, Telling::KeptBack)?;
    desk.co("team-lead").tell(&desk.task, Telling::Released)?;
    desk.co("aud-9").tell(&desk.task, Telling::KeptBack)?;
    desk.co("team-lead").tell(&desk.task, Telling::KeptBack)?;
    let refused = desk
        .co("team-lead")
        .tell(&desk.task, Telling::Released)
        .refused();
    let whole = format!(
        "aud-9, a security auditor, keeps {} back: its manager releases it.",
        desk.task
    );
    assert_eq!(refused, whole);
    desk.co("manager").tell(&desk.task, Telling::Released)?;
    desk.co("team-lead").tell(&desk.task, Telling::Released)?;
    Ok(())
}
