//! A path with its links followed, as Python's `os.path.realpath` gives it.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Python's `os.path.realpath`, non-strict: each link is followed, to a target that does not exist too, and the rest
/// is kept as written.
pub trait Realpath {
    /// The path resolved.
    fn realpath(&self) -> PathBuf;
}

impl Realpath for Path {
    fn realpath(&self) -> PathBuf {
        let absolute = if self.is_relative() {
            env::current_dir().unwrap_or_default().join(self)
        } else {
            self.to_path_buf()
        };
        let mut rest = Step::of(&absolute);
        let mut hops = 0;
        let mut done = PathBuf::from("/");
        while let Some(step) = rest.pop() {
            match step {
                Step::Root => done = PathBuf::from("/"),
                Step::Up => {
                    done.pop();
                }
                Step::Name(name) => {
                    let next = done.join(name);
                    match fs::read_link(&next) {
                        Ok(target) if hops < LINK_HOPS => {
                            hops += 1;
                            rest.extend(Step::of(&target));
                        }
                        _ => done = next,
                    }
                }
            }
        }
        done
    }
}

/// How many links one [`Realpath::realpath`] follows; past it the link stays as written, as Python keeps a link loop.
const LINK_HOPS: usize = 40;

/// A part of a path still to resolve.
enum Step {
    Root,
    Up,
    Name(OsString),
}

impl Step {
    /// The parts of `path`, last first, so popping walks it from the start.
    fn of(path: &Path) -> Vec<Step> {
        path.components()
            .rev()
            .filter_map(|c| match c {
                Component::RootDir => Some(Step::Root),
                Component::ParentDir => Some(Step::Up),
                Component::Normal(name) => Some(Step::Name(name.to_owned())),
                Component::Prefix(_) | Component::CurDir => None,
            })
            .collect()
    }
}
