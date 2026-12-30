//! How many pages a PDF has, by the tree that its catalog names.

use std::{
    borrow::Cow,
    collections::HashMap,
    io::Read as _,
    str::{
        self,
        FromStr,
    },
    sync::LazyLock,
};

use co_core::pattern;
use flate2::read::ZlibDecoder;
use regex::bytes::{
    Captures,
    Regex,
};

/// Where an object begins, by its number.
static OBJECT: LazyLock<Regex> = pattern!(bytes r"(?-u)\b(\d+)\s+\d+\s+obj\b");
/// The top of the tree, as a catalog names it, or the type of a branch, which is written alike.
static TOP: LazyLock<Regex> =
    pattern!(bytes r"(?-u)(/Type\s*)?/Pages\b(?:\s+(\d+)\s+\d+\s+R\b)?");
static KIDS: LazyLock<Regex> = pattern!(bytes r"(?-u)/Kids\b(?:\s*\[([^\]]*)\])?");
/// The next of the kids.
static KID: LazyLock<Regex> = pattern!(bytes r"(?-u)^\s*(\d+)\s+\d+\s+R\b");
static PAGE: LazyLock<Regex> = pattern!(bytes r"(?-u)/Type\s*/Page\b");
/// A stream that holds objects.
static PACKED: LazyLock<Regex> = pattern!(bytes r"(?-u)/Type\s*/ObjStm\b");
/// Where the first of them begins in it.
static FIRST: LazyLock<Regex> = pattern!(bytes r"(?-u)/First\s+(\d{1,10})\b");
static NUMBER: LazyLock<Regex> = pattern!(bytes r"(?-u)\d+");
/// A letter that a name spells by its code: `/P#61ge` is `/Page`.
static LETTER: LazyLock<Regex> =
    pattern!(bytes r"(?-u)#(4[1-9A-Fa-f]|5[0-9Aa]|6[1-9A-Fa-f]|7[0-9Aa])");

/// How many pages a PDF has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pages(pub(crate) usize);

impl Pages {
    /// The most bytes that the packed objects of a PDF unpack to, together.
    const UNPACKED: u64 = 32 * 1024 * 1024;
    /// How many times an object of the tree is looked at, and how deep it is: the same branch may stand in it again and
    /// again, itself included.
    const LOOKS: usize = 10_000;
    const DEPTH: usize = 64;

    /// Those of the PDF `bytes`; none where some of its tree can't be read, is missing, or is too large to go through.
    pub(crate) fn of(bytes: &[u8]) -> Option<Pages> {
        let tree = Tree::of(bytes)?;
        let mut looks = Pages::LOOKS;
        let counts = tree.tops.iter();
        let counts = counts.map(|&top| tree.count(top, Pages::DEPTH, &mut looks));
        let most = Tree::most(counts)?;
        (most > 0).then_some(Pages(most))
    }
}

/// An object of the tree.
enum Node {
    Page,
    /// A branch, with the numbers of all it says to hold; none where it names some in a form that is not read.
    Branch(Option<Vec<u32>>),
}

/// The objects of a PDF that its pages hang on. A changed PDF keeps the objects of before, so one number may have several.
#[derive(Default)]
struct Tree {
    nodes: HashMap<u32, Vec<Node>>,
    tops: Vec<u32>,
}

/// A pattern whose first group is a number.
trait Numbered {
    /// The number that it finds in `words`.
    fn number<N: FromStr>(&self, words: &[u8]) -> Option<N>;
}

impl Numbered for Regex {
    fn number<N: FromStr>(&self, words: &[u8]) -> Option<N> {
        let found = self.captures(words)?;
        str::from_utf8(found.get(1)?.as_bytes()).ok()?.parse().ok()
    }
}

/// What an object says, and the stream behind it.
struct Words<'o> {
    /// Its own words, a space for each comment and each string among them: what those say is nothing that a reader goes by.
    words: Vec<u8>,
    stream: &'o [u8],
}

impl<'o> Words<'o> {
    /// Those of the object that begins with `rest`. None where a comment or a string is not over at its end, unless that `is_all`
    /// there is and a comment ends with it: what looks like the next object stands inside this one then.
    fn of(rest: &'o [u8], is_all: bool) -> Option<Words<'o>> {
        let mut words = Vec::new();
        let mut at = 0;
        while let Some(&byte) = rest.get(at) {
            let here = &rest[at..];
            let length = match byte {
                b'%' => match here.iter().position(|byte| b"\r\n".contains(byte)) {
                    Some(length) => length,
                    None if is_all => here.len(),
                    None => return None,
                },
                b'(' => Words::string(here)?,
                // A reader takes it for a space.
                0 => 1,
                _ => {
                    let is_begun =
                        words.last().is_some_and(|last| Words::is_of_word(*last));
                    if !is_begun && Words::begins(here, b"endobj") {
                        break;
                    }
                    if !is_begun && Words::begins(here, b"stream") {
                        let stream = &here[b"stream".len()..];
                        let stream = stream.trim_ascii_start();
                        return Some(Words { words, stream });
                    }
                    words.push(byte);
                    at += 1;
                    continue;
                }
            };
            words.push(b' ');
            at += length;
        }
        Some(Words { words, stream: &[] })
    }

    /// How long the string is that `here` begins with; none where it has no end. One in it, in brackets, is a part of it.
    fn string(here: &[u8]) -> Option<usize> {
        let (mut depth, mut is_plain) = (0_usize, false);
        for (at, byte) in here.iter().enumerate() {
            match byte {
                _ if is_plain => is_plain = false,
                b'\\' => is_plain = true,
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(at + 1);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// Whether `here` begins with the whole word `word`.
    fn begins(here: &[u8], word: &[u8]) -> bool {
        let after = here.strip_prefix(word);
        after.is_some_and(|after| {
            !after.first().is_some_and(|&next| Words::is_of_word(next))
        })
    }

    /// Whether `byte` goes on a word or a name.
    fn is_of_word(byte: u8) -> bool {
        !(byte.is_ascii_whitespace() || b"\0()<>[]{}%".contains(&byte))
    }

    /// `words` with each letter of a name as itself.
    fn spelled(words: &[u8]) -> Cow<'_, [u8]> {
        LETTER.replace_all(words, |found: &Captures<'_>| {
            let code = str::from_utf8(&found[1]).ok();
            let letter = code.and_then(|code| u8::from_str_radix(code, 16).ok());
            letter.map_or_else(|| found[0].to_vec(), |letter| vec![letter])
        })
    }
}

impl Tree {
    /// That of the PDF `bytes`; none where an object's words or its packed objects can't be read, or these unpack to more than
    /// [`Pages::UNPACKED`].
    fn of(bytes: &[u8]) -> Option<Tree> {
        let mut tree = Tree::default();
        let mut room = Pages::UNPACKED;
        let mut objects = OBJECT.find_iter(bytes).peekable();
        while let Some(object) = objects.next() {
            let Some(own) = OBJECT.number(object.as_bytes()) else {
                continue;
            };
            // Up to the next object alone, so that no byte is read twice.
            let next = objects.peek().map(|next| next.start());
            let rest = &bytes[object.end()..next.unwrap_or(bytes.len())];
            let Words { words, stream } = Words::of(rest, next.is_none())?;
            let words = &*Words::spelled(&words);
            match PACKED.is_match(words) {
                false => tree.add(own, words)?,
                true => {
                    let mut unpacked = Vec::new();
                    let mut packed = ZlibDecoder::new(stream).take(room);
                    packed.read_to_end(&mut unpacked).ok()?;
                    room = Some(packed.limit()).filter(|&left| left > 0)?;
                    tree.add_packed(words, &unpacked)?;
                }
            }
        }
        Some(tree)
    }

    /// Adds the object `own`, which says `words`, where it is of the tree. A reader takes an object for what it is used as,
    /// whatever type it gives itself: one that names a top is a catalog, and one with kids a branch. None where it names
    /// a top in a form that is not read.
    fn add(&mut self, own: u32, words: &[u8]) -> Option<()> {
        for top in TOP.captures_iter(words) {
            match (top.get(1), top.get(2)) {
                (_, Some(top)) => {
                    let top = str::from_utf8(top.as_bytes()).ok()?;
                    self.tops.push(top.parse().ok()?);
                }
                (Some(_), None) => {}
                (None, None) => return None,
            }
        }
        let mut kids = KIDS.captures_iter(words).peekable();
        let node = if kids.peek().is_some() {
            let kids = kids.map(|kids| Tree::kids(kids.get(1)?.as_bytes()));
            Node::Branch(kids.collect::<Option<Vec<_>>>().map(|kids| kids.concat()))
        } else if PAGE.is_match(words) {
            Node::Page
        } else {
            return Some(());
        };
        self.nodes.entry(own).or_default().push(node);
        Some(())
    }

    /// The numbers of the kids that `list` names; none where anything else stands in it.
    fn kids(mut list: &[u8]) -> Option<Vec<u32>> {
        let mut kids = Vec::new();
        while !list.trim_ascii().is_empty() {
            let kid = KID.find(list)?;
            kids.push(KID.number(kid.as_bytes())?);
            list = &list[kid.end()..];
        }
        Some(kids)
    }

    /// Adds the objects in `unpacked`, a stream that `words` describe: first the number and the place of each, then they.
    /// None where it is not so.
    fn add_packed(&mut self, words: &[u8], unpacked: &[u8]) -> Option<()> {
        let (head, objects) = unpacked.split_at_checked(FIRST.number(words)?)?;
        let numbers = NUMBER
            .find_iter(head)
            .map(|number| str::from_utf8(number.as_bytes()).ok()?.parse::<u32>().ok());
        let numbers = numbers.collect::<Option<Vec<u32>>>()?;
        let (places, _) = numbers.as_chunks::<2>();
        let ends = places.iter().skip(1).map(|&[_, place]| place as usize);
        let ends = ends.chain([objects.len()]);
        for (&[own, place], end) in places.iter().zip(ends) {
            let Words { words, .. } = Words::of(objects.get(place as usize..end)?, true)?;
            self.add(own, &Words::spelled(&words))?;
        }
        Some(())
    }

    /// The largest of `counts`; none where one of them is none.
    fn most(mut counts: impl Iterator<Item = Option<usize>>) -> Option<usize> {
        counts.try_fold(0, |most, count| Some(count?.max(most)))
    }

    /// The pages below the object `own`, the most that one with this number holds; none where something is missing.
    fn count(&self, own: u32, depth: usize, looks: &mut usize) -> Option<usize> {
        *looks = looks.checked_sub(1)?;
        let depth = depth.checked_sub(1)?;
        let nodes = self.nodes.get(&own)?.iter();
        Tree::most(nodes.map(|node| match node {
            Node::Page => Some(1),
            Node::Branch(kids) => {
                let kids = kids.as_ref()?.iter();
                kids.map(|&kid| self.count(kid, depth, looks)).sum()
            }
        }))
    }
}
