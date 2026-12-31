//! The files that stand beside messages: what Slack says of each, and its bytes.

use std::fmt;

use co_core::{
    Approvals,
    Beginning as _,
    OneLine as _,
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
use serde::Deserialize;

use crate::{
    call::{
        Slack,
        SlackCallError,
    },
    event::Known,
    thread::{
        Speaker,
        Talk,
    },
};

/// The one place whose files the application asks for, and so the one that gets its token with a file's address.
pub(crate) const FILES: &str = "https://files.slack.com/";
/// The most files that anybody is told of: of a message and its thread, or by name beside the words of one message or one e-mail.
pub(crate) const NAMED: usize = 10;

/// Where a file's bytes lie, as Slack says.
#[derive(Clone, PartialEq, Eq)]
enum Place {
    /// At this address.
    Address(String),
    /// Where Slack says once it is asked for the file of this id: it lists one inside an e-mail at a host that gets no token.
    Id(String),
}

impl Place {
    /// Its path at [`FILES`]; none for an address of another form.
    fn path(&self) -> Option<FilePath<'_>> {
        let Place::Address(address) = self else {
            return None;
        };
        let path = address.strip_prefix(FILES)?;
        let is_plain =
            |c: char| c.is_ascii_alphanumeric() || "/._~%-+=&?,;:@!$'()*".contains(c);
        path.chars().all(is_plain).then_some(FilePath(path))
    }
}

/// A file beside a message, as Slack says it is. Nothing in it is certain: its kind and its size are read off its bytes.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SlackFile {
    name: Option<String>,
    mimetype: Option<String>,
    size: Option<u64>,
    /// None for a file that lies outside Slack, or whose place Slack doesn't name.
    place: Option<Place>,
    mail: Option<Mail>,
    /// Whether it lay inside an e-mail.
    in_mail: bool,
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
pub(crate) struct Listed {
    name: Option<String>,
    mimetype: Option<String>,
    size: Option<u64>,
    mode: Option<String>,
    is_external: Option<bool>,
    url_private: Option<String>,
    url_private_download: Option<String>,
    // An e-mail's own, each of which may have another form and leaves the file what it is.
    subject: Option<Known<String>>,
    from: Option<Known<Vec<Known<MailAddress>>>>,
    plain_text: Option<Known<String>>,
    preview_plain_text: Option<Known<String>>,
    has_more: Option<Known<bool>>,
    attachments: Option<Known<Vec<Known<MailAttachment>>>>,
}

/// Somebody whom an e-mail names.
#[derive(Deserialize)]
struct MailAddress {
    address: Option<String>,
    name: Option<String>,
}

/// A file inside an e-mail.
#[derive(Deserialize)]
struct MailAttachment {
    filename: Option<String>,
    mimetype: Option<String>,
    size: Option<u64>,
    slack_file_id: Option<String>,
}

impl From<MailAttachment> for SlackFile {
    /// Its name says where it lay: whoever posted the e-mail only forwarded it.
    fn from(attachment: MailAttachment) -> SlackFile {
        let name = attachment.filename.as_deref().unwrap_or("a file");
        SlackFile {
            name: Some(format!("inside an e-mail: {name}")),
            mimetype: attachment.mimetype,
            size: attachment.size,
            place: attachment.slack_file_id.map(Place::Id),
            in_mail: true,
            ..SlackFile::default()
        }
    }
}

/// An e-mail that was forwarded into the chat, whose text Slack lists in place of a download. Whoever sent it wrote all of
/// it, its sender's name too.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Mail {
    from: Vec<String>,
    subject: String,
    /// None where Slack lists none, as of an e-mail that holds a picture alone.
    text: Option<String>,
    /// Whether Slack has more of its text than it lists.
    is_cut: bool,
}

impl Mail {
    /// The most characters that are read of its text.
    const MOST: usize = 20_000;
    /// The most characters of its senders, and of its subject.
    const LINE: usize = 300;

    /// `text` without the marks that keep a file from being a plain text.
    fn plain(text: &str) -> String {
        let is_mark = |c: char| c.is_control() && !matches!(c, '\n' | '\t');
        text.replace("\r\n", "\n").replace(is_mark, " ")
    }

    /// The beginning of `text` in one line.
    fn line(text: &str) -> String {
        Mail::plain(text).one_line().beginning(Mail::LINE)
    }
}

impl From<MailAddress> for String {
    /// `Ada <ada@shop.example>`, or the one of the two that is there.
    fn from(MailAddress { address, name }: MailAddress) -> String {
        let [name, address] =
            [name, address].map(|part| Mail::line(&part.unwrap_or_default()));
        match (name.is_empty(), address.is_empty()) {
            (false, false) => format!("{name} <{address}>"),
            _ => name + &address,
        }
    }
}

impl fmt::Display for Mail {
    /// Its sender and its subject, each in a line, and below them its text.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let said = |text: &str| match text.is_empty() {
            true => "not said".to_owned(),
            false => text.to_owned(),
        };
        writeln!(f, "An e-mail, forwarded into the chat.")?;
        let from = self.from.join(", ").beginning(Mail::LINE);
        writeln!(f, "From: {}", said(&from))?;
        writeln!(f, "Subject: {}\n", said(&self.subject))?;
        let Some(text) = &self.text else {
            return f.write_str("[Slack lists no text of it]");
        };
        let begins: String = text.chars().take(Mail::MOST).collect();
        f.write_str(&begins)?;
        if self.is_cut || begins.len() < text.len() {
            f.write_str("\n[The rest of the e-mail is left out here]")?;
        }
        Ok(())
    }
}

impl Listed {
    /// The e-mail it is: only one has a sender or a subject.
    fn mail(&mut self) -> Option<Mail> {
        let mut text = |field: fn(&mut Listed) -> &mut Option<Known<String>>| {
            let text = field(self).take().and_then(Known::into_read)?;
            (!text.trim().is_empty()).then_some(text)
        };
        let subject = text(|listed| &mut listed.subject);
        let whole = text(|listed| &mut listed.plain_text);
        let preview = text(|listed| &mut listed.preview_plain_text);
        let from = self.from.take().and_then(Known::into_read);
        let from = from.unwrap_or_default().into_iter();
        let from: Vec<String> = from
            .filter_map(Known::into_read)
            .map(String::from)
            .filter(|from| !from.is_empty())
            .collect();
        if subject.is_none() && from.is_empty() {
            return None;
        }
        let has_more = self.has_more.take().and_then(Known::into_read);
        let is_cut = has_more == Some(true) || whole.is_none();
        Some(Mail {
            from,
            subject: Mail::line(&subject.unwrap_or_default()),
            text: whole.or(preview).map(|text| Mail::plain(&text)),
            is_cut,
        })
    }

    /// Where its bytes lie, unless that is outside Slack.
    fn place(&mut self) -> Option<Place> {
        let is_elsewhere =
            self.is_external == Some(true) || self.mode.as_deref() == Some("external");
        let address = self.url_private_download.take();
        let address = address.or_else(|| self.url_private.take());
        address.filter(|_| !is_elsewhere).map(Place::Address)
    }

    /// The file, and behind it those inside it where it is an e-mail.
    fn files(mut self) -> Vec<SlackFile> {
        let attachments = self.attachments.take().and_then(Known::into_read);
        let inside = attachments.unwrap_or_default().into_iter();
        let inside = inside.map(|one| {
            let read = one.into_read();
            read.map(SlackFile::from).unwrap_or_else(|| SlackFile {
                in_mail: true,
                ..SlackFile::default()
            })
        });
        let mail = self.mail();
        let file = SlackFile {
            place: self.place(),
            name: self.name,
            mimetype: self.mimetype,
            size: self.size,
            mail,
            in_mail: false,
        };
        [file].into_iter().chain(inside).collect()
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
    /// The files that `listed` names, each e-mail with those inside it. One in a form that Slack doesn't document is there
    /// without a word on it.
    pub(crate) fn all(listed: Vec<Known<Listed>>) -> Vec<SlackFile> {
        let files = listed
            .into_iter()
            .flat_map(|entry| match entry.into_read() {
                Some(listed) => listed.files(),
                None => vec![SlackFile::default()],
            });
        files.collect()
    }

    /// Each e-mail among `files`, which [`SlackFile::all`] gave, with its own file and those inside it.
    pub(crate) fn mails(
        files: &[SlackFile],
    ) -> impl Iterator<Item = (&Mail, &[SlackFile])> {
        let entries = files.chunk_by(|_, next| next.in_mail);
        entries.filter_map(|entry| {
            let mail = entry.first()?.mail()?;
            Some((mail, entry))
        })
    }

    /// Whether it is an e-mail or lay inside one: whoever posted it only forwarded it.
    pub(crate) fn is_of_mail(&self) -> bool {
        self.in_mail || self.mail.is_some()
    }

    /// The e-mail it is, if it is one.
    pub(crate) fn mail(&self) -> Option<&Mail> {
        self.mail.as_ref()
    }

    /// Its name, as a line shows it.
    pub(crate) fn name(&self) -> FileName {
        FileName::from(self.name.clone().unwrap_or_default())
    }

    /// The names of the first [`NAMED`] of `files`, and how many more there are.
    pub(crate) fn names<'f>(
        files: impl IntoIterator<Item = &'f SlackFile>,
    ) -> (Vec<FileName>, usize) {
        let mut files = files.into_iter();
        let named = files.by_ref().take(NAMED).map(SlackFile::name).collect();
        (named, files.count())
    }

    /// What Slack takes it for; an e-mail is read as a text, whatever Slack calls it.
    pub(crate) fn seems(&self) -> FileKind {
        if self.mail.is_some() {
            return FileKind::Text;
        }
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
}

/// The files of a message and its thread, each with whether it is from whoever wrote the message. An e-mail never is: they
/// only forwarded it.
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
                in_mail: file.in_mail,
                content,
            };
            (is_theirs && file.mail().is_none(), given)
        });
        Files(given.collect())
    }

    /// What Slack says of the file of this `id`.
    fn shown(&self, id: &str) -> Result<Listed, SlackCallError> {
        #[derive(Deserialize)]
        struct Info {
            file: Listed,
        }
        let info: Info = self.read("files.info", &[("file", id)])?;
        Ok(info.file)
    }

    /// The text of `file` where it is an e-mail, else its bytes, as many as Slack says it has: a page that asks for a sign-in
    /// in its place has another number.
    fn load(
        &self,
        file: &SlackFile,
        left: &mut Allowance,
        number: u32,
    ) -> Result<Vec<u8>, LeftOut> {
        if let Some(mail) = file.mail() {
            if mail.text.is_none() {
                tracing::warn!(file = number, "slack: an e-mail came without a text");
            }
            let text = mail.to_string().into_bytes();
            left.take(text.len() as u64)?;
            return Ok(text);
        }
        // A file inside an e-mail takes a place by the size in the e-mail's list, so that no call is made for one without room,
        // and one that fails costs its place. What Slack says of the file itself then stands for it.
        let mut room = *left;
        let (place, size) = match &file.place {
            Some(Place::Id(id)) => {
                left.take(file.size.unwrap_or_default())?;
                let mut shown = self.shown(id).map_err(|error| {
                    tracing::warn!(file = number, %error, "slack: a file was not shown");
                    match error.is_final() || error.is_places_own() {
                        true => LeftOut::Refused,
                        false => LeftOut::Unloaded,
                    }
                })?;
                (shown.place(), shown.size.or(file.size))
            }
            listed => (listed.clone(), file.size),
        };
        let (Some(path), Some(size)) = (place.as_ref().and_then(Place::path), size)
        else {
            tracing::warn!(
                file = number,
                place = place.is_some(),
                size,
                "slack: a file has no address that may be opened, or no size"
            );
            return Err(LeftOut::Unoffered);
        };
        // curl takes a bound of zero for none.
        if size == 0 {
            return Err(LeftOut::Kind);
        }
        room.take(size)?;
        *left = room;
        let bytes = self.fetch(path, size).map_err(|error| {
            tracing::warn!(file = number, %error, "slack: a file did not load");
            match error {
                SlackCallError::Larger { .. } => LeftOut::OtherSize,
                _ => LeftOut::Unloaded,
            }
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
                Err(LeftOut::OtherSize)
            }
        }
    }
}
