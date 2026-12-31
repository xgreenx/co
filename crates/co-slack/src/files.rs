//! The files that stand beside messages: what Slack says of each, and its bytes.

use std::{
    collections::BTreeSet,
    fmt,
};

use co_core::{
    Approvals,
    SlackPerson,
    attached::{
        FileKind,
        FileName,
    },
};
use co_reader::{
    Allowance,
    FileContent,
    GivenFile,
    LeftOut,
};
use serde::{
    Deserialize,
    de::IgnoredAny,
};

use crate::{
    call::Slack,
    thread::{
        Speaker,
        Talk,
    },
};

/// The one place whose files the application asks for, and so the one that gets its token with a file's address.
pub(crate) const FILES: &str = "https://files.slack.com/";
/// The most files of a message and its thread that anybody is told of.
const NAMED: usize = 10;

/// A file as Slack lists it with a message. Nothing in it is certain: its kind and its size are read off its bytes.
#[derive(Clone, Default, PartialEq, Eq, Deserialize)]
pub struct SlackFile {
    name: Option<String>,
    mimetype: Option<String>,
    size: Option<u64>,
    mode: Option<String>,
    is_external: Option<bool>,
    url_private: Option<String>,
    url_private_download: Option<String>,
}

impl fmt::Debug for SlackFile {
    /// Its size: the rest is somebody's text.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SlackFile")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// An entry of a message's files.
#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum Entry {
    File(SlackFile),
    /// One in a form that Slack doesn't document.
    Other(IgnoredAny),
}

impl From<Entry> for SlackFile {
    fn from(entry: Entry) -> SlackFile {
        match entry {
            Entry::File(file) => file,
            Entry::Other(IgnoredAny) => SlackFile::default(),
        }
    }
}

/// The path of a file at [`FILES`], of characters that every program reads alike.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FilePath<'f>(&'f str);

impl fmt::Display for FilePath<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl SlackFile {
    /// Its name, as a line shows it.
    pub(crate) fn name(&self) -> FileName {
        FileName::from(self.name.clone().unwrap_or_default())
    }

    /// What Slack takes it for.
    pub(crate) fn seems(&self) -> FileKind {
        let kinds = [
            FileKind::Png,
            FileKind::Jpeg,
            FileKind::Webp,
            FileKind::Gif,
            FileKind::Pdf,
        ];
        let named = self.mimetype.as_deref().unwrap_or_default();
        let known = kinds.into_iter().find(|kind| kind.content_type() == named);
        known.unwrap_or(match named.starts_with("text/") {
            true => FileKind::Text,
            false => FileKind::Other,
        })
    }

    /// Where its bytes lie; none for a file that lies outside Slack or whose address is of another form.
    fn path(&self) -> Option<FilePath<'_>> {
        let is_elsewhere =
            self.is_external == Some(true) || self.mode.as_deref() == Some("external");
        let address = self
            .url_private_download
            .as_ref()
            .or(self.url_private.as_ref());
        let path = address.filter(|_| !is_elsewhere)?.strip_prefix(FILES)?;
        let is_plain =
            |c: char| c.is_ascii_alphanumeric() || "/._~%-+=&?,;:@!$'()*".contains(c);
        path.chars().all(is_plain).then_some(FilePath(path))
    }
}

/// The files of a message and its thread, each with whether whoever wrote the message sent it.
pub(crate) struct Files(Vec<(bool, GivenFile)>);

impl Files {
    /// They once `leaves_out` went through all of them.
    pub(crate) fn without(self, leaves_out: impl FnOnce(&mut [GivenFile])) -> Files {
        let (theirs, mut given): (Vec<bool>, Vec<GivenFile>) = self.0.into_iter().unzip();
        leaves_out(&mut given);
        Files(theirs.into_iter().zip(given).collect())
    }

    /// All of them.
    pub(crate) fn all(&self) -> Vec<GivenFile> {
        self.0.iter().map(|(_, file)| file.clone()).collect()
    }

    /// Whether all that a question needs, the files `needed`, was left out for its size, and nothing that came with it was read.
    pub(crate) fn are_too_big(&self, needed: &BTreeSet<u32>) -> bool {
        self.0
            .iter()
            .all(|(_, file)| match needed.contains(&file.number) {
                true => file.is_too_big(),
                false => file.earlier || file.bytes().is_none(),
            })
    }

    /// Those of whoever wrote the message.
    pub(crate) fn theirs(self) -> Vec<GivenFile> {
        let theirs = self.0.into_iter().filter(|(is_theirs, _)| *is_theirs);
        theirs.map(|(_, file)| file).collect()
    }
}

impl Slack {
    /// The files of `talk`, whose last message `from` wrote: its own first, then those before it, the newest first. Each
    /// is read as long as there is room for it.
    pub(crate) fn files(
        &self,
        talk: &Talk,
        from: &SlackPerson,
        approvals: &Approvals,
    ) -> Files {
        let own = talk.files.iter().map(|file| (true, false, file));
        let before = talk.before.iter().rev().flat_map(|remark| {
            let is_theirs =
                matches!(&remark.by, Speaker::Other(person) if person == from);
            remark.files.iter().map(move |file| (is_theirs, true, file))
        });
        let mut left = Allowance::default();
        let given = own.chain(before).take(NAMED).zip(1..);
        let given = given.map(|((is_theirs, earlier, file), number)| {
            let content = self
                .load(file, &mut left, number)
                .map_or_else(FileContent::Left, |bytes| {
                    FileContent::of(bytes.into(), &mut left, approvals)
                });
            let given = GivenFile {
                number,
                name: file.name(),
                earlier,
                content,
            };
            (is_theirs, given)
        });
        Files(given.collect())
    }

    /// The bytes of `file`, as many as Slack says it has: a page that asks for a sign-in in its place has another number.
    fn load(
        &self,
        file: &SlackFile,
        left: &mut Allowance,
        number: u32,
    ) -> Result<Vec<u8>, LeftOut> {
        let (Some(path), Some(size)) = (file.path(), file.size) else {
            return Err(LeftOut::Unloaded);
        };
        // curl takes a bound of zero for none.
        if size == 0 {
            return Err(LeftOut::Kind);
        }
        left.take(size)?;
        let bytes = self.fetch(path, size).map_err(|error| {
            tracing::warn!(file = number, %error, "slack: a file did not load");
            LeftOut::Unloaded
        })?;
        match u64::try_from(bytes.len()) == Ok(size) {
            true => Ok(bytes),
            false => {
                tracing::warn!(
                    file = number,
                    size,
                    came = bytes.len(),
                    "slack: a file came in another size"
                );
                Err(LeftOut::Unloaded)
            }
        }
    }
}
