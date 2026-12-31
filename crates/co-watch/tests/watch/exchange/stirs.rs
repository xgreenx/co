//! What tells the exchange that a chat rests, by the record that Claude writes of its process.

use co_core::{
    SessionRecord,
    SessionRecords,
};
use co_watch::{
    conversations::stirs::Stirs,
    duty::News,
};

use super::*;

/// The records of the running processes in a folder of their own.
struct Desk {
    folder: TempDir,
    stirs: Stirs,
    news: Box<dyn News>,
}

impl Desk {
    fn open() -> Outcome<Desk> {
        let folder = TempDir::new()?;
        let (bell, rung) = Bell::hung();
        let stirs = Stirs::of(SessionRecords(folder.path().to_owned()), move || {
            bell.ring()
        })?;
        let news = rung.taken().ok_or("a bell")?;
        Ok(Desk {
            folder,
            stirs,
            news,
        })
    }

    fn file(&self, pid: i32) -> PathBuf {
        self.folder.path().join(format!("{pid}.json"))
    }

    /// Claude writes over the record of the process `pid` that it is `status` since `at`.
    fn writes(&self, pid: i32, status: &str, at: i64) -> Outcome<SessionRecord> {
        let record = SessionRecord {
            pid: Some(pid),
            status: Some(status.to_owned()),
            status_updated_at: Some(at),
            ..SessionRecord::default()
        };
        fs::write(self.file(pid), serde_json::to_vec(&record)?)?;
        Ok(record)
    }

    /// Ends it: whether nothing rang since the last ring that was waited for.
    fn ends_quiet(self) -> bool {
        let Desk {
            stirs, mut news, ..
        } = self;
        drop(stirs);
        news.wait().is_err()
    }
}

/// Breaks: leave the end of a turn, or of a process, to the timer; or lose the one that came between the look and the wait.
#[test]
fn the_end_of_a_turn_or_a_process_that_is_awaited_rings() -> Outcome {
    let mut desk = Desk::open()?;
    desk.stirs.awaits(desk.writes(7, "busy", 1)?);
    desk.writes(7, "idle", 2)?;
    desk.news.wait()?;

    desk.stirs.awaits(desk.writes(7, "busy", 3)?);
    fs::remove_file(desk.file(7))?;
    desk.news.wait()?;

    let seen = desk.writes(8, "busy", 1)?;
    desk.writes(8, "idle", 2)?;
    desk.stirs.awaits(seen);
    desk.news.wait()?;
    assert!(desk.ends_quiet());
    Ok(())
}

/// Breaks: ring for a chat that rests as it did, and the duty looks without end; or for a turn that goes on.
#[test]
fn a_chat_that_is_as_it_was_rings_nothing() -> Outcome {
    let desk = Desk::open()?;
    desk.stirs.awaits(desk.writes(7, "idle", 1)?);
    desk.stirs.awaits(desk.writes(8, "busy", 1)?);
    desk.writes(8, "busy", 2)?;
    assert!(desk.ends_quiet());
    Ok(())
}
