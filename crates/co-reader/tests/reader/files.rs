//! What is read of a file, and what is left out before a person gets it.

use std::{
    io::Write as _,
    ops::Range,
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    Approvals,
    Build,
    Command,
    CommandRunner,
    Config,
    Done,
    Env,
    RunError,
};
use co_reader::{
    Allowance,
    Answerer,
    FileContent,
    FilesTold,
    GivenFile,
    LeftOut,
    Payer,
};
use flate2::{
    Compression,
    write::ZlibEncoder,
};

fn approvals() -> Approvals {
    Config::load(&Build::compiled())
        .expect("the build files")
        .approvals
}

/// Reads files against what is allowed for all of a message.
trait Reads {
    /// Why the file `bytes`, which comes with those before it, is left out; none where it is read.
    fn left(&mut self, bytes: &[u8]) -> Option<LeftOut>;
}

impl Reads for Allowance {
    fn left(&mut self, bytes: &[u8]) -> Option<LeftOut> {
        match FileContent::of(bytes.to_vec().into(), self, &approvals()) {
            FileContent::Read(_) => None,
            FileContent::Left(why) => Some(why),
        }
    }
}

/// Why the file `bytes` is left out where it comes alone; none where it is read.
fn left(bytes: &[u8]) -> Option<LeftOut> {
    Allowance::default().left(bytes)
}

/// The heads of a picture of each kind, `width` by `height` pixels.
fn pictures(width: u16, height: u16) -> [Vec<u8>; 6] {
    let (w, h) = (u32::from(width), u32::from(height));
    let (wide, high) = (width.to_be_bytes(), height.to_be_bytes());
    let png = [
        b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(),
        &w.to_be_bytes(),
        &h.to_be_bytes(),
    ];
    let gif = [
        b"GIF89a".as_slice(),
        &width.to_le_bytes(),
        &height.to_le_bytes(),
    ];
    let jpeg = [
        b"\xff\xd8\xff\xe0\0\x04ab\xff\xff\xc2\0\x11\x08".as_slice(),
        &high,
        &wide,
    ];
    let webp = b"RIFF\0\0\0\0WEBP".as_slice();
    let lossy = [
        webp,
        b"VP8 \0\0\0\0abc\x9d\x01\x2a",
        &width.to_le_bytes(),
        &height.to_le_bytes(),
    ];
    let lossless = ((w - 1) | (h - 1) << 14).to_le_bytes();
    let lossless = [webp, b"VP8L\0\0\0\0\x2f", &lossless];
    let extended = [
        webp,
        b"VP8X\0\0\0\0abcd",
        &(w - 1).to_le_bytes()[..3],
        &(h - 1).to_le_bytes()[..3],
    ];
    [
        png.concat(),
        gif.concat(),
        jpeg.concat(),
        lossy.concat(),
        lossless.concat(),
        extended.concat(),
    ]
}

/// Break: read a side of one kind from the wrong bytes, and a picture of gigabytes passes.
#[test]
fn a_picture_that_unpacks_too_large_is_left_out() {
    for ((width, height), why) in [
        ((800, 600), None),
        ((8_000, 5_000), None),
        ((8_001, 1), Some(LeftOut::Large)),
        ((1, 8_001), Some(LeftOut::Large)),
        ((7_000, 6_000), Some(LeftOut::Large)),
    ] {
        for (n, picture) in pictures(width, height).into_iter().enumerate() {
            assert_eq!(left(&picture), why, "kind {n} at {width} x {height}");
            let cut = &picture[..picture.len() - 1];
            assert_eq!(left(cut), Some(LeftOut::Kind), "kind {n}, cut");
        }
    }
}

/// Break: look for a credential in the part of a text alone that a session reads.
#[test]
fn a_text_with_a_credential_far_down_is_left_out() {
    let lines = "It works.\n".repeat(30_000);
    assert_eq!(left(lines.as_bytes()), None);
    let secret = format!("{lines}ghp_{}\n", "a1".repeat(18));
    assert_eq!(left(secret.as_bytes()), Some(LeftOut::Credential));
}

/// A `claude` that prints `answer` as what it says.
struct Claude(&'static str);

impl CommandRunner for Claude {
    fn run(&self, command: &Command<'_>) -> Result<Done, RunError> {
        let argv = command.argv();
        assert!(argv.windows(2).any(|pair| pair == ["--tools", ""]));
        assert!(!argv.iter().any(|word| word == "--mcp-config"));
        let line = format!(
            r#"{{"type":"result","total_cost_usd":0.001,"structured_output":{}}}"#,
            self.0
        );
        Ok(Done {
            program: "claude".to_owned(),
            code: Some(0),
            signal: None,
            stdout: line.into_bytes(),
            stderr: Vec::new(),
        })
    }
}

/// Breaks: let a file through that the session said nothing of, or that it was not sure about; count the text among the
/// files that were shown, and the wrong one stays out.
#[test]
fn a_file_goes_on_once_a_session_saw_no_credential_in_it() {
    let [picture, ..] = pictures(800, 600);
    let given = |bytes: &[u8]| GivenFile {
        number: 0,
        name: "a".to_owned().into(),
        earlier: false,
        in_mail: false,
        content: FileContent::Read(bytes.to_vec().into()),
    };
    let read = [&b"a log"[..], &picture, b"%PDF-1.7"].map(given);
    let cleaned = |answer| {
        let answerer = Answerer {
            runner: Arc::new(Claude(answer)),
            program: PathBuf::from("claude"),
            model: "a-model".to_owned(),
            payer: Payer::Caller,
            folder: PathBuf::from("/"),
            env: Env::default(),
        };
        let mut files = read.clone();
        answerer.clean(&mut files, 0.05);
        files.map(|file| match file.content {
            FileContent::Read(_) => None,
            FileContent::Left(why) => Some(why),
        })
    };
    let (credential, unchecked) = (Some(LeftOut::Credential), Some(LeftOut::Unchecked));
    for (answer, left) in [
        (
            r#"{"files":[{"file":1,"credential":"no"},{"file":2,"credential":"no"}]}"#,
            [None, None, None],
        ),
        (
            r#"{"files":[{"file":1,"credential":"yes"},{"file":2,"credential":"unsure"}]}"#,
            [None, credential, credential],
        ),
        (
            r#"{"files":[{"file":2,"credential":"yes"},{"file":2,"credential":"no"}]}"#,
            [None, unchecked, credential],
        ),
        ("null", [None, unchecked, unchecked]),
    ] {
        assert_eq!(cleaned(answer), left, "{answer}");
    }
}

/// Breaks: judge a log with its colours, and it is no text, or a credential hides behind one; or take out more than those,
/// and an archive is read as a text.
#[test]
fn a_log_is_read_without_its_colours() {
    let log = b"\x1b[1m\x1b[91merror\x1b[0m: it broke\x1b[K\n";
    let read =
        FileContent::of(log.to_vec().into(), &mut Allowance::default(), &approvals());
    let plain = b"error: it broke\n".to_vec().into();
    assert_eq!(read, FileContent::Read(plain));
    let secret = format!("ghp_\x1b[1m{}\x1b[0m\n", "a1".repeat(18));
    assert_eq!(left(secret.as_bytes()), Some(LeftOut::Credential));
    for none in [
        &b"\x1b[0m"[..],
        b"\x1b[0mPK\x03\x04 more",
        b"one.txt\0\0two",
    ] {
        assert_eq!(left(none), Some(LeftOut::Kind));
    }
}

/// The objects of a PDF of `pages` pages in branches of ten, from the number 1.
fn objects(pages: usize) -> Vec<String> {
    let branches = pages.div_ceil(10);
    let refs =
        |numbers: Range<usize>| numbers.map(|n| format!("{n} 0 R ")).collect::<String>();
    let top = format!(
        "<< /Type /Pages /Count {pages} /Kids [{}] >>",
        refs(3..3 + branches)
    );
    let first = 3 + branches;
    let branch = |n: usize| {
        let kids = first + n * 10..first + pages.min((n + 1) * 10);
        format!("<</Type/Pages/Parent 2 0 R/Kids[{}]>>", refs(kids))
    };
    let mut objects = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_owned(), top];
    objects.extend((0..branches).map(branch));
    objects.extend((0..pages).map(|_| "<< /Type /Page /Parent 2 0 R >>".to_owned()));
    objects
}

/// A PDF of `objects`, each by itself.
fn plain(objects: &[String]) -> Vec<u8> {
    let objects = objects.iter().zip(1..);
    let objects = objects.map(|(object, n)| format!("{n} 0 obj\n{object}\nendobj\n"));
    format!("%PDF-1.4\n{}", objects.collect::<String>()).into_bytes()
}

/// A PDF of `objects`, all in one packed stream.
fn packed(objects: &[String]) -> Vec<u8> {
    let (mut head, mut body) = (String::new(), String::new());
    for (object, n) in objects.iter().zip(1..) {
        head += &format!("{n} {} ", body.len());
        body += &format!("{object} ");
    }
    let mut stream = ZlibEncoder::new(Vec::new(), Compression::best());
    stream
        .write_all(format!("{head}{body}").as_bytes())
        .expect("a stream in memory");
    let stream = stream.finish().expect("a stream in memory");
    let about = format!(
        "%PDF-1.7\n999 0 obj\n<</Type/ObjStm/N {}/First {}/Filter/FlateDecode/Length {}>>stream\r\n",
        objects.len(),
        head.len(),
        stream.len()
    );
    [about.as_bytes(), &stream, b"\nendstream\nendobj\n"].concat()
}

/// Breaks: go by the bytes alone; count the objects outside a packed stream alone; pass over a page whose name is spelled
/// by codes; or give each PDF of a message thirty pages of its own.
#[test]
fn a_pdf_of_too_many_pages_is_left_out() {
    for form in [plain, packed] {
        assert_eq!(left(&form(&objects(1))), None);
        assert_eq!(left(&form(&objects(30))), None);
        let long = form(&objects(31));
        assert_eq!(left(&long), Some(LeftOut::Long));
        let mut room = Allowance::default();
        let twenty = form(&objects(20));
        assert_eq!(room.left(&twenty), None);
        assert_eq!(room.left(&twenty), Some(LeftOut::Long));
        assert_eq!(room.left(&form(&objects(10))), None);
    }
    for form in [plain, packed] {
        let spelled = |pages| {
            let objects = objects(pages).into_iter();
            let objects = objects.map(|object| {
                object
                    .replace("/Page", "/P#61ge")
                    .replace("/Catalog", "/C#61t#61log")
                    .replace("/Kids", "/#4bids")
            });
            form(&objects.collect::<Vec<_>>())
        };
        assert_eq!(left(&spelled(30)), None);
        let one = concat!(
            "901 0 obj <</Type/Catalog/Pages 902 0 R>> endobj\n",
            "902 0 obj <</Type/Pages/Kids[903 0 R]>> endobj\n",
            "903 0 obj <</Type/Page>> endobj\n",
        );
        let both = [&spelled(31), one.as_bytes()].concat();
        assert_eq!(left(&both), Some(LeftOut::Long));
    }
    let file = GivenFile {
        number: 2,
        name: "a".to_owned().into(),
        earlier: false,
        in_mail: false,
        content: FileContent::Left(LeftOut::Long),
    };
    let told = FilesTold(&[file]).to_string();
    assert!(
        told.starts_with("I left out file 2: it is too long"),
        "{told}"
    );
}

/// A PDF of some pages that hides them, by the words it puts for others in one of its objects.
struct Hidden {
    /// What it is, and the end of the file besides.
    what: &'static str,
    /// The place of the object among [`objects`], and the words that go.
    object: usize,
    was: &'static str,
    now: &'static str,
    besides: &'static str,
}

/// Breaks: read what a comment or a string says as the object's own words, or end the object with them; or go by the type that
/// an object gives itself; or pass over a page that is named in an unusual form.
#[test]
fn a_pdf_that_hides_its_pages_is_left_out() {
    const CATALOG: &str = "901 0 obj <</Type/Catalog/Pages 902 0 R>> endobj\n902 0 obj <</Type/Pages/Kids[903 0 R]>> \
                           endobj\n903 0 obj <</Type/Page>> endobj\n";
    const TOP: &str =
        "2 0 obj <</Type/Pages/Kids[903 0 R]>> endobj\n903 0 obj <</Type/Page>> endobj\n";
    let hidden = |what, object, was, now, besides| Hidden {
        what,
        object,
        was,
        now,
        besides,
    };
    for Hidden {
        what,
        object,
        was,
        now,
        besides,
    } in [
        hidden("a bracket in a comment", 1, "3 0 R ", "3 0 R %]\n", ""),
        hidden("kids in a comment", 1, "<<", "<< %/Kids[3 0 R]\n", ""),
        hidden("kids in a string", 1, "<<", "<</A(/Kids[3 0 R])", ""),
        hidden("a top in a string", 0, "<<", "<</A(/Pages 3 0 R)", ""),
        hidden(
            "a page in a string",
            1,
            "<< /Type /Pages",
            "<</A(/Type/Page)/Type%\n/Pages",
            "",
        ),
        hidden(
            "a comment in a type",
            0,
            "/Type /Catalog",
            "/Type%\n/Catalog",
            CATALOG,
        ),
        hidden(
            "a string in a string",
            1,
            "<<",
            "<</A(\\)(/Kids[3 0 R]))",
            "",
        ),
        hidden("an end in a string", 1, "<<", "<</A(endobj)", TOP),
        hidden(
            "a zero in a type",
            0,
            "/Type /Catalog",
            "/Type\0/Catalog",
            CATALOG,
        ),
        hidden("a long generation", 1, "3 0 R", "3 000000 R", ""),
        hidden("a top's long generation", 0, "2 0 R", "2 000000 R", CATALOG),
        hidden("a branch without a type", 1, "/Type /Pages ", "", TOP),
        hidden(
            "a catalog without a type",
            0,
            "/Type /Catalog ",
            "",
            CATALOG,
        ),
    ] {
        let file = |pages| {
            let mut objects = objects(pages);
            assert!(objects[object].contains(was), "{what}");
            objects[object] = objects[object].replacen(was, now, 1);
            [&plain(&objects)[..], besides.as_bytes()].concat()
        };
        assert_eq!(left(&file(30)), None, "{what}");
        assert_eq!(left(&file(31)), Some(LeftOut::Long), "{what}");
    }
    let mut objects = objects(31);
    objects[1] = objects[1].replacen("<<", "<</A(8 0 obj)", 1);
    let split = [&plain(&objects)[..], TOP.as_bytes()].concat();
    assert_eq!(left(&split), Some(LeftOut::Long), "an object in a string");
}

/// Breaks: believe the number that a PDF says of itself; count a page once that its tree names again and again; go round in
/// a branch that holds itself; or read a PDF of which one state can be told and another one can't.
#[test]
fn a_pdf_whose_pages_cannot_be_told_is_left_out() {
    let catalog = "<</Type/Catalog/Pages 2 0 R>>";
    let page = "<</Type/Page>>";
    let again = format!("<</Type/Pages/Count 1/Kids[{}]>>", "3 0 R ".repeat(31));
    for objects in [
        vec![catalog, &again, page],
        vec![catalog, "<</Type/Pages/Count 1/Kids[2 0 R 3 0 R]>>", page],
        vec![catalog, "<</Type/Pages/Count 1/Kids[2 0 R 2 0 R]>>"],
        vec![catalog, "<</Type/Pages/Count 1/Kids[3 0 R 4 0 R]>>", page],
        vec![
            catalog,
            "<</Type/Pages/Count 1/Kids 3 0 R>>",
            "[4 0 R]",
            page,
        ],
        vec![catalog, "<</Type/Pages/Count 0/Kids[]>>"],
        vec![page],
        vec![],
    ] {
        let objects: Vec<String> = objects.into_iter().map(str::to_owned).collect();
        assert_eq!(left(&plain(&objects)), Some(LeftOut::Long), "{objects:?}");
    }
    let one = plain(&objects(1));
    for more in [
        "2 0 obj <</Type/Pages/Kids[77 0 R]>> endobj",
        "2 0 obj <</Type/Pages/Kids 77 0 R>> endobj",
        "2 0 obj <</Type/Pages/Kids[3 0 R +3 0 R]>> endobj",
        "9 0 obj <</Type/Catalog/Pages 99999999999 0 R>> endobj",
        "9 0 obj <</Type/Catalog/Pages +2 0 R>> endobj",
        "9 0 obj <</Type/Catalog/Pages 77 0 R>> endobj",
        "9 0 obj <</Type/ObjStm/N 1/First 4/Filter/LZWDecode>>stream\nabc\nendstream endobj",
        "9 0 obj <</Type/ObjStm/N 1/Filter/FlateDecode>>stream\nabc\nendstream endobj",
    ] {
        let both = [&one[..], more.as_bytes()].concat();
        assert_eq!(left(&both), Some(LeftOut::Long), "{more}");
    }
}

/// Break: count the pages of a PDF twice that was changed, as it keeps what stood there before.
#[test]
fn a_changed_pdf_has_the_pages_of_one_state() {
    let once = plain(&objects(20));
    assert_eq!(left(&[&once[..], &once].concat()), None);
}
