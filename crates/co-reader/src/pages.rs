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
static OBJECT: LazyLock<Regex> = pattern!(bytes r"(?-u)\b(\d{1,10})\s+\d{1,5}\s+obj\b");
/// Where an object's own words end.
static END: LazyLock<Regex> = pattern!(bytes r"(?-u)\bendobj\b|\bstream\r?\n");
static CATALOG: LazyLock<Regex> = pattern!(bytes r"(?-u)/Type\s*/Catalog\b");
/// The top of the tree, as a catalog names it.
static TOP: LazyLock<Regex> = pattern!(bytes r"(?-u)/Pages\s+(\d{1,10})\s+\d{1,5}\s+R\b");
static BRANCH: LazyLock<Regex> = pattern!(bytes r"(?-u)/Type\s*/Pages\b");
static KIDS: LazyLock<Regex> = pattern!(bytes r"(?-u)/Kids\s*\[([^\]]*)\]");
static KID: LazyLock<Regex> = pattern!(bytes r"(?-u)\b(\d{1,10})\s+\d{1,5}\s+R\b");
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
    /// A branch, with the numbers of what it holds; none where it names them in a form that is not read.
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

impl Tree {
    /// That of the PDF `bytes`; none where its packed objects can't be read or unpack to more than [`Pages::UNPACKED`].
    fn of(bytes: &[u8]) -> Option<Tree> {
        let mut tree = Tree::default();
        let mut room = Pages::UNPACKED;
        let mut objects = OBJECT.find_iter(bytes).peekable();
        while let Some(object) = objects.next() {
            let Some(own) = OBJECT.number(object.as_bytes()) else {
                continue;
            };
            // Up to the next object alone, so that no byte is read twice.
            let next = objects.peek().map_or(bytes.len(), |next| next.start());
            let rest = &bytes[object.end()..next];
            let (words, stream) = match END.find(rest) {
                Some(end) => (&rest[..end.start()], &rest[end.end()..]),
                None => (rest, &rest[rest.len()..]),
            };
            let words = &*Tree::spelled(words);
            match PACKED.is_match(words) {
                false => tree.add(own, words),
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

    /// `words` with each letter of a name as itself.
    fn spelled(words: &[u8]) -> Cow<'_, [u8]> {
        LETTER.replace_all(words, |found: &Captures<'_>| {
            let code = str::from_utf8(&found[1]).ok();
            let letter = code.and_then(|code| u8::from_str_radix(code, 16).ok());
            letter.map_or_else(|| found[0].to_vec(), |letter| vec![letter])
        })
    }

    /// Adds the object `own`, which says `words`, where it is of the tree.
    fn add(&mut self, own: u32, words: &[u8]) {
        if CATALOG.is_match(words) {
            self.tops.extend(TOP.number::<u32>(words));
        }
        let node = if BRANCH.is_match(words) {
            let kids = KIDS.captures(words).and_then(|kids| kids.get(1));
            Node::Branch(kids.and_then(|kids| {
                let kids = KID.find_iter(kids.as_bytes());
                kids.map(|kid| KID.number(kid.as_bytes())).collect()
            }))
        } else if PAGE.is_match(words) {
            Node::Page
        } else {
            return;
        };
        self.nodes.entry(own).or_default().push(node);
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
            self.add(own, &Tree::spelled(objects.get(place as usize..end)?));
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
