//! The bytes of an answer, and packed for a browser that takes them so.

use std::io::Write as _;
use std::sync::OnceLock;

use flate2::Compression;
use flate2::write::GzEncoder;

/// The bytes of one answer. All who get it share its packed form, made when the first asks for it.
#[derive(Debug)]
pub(crate) struct Body {
    plain: Vec<u8>,
    packed: OnceLock<Option<Vec<u8>>>,
}

impl From<Vec<u8>> for Body {
    fn from(plain: Vec<u8>) -> Body {
        Body {
            plain,
            packed: OnceLock::new(),
        }
    }
}

impl Body {
    pub(crate) fn plain(&self) -> &[u8] {
        &self.plain
    }

    /// The bytes in gzip, or none where packing failed.
    pub(crate) fn gzip(&self) -> Option<&[u8]> {
        let pack = || {
            let mut packer = GzEncoder::new(Vec::new(), Compression::default());
            packer.write_all(&self.plain).ok()?;
            packer.finish().ok()
        };
        self.packed.get_or_init(pack).as_deref()
    }
}
