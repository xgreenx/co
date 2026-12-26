//! The vectors of texts, by the model that the daemon keeps loaded: loading it takes longer than all else a search does.

use std::time::Duration;

use co_core::daemon::{Daemon, Route, Serves, ask};
use co_memory::search::WIDTH;
use co_memory::{Encodes, KeptEncoder, SearchError};

/// How long a command waits for the daemon before it loads the model itself.
const LENT: Duration = Duration::from_secs(2);

/// `notes.vectors`: the vector of each text.
pub struct VectorsRoute;

impl Route for VectorsRoute {
    const NAME: &'static str = "notes.vectors";
    type Ask = Vec<String>;
    /// As [`Encodes::encode`] lays them.
    type Answer = Vec<f32>;
    const WRITES: bool = false;
}

/// Answers [`VectorsRoute`] by the model it keeps.
pub struct Lends<E>(pub E);

impl<E: Encodes + Send + Sync> Serves for Lends<E> {
    type Route = VectorsRoute;
    type Error = SearchError;

    fn serve(&self, texts: Vec<String>) -> Result<Vec<f32>, SearchError> {
        self.0.encode(&texts.iter().map(String::as_str).collect::<Vec<_>>())
    }
}

/// The daemon's model, and one of its own for where the daemon gives no vectors.
pub struct Lent<'d, E = KeptEncoder> {
    /// The daemon.
    pub daemon: &'d dyn Daemon,
    /// The other.
    pub own: E,
}

impl<E: Encodes> Encodes for Lent<'_, E> {
    fn encode(&self, texts: &[&str]) -> Result<Vec<f32>, SearchError> {
        let asked = texts.iter().map(|&text| text.to_owned()).collect();
        match ask::<VectorsRoute>(self.daemon, &asked, LENT) {
            Ok(vectors) if vectors.len() == texts.len() * WIDTH => return Ok(vectors),
            Ok(vectors) => tracing::warn!(
                numbers = vectors.len(),
                "co: the daemon's vectors are of another length"
            ),
            Err(error) => tracing::debug!(%error, "co: the daemon gives no vectors, so the command loads the model"),
        }
        self.own.encode(texts)
    }
}
