//! A run deletes what the owner read of a look. Each thing is examined again right before it goes, moved aside in single
//! steps under cargo's locks, and stands in the log before it moves.

use std::{
    fs,
    io,
    os::unix::fs::MetadataExt as _,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Clock,
    IfThere as _,
    MemberName,
};
use co_sys::{
    FreeSpace as _,
    OwnFolder as _,
    Size,
};

use crate::{
    clone::Clones,
    log::{
        Record,
        RunLog,
        Take,
    },
    look::{
        Disk,
        Examined,
        Goods,
        Kind,
        KindName,
        Stay,
    },
    users::{
        Users,
        UsersError,
    },
};
use co_docker::{
    Docker,
    UNHURRIED,
};

/// The folder in a thing that takes what goes of it.
pub(crate) const ASIDE: &str = ".co-disk-goes";

/// A run over the kinds the owner chose.
pub struct Run<'a> {
    /// The disk under the rules as they stand now.
    pub disk: &'a Disk<'a>,
    /// The member who asked for it; none for a press and for a run by itself.
    pub asked_by: Option<&'a MemberName>,
    /// Where each step is written down first.
    pub log: &'a RunLog,
    /// Who uses what at this moment.
    pub users: &'a dyn Fn() -> Result<Users, UsersError>,
    /// Whether the owner stopped all work.
    pub stopped: &'a dyn Fn() -> bool,
    /// The time.
    pub clock: &'a dyn Clock,
}

impl Run<'_> {
    /// Deletes what `chosen` names and may still go, one thing after the other, until the owner stops all work, and has
    /// Docker give back what it no longer uses. What `chosen` doesn't name stays.
    pub fn free(&self, chosen: &[Kind]) -> io::Result<()> {
        let lost = self
            .disk
            .rules
            .lost(self.disk.home)
            .map_err(io::Error::other)?;
        let by_itself = self.disk.unpressed.is_some();
        let idle = by_itself
            && chosen.iter().all(|kind| kind.goes.is_empty())
            && !self.log.is_unfinished()?;
        if idle && lost.is_empty() {
            return Ok(());
        }
        self.log.add(&Record::Began {
            at: self.clock.now().into(),
            free: self.disk.home.free_space()?,
            by_itself,
            asked_by: self.asked_by.cloned(),
            lost: lost.into_iter().map(Path::to_owned).collect(),
        })?;
        if !idle {
            self.log.finish()?;
        }
        let things = chosen
            .iter()
            .flat_map(|kind| kind.goes.iter().map(|thing| (kind.kind, &thing.name)));
        for (kind, name) in things {
            if (self.stopped)() {
                break;
            }
            let taken = match kind {
                KindName::Builds
                | KindName::Caches
                | KindName::Packages
                | KindName::Folders => self.take(kind, name),
                KindName::Images => self.take_image(name),
            };
            if let Some(why) = taken.unwrap_or_else(|error| Some(error.to_string())) {
                let name = name.clone();
                self.log.add(&Record::Stays {
                    kind,
                    stay: Stay { name, why },
                })?;
            }
        }
        if !idle && !(self.stopped)() {
            let gave = Docker::of_account(self.disk.runner).give_back(UNHURRIED);
            self.log.add(&Record::Docker(gave.into()))?;
        }
        self.log.add(&Record::Ended {
            at: self.clock.now().into(),
            free: self.disk.home.free_space()?,
        })
    }

    /// Takes the thing `name`, or says why it stays.
    fn take(&self, kind: KindName, name: &str) -> io::Result<Option<String>> {
        let folder = self.disk.home.join(name);
        let used = |folder: &Path| Disk::used(folder, &(self.users)());
        let Goods { paths, held, .. } = match self.disk.examine(
            kind,
            &folder,
            &used,
            &Clones::of(self.disk.runner),
        )? {
            Examined::Nothing => return Ok(None),
            Examined::Stays(why) => return Ok(Some(why)),
            Examined::Goes(goods) => goods,
        };
        if paths.is_empty() {
            return Ok(None);
        }
        let take = self.log.move_aside(kind, name, &folder, paths)?;
        // What waits for the locks goes on in the folder while the rest is deleted beside it.
        drop(held);
        self.log.delete(&take).map(|_| None)
    }

    /// Removes the image `name`, or says why it stays. Its registry confirms it first, and Docker itself refuses where a
    /// container came to it since.
    fn take_image(&self, name: &str) -> io::Result<Option<String>> {
        let images = self.disk.images();
        let Some(image) = images.find(name)? else {
            return Ok(None);
        };
        if let Some(why) = images.keeps(&image, &(self.users)()) {
            return Ok(Some(why));
        }
        if !images.is_held(&image) {
            return Ok(Some(
                "its registry does not confirm that it holds it".to_owned(),
            ));
        }
        self.log.add(&Record::Removes {
            image: image.name.clone(),
        })?;
        images.remove(&image).map_err(io::Error::other)?;
        self.log.add(&Record::Removed {
            image: image.name,
            bytes: image.size,
        })?;
        Ok(None)
    }
}

impl RunLog {
    /// Moves `paths`, which stand in `folder`, to an empty folder in it, each in one step, once the log names them.
    pub(crate) fn move_aside(
        &self,
        kind: KindName,
        name: &str,
        folder: &Path,
        paths: Vec<PathBuf>,
    ) -> io::Result<Take> {
        let aside = folder.join(ASIDE);
        match fs::create_dir(&aside) {
            // One a run made right before it died is empty; any other is not ours to delete.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                fs::remove_dir(&aside)?;
                fs::create_dir(&aside)?;
            }
            made => made?,
        }
        let held = fs::symlink_metadata(&aside)?;
        let take = Take {
            kind,
            name: name.to_owned(),
            aside,
            dev: held.dev(),
            ino: held.ino(),
            paths,
        };
        self.add(&Record::Takes(take.clone()))?;
        for (n, path) in take.paths.iter().enumerate() {
            fs::rename(path, take.aside.join(n.to_string()))?;
        }
        Ok(take)
    }

    /// Deletes what an earlier run moved aside and did not delete: only the very folder its log names.
    pub(crate) fn finish(&self) -> io::Result<()> {
        for take in self.unfinished()? {
            let left = match fs::symlink_metadata(&take.aside).if_there() {
                Ok(Some(held))
                    if held.is_dir()
                        && (held.dev(), held.ino()) == (take.dev, take.ino) =>
                {
                    self.delete(&take).map(drop)
                }
                Ok(Some(_)) => Err(io::Error::other("another folder stands there")),
                Ok(None) => self.add(&Record::Went {
                    aside: take.aside.clone(),
                    bytes: 0,
                }),
                Err(error) => Err(error),
            };
            // It stays, and the next run tries again.
            if let Err(error) = left {
                tracing::warn!(aside = %take.aside.display(), %error, "co disk: what an earlier run moved aside stays");
            }
        }
        Ok(())
    }

    /// Deletes the folder `take` names with all in it, and gives the bytes that it held. A link in it goes; what it leads to
    /// stays.
    pub(crate) fn delete(&self, take: &Take) -> io::Result<u64> {
        let mut size = Size::default();
        // The folder itself is the run's own and freed nothing.
        for moved in fs::read_dir(&take.aside)? {
            size.add(&moved?.path())?;
        }
        take.aside.remove_own()?;
        self.add(&Record::Went {
            aside: take.aside.clone(),
            bytes: size.bytes,
        })?;
        Ok(size.bytes)
    }
}
