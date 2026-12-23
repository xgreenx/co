//! An answer as JSON, and packed for a browser that takes it so.

use std::io::Write as _;
use std::sync::OnceLock;

use flate2::Compression;
use flate2::write::GzEncoder;

/// The JSON of one answer. Every page that gets it shares its packed form, made when the first asks for it.
pub(crate) struct Text {
    json: String,
    packed: OnceLock<Option<Vec<u8>>>,
}

impl From<String> for Text {
    fn from(json: String) -> Text {
        Text {
            json,
            packed: OnceLock::new(),
        }
    }
}

impl Text {
    pub(crate) fn json(&self) -> &str {
        &self.json
    }

    /// The JSON in gzip, or none where packing failed.
    pub(crate) fn gzip(&self) -> Option<&[u8]> {
        let pack = || {
            let mut packer = GzEncoder::new(Vec::new(), Compression::default());
            packer.write_all(self.json.as_bytes()).ok()?;
            packer.finish().ok()
        };
        self.packed.get_or_init(pack).as_deref()
    }
}
