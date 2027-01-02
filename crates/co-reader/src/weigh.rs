//! What a PDF costs a model that reads it: its pages may hold any amount of text, so Claude's API counts its tokens before a
//! session is given it. The count is free.

use std::{
    panic,
    path::PathBuf,
    thread,
    time::Duration,
};

use co_command::count::{
    CountCall,
    Uncounted,
};
use co_core::attached::FileKind;
use co_usage::prices::{
    Most,
    Prices,
};
use serde::Serialize;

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

/// How long one try may take.
const WITHIN: Duration = Duration::from_secs(30);
/// The part of an answer's dollars that the PDFs of its message may cost: the session looks at its own limit only once it
/// has read them, and the answer has to be paid besides.
const SHARE: f64 = 0.6;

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
        CountCall::signed(&key.header(), curl, WITHIN)
            .twice()
            .count(&request, &self.folder, &*self.runner)
    }
}
