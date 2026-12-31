//! What a PDF costs is counted before a model reads it.

use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    RunError,
    System,
};
use co_reader::{
    Answerer,
    FileBytes,
    FileContent,
    GivenFile,
    LeftOut,
    Payer,
};
use co_usage::Prices;
use serde::Deserialize;

const KEY: &str = "sk-ant-made-up";

/// A curl to which the API answers for the PDF that ends with the number `n` by the `n`th of `answers`: its exit code and its body.
struct Api {
    answers: Vec<(i32, &'static str)>,
    /// The model of each request, and what kinds of blocks it held.
    asked: Mutex<Vec<(String, Vec<String>)>>,
}

/// A request to count.
#[derive(Deserialize)]
struct Asked {
    model: String,
    messages: Vec<Said>,
}

#[derive(Deserialize)]
struct Said {
    content: Vec<Block>,
}

#[derive(Deserialize)]
struct Block {
    r#type: String,
    source: Source,
}

#[derive(Deserialize)]
struct Source {
    data: FileBytes,
}

/// What became of some files, and what was asked of them.
struct Weighed {
    /// Why each is left out; none for one that is read.
    left: Vec<Option<LeftOut>>,
    asked: Vec<(String, Vec<String>)>,
}

impl CommandRunner for Api {
    fn run(&self, command: &Command<'_>) -> Result<Done, RunError> {
        assert_eq!(command.argv(), ["the-curl", "-q", "--config", "-"]);
        // `cat` in curl's place gives back what that would read.
        let cat = command.clone().with_argv(["/bin/cat".to_owned()]);
        let shown = System::default().run(&cat)?;
        let config = String::from_utf8(shown.stdout).expect("a text");
        assert!(config.contains("https://api.anthropic.com/v1/messages/count_tokens"));
        assert!(config.contains(&format!("x-api-key: {KEY}")));
        let body = config
            .lines()
            .find_map(|line| line.strip_prefix("data-binary = \"@")?.strip_suffix('"'))
            .expect("a body");
        let body = fs::read(body).expect("the body's file");
        let Asked { model, messages } = serde_json::from_slice(&body).expect("a request");
        let blocks: Vec<Block> =
            messages.into_iter().flat_map(|said| said.content).collect();
        let last = blocks[0].source.data.as_ref().last().expect("a number");
        let (code, said) = self.answers[usize::from(last - b'0')];
        let blocks = blocks.into_iter().map(|block| block.r#type).collect();
        self.asked.lock().expect("the list").push((model, blocks));
        Ok(Done {
            program: "curl".to_owned(),
            code: Some(code),
            signal: None,
            stdout: said.as_bytes().to_vec(),
            stderr: Vec::new(),
        })
    }
}

/// What is left of a PDF for each of `answers`, beside a log, where an answer may cost half a dollar; and the requests.
fn weighed(answers: &[(i32, &'static str)]) -> Weighed {
    let home = tempfile::tempdir().expect("a folder");
    let api = Arc::new(Api {
        answers: answers.to_vec(),
        asked: Mutex::default(),
    });
    let answerer = Answerer {
        runner: Arc::<Api>::clone(&api),
        program: PathBuf::from("claude"),
        model: "claude-opus-5-6[1m]".to_owned(),
        payer: Payer::Key {
            key: KEY.parse().expect("a key"),
            home: home.path().to_owned(),
            curl: PathBuf::from("the-curl"),
        },
        folder: home.path().to_owned(),
        env: Env::default(),
    };
    let given = |bytes: &[u8]| GivenFile {
        number: 1,
        name: "a".to_owned().into(),
        earlier: false,
        in_mail: false,
        content: FileContent::Read(bytes.to_vec().into()),
    };
    let mut files = vec![given(b"a log")];
    files.extend((0..answers.len()).map(|n| given(format!("%PDF-1.7 {n}").as_bytes())));
    answerer.weigh(&mut files, 0.5, &Prices::default());
    let left = files.into_iter().map(|file| match file.content {
        FileContent::Read(_) => None,
        FileContent::Left(why) => Some(why),
    });
    let asked = api.asked.lock().expect("the list").clone();
    Weighed {
        left: left.collect(),
        asked,
    }
}

/// Breaks: read a PDF by its pages alone, whatever they hold; give each PDF of a message the whole sum; let one that is left out
/// take of it; read one that nobody could count; or name the model by its window, which the API doesn't know.
#[test]
fn a_pdf_that_costs_too_much_is_left_out_before_a_model_reads_it() {
    let (light, heavy) = (r#"{"input_tokens":47700}"#, r#"{"input_tokens":459635}"#);
    let (none, too_much) = (None, Some(LeftOut::Heavy));
    let Weighed { left, asked } = weighed(&[(0, light)]);
    assert_eq!(left, [none, none]);
    let one = ("claude-opus-5-6".to_owned(), vec!["document".to_owned()]);
    assert_eq!(asked, [one]);
    assert_eq!(
        weighed(&[(0, heavy), (0, light)]).left,
        [none, too_much, none]
    );
    assert_eq!(
        weighed(&[(0, light), (0, light)]).left,
        [none, none, too_much]
    );
    for refused in [(22, ""), (0, "{}"), (0, "")] {
        let left = weighed(&[refused]).left;
        assert_eq!(left, [none, Some(LeftOut::Uncounted)], "{refused:?}");
    }
}
