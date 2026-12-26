//! Whose turn it is in the folder of the versions: a version's way, or the main checkout's move to main. One keeps the
//! other out. A way lasts up to an hour, and nobody waits for it; a move lasts seconds, and a way waits for its end, for
//! nothing would start it again soon.

use std::fs;
use std::io;
use std::path::Path;

use co_sys::FileLock;

/// What either holds until its end.
const LOCK: &str = "lock";
/// What a move holds as well, and a way as long as it asks for [`LOCK`]: so what keeps a way out is another way.
const MOVES: &str = "moves";

/// A turn, over once this is dropped.
#[derive(Debug)]
pub struct Turn {
    _lock: FileLock,
    _moves: Option<FileLock>,
}

impl Turn {
    /// The turn of a version's way in `folder`, once no move is under way; none beside another way.
    pub(crate) fn of_a_way(folder: &Path) -> io::Result<Option<Turn>> {
        Ok(Turn::taken(folder)?.map(|(lock, _)| Turn {
            _lock: lock,
            _moves: None,
        }))
    }

    /// The turn of a move in `folder`; none beside a version's way.
    pub fn of_a_move(folder: &Path) -> io::Result<Option<Turn>> {
        Ok(Turn::taken(folder)?.map(|(lock, moves)| Turn {
            _lock: lock,
            _moves: Some(moves),
        }))
    }

    fn taken(folder: &Path) -> io::Result<Option<(FileLock, FileLock)>> {
        fs::create_dir_all(folder)?;
        let moves = FileLock::open(&folder.join(MOVES))?;
        Ok(FileLock::try_open(&folder.join(LOCK))?.map(|lock| (lock, moves)))
    }
}
