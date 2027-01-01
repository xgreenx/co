//! What a PDF costs a model that reads it: its pages may hold any amount of text, so Claude's API counts its tokens before a
//! session is given it. The count is free.

use std::{
    collections::BTreeMap,
    io::{
        self,
        Write as _,
    },
    panic,
    path::PathBuf,
    thread,
    time::Duration,
};

use co_command::curl::CurlCall;
use co_core::{
    Env,
    RunError,
    attached::FileKind,
};
use co_usage::prices::{
    Most,
    Prices,
};
use serde::{
    Deserialize,
    Serialize,
};
use tempfile::NamedTempFile;
use thiserror::Error;

use crate::{
    asks::Answerer,
    files::{
        FileContent,
        GivenFile,
        LeftOut,
    },
    session::{
        ApiKey,
        Block,
        Payer,
        Said,
    },
};

/// Where the tokens of a request are counted.
const COUNT: &str = "https://api.anthropic.com/v1/messages/count_tokens";
/// The version of the API that this reads.
const VERSION: &str = "anthropic-version: 2023-06-01";
/// How long one try may take.
const WITHIN: Duration = Duration::from_secs(30);
/// The most bytes of a count.
const LONGEST: u64 = 64 * 1024;
/// The part of an answer's dollars that the PDFs of its message may cost: the session looks at its own limit only once it
/// has read them, and the answer has to be paid besides.
const SHARE: f64 = 0.6;

/// Why the tokens of a file are not known. It quotes nothing of the file.
#[derive(Debug, Error)]
enum Uncounted {
    #[error("the file did not write: {0}")]
    Disk(#[from] io::Error),
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Run(#[from] RunError),
    /// The API was not reached, or refused.
    #[error("{0}")]
    Refused(String),
}

/// What the API counted.
#[derive(Deserialize)]
struct Counted {
    input_tokens: u64,
}

impl Answerer {
    /// Leaves out each PDF of `files` that costs more to read, at `prices`, than those before it left of its part of
    /// `dollars`, and each whose tokens nobody could count. It counts with the key that pays: a caller who pays by their own
    /// sign-in has none, and gives files of their own.
    pub fn weigh(&self, files: &mut [GivenFile], dollars: f64, prices: &Prices) {
        let Payer::Key { key, curl, .. } = &self.payer else {
            return;
        };
        let mut pdfs: Vec<&mut GivenFile> = files
            .iter_mut()
            .filter(|file| file.kind() == Some(FileKind::Pdf))
            .collect();
        let costs: Vec<Option<f64>> = thread::scope(|scope| {
            let counting: Vec<_> = pdfs
                .iter()
                .map(|file| scope.spawn(|| self.cost(file, (key, curl), prices)))
                .collect();
            let counted = counting.into_iter().map(|one| {
                one.join()
                    .unwrap_or_else(|panicked| panic::resume_unwind(panicked))
            });
            counted.collect()
        });
        let mut left = dollars * SHARE;
        for (file, cost) in pdfs.iter_mut().zip(costs) {
            let why = match cost {
                Some(cost) if cost <= left => {
                    left -= cost;
                    continue;
                }
                Some(_) => LeftOut::Heavy,
                None => LeftOut::Uncounted,
            };
            file.content = FileContent::Left(why);
        }
    }

    /// What `file` costs a session that reads it once; none where that can't be told.
    fn cost(
        &self,
        file: &GivenFile,
        by: (&ApiKey, &PathBuf),
        prices: &Prices,
    ) -> Option<f64> {
        let number = file.number;
        let input = self
            .count(file, by)
            .inspect_err(|error| {
                tracing::warn!(file = number, %error, "co answerer: a file's tokens are not counted");
            })
            .ok()?;
        let most = prices.most(&self.model, Most { input, output: 0 });
        let cost = most
            .inspect_err(
                |error| tracing::warn!(%error, "co answerer: a file has no price"),
            )
            .ok()?;
        tracing::info!(
            file = number,
            tokens = input,
            usd = cost,
            "co answerer: counted"
        );
        // A model without a cost takes any.
        Some(cost.unwrap_or(0.0))
    }

    /// How many tokens the model reads of `file`, by the API.
    fn count(
        &self,
        file: &GivenFile,
        (key, curl): (&ApiKey, &PathBuf),
    ) -> Result<u64, Uncounted> {
        #[derive(Serialize)]
        struct Request<'r> {
            model: &'r str,
            messages: [Said<'r>; 1],
        }
        let blocks = file
            .block(0)
            .into_iter()
            .collect::<Result<Vec<Block<'_>>, _>>()?;
        let request = Request {
            model: Prices::name(&self.model),
            messages: [Said::by_user(&blocks)],
        };
        // curl reads the file's bytes from here; they go with `body`.
        let mut body = NamedTempFile::new_in(&self.folder)?;
        serde_json::to_writer(&mut body, &request)?;
        body.flush()?;
        let command = CurlCall::to(COUNT, WITHIN)
            .by(curl)
            .flag("fail")
            .text("proto", "=https")
            .text("header", &key.header())
            .text("header", VERSION)
            .text("header", "content-type: application/json")
            .text("data-binary", &format!("@{}", body.path().display()))
            .number("max-filesize", LONGEST)
            .number("retry", 1)
            // Time for the second try.
            .command(WITHIN.saturating_add(Duration::from_secs(5)))
            .cwd(&self.folder)
            .env(Env(BTreeMap::new()));
        let done = self.runner.run(&command)?;
        if !done.succeeded() {
            let said = String::from_utf8_lossy(&done.stderr).trim().to_owned();
            return Err(Uncounted::Refused(said));
        }
        let Counted { input_tokens } = serde_json::from_slice(&done.stdout)?;
        Ok(input_tokens)
    }
}
