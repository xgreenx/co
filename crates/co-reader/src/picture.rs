//! How large a picture is once it is unpacked, as its first bytes say.

use co_core::attached::FileKind;

/// A picture's width and height, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Dimensions {
    width: u32,
    height: u32,
}

impl Dimensions {
    /// The most pixels on one side of a picture that a session is given.
    const SIDE: u32 = 8_000;
    /// The most pixels of one.
    const PIXELS: u64 = 40_000_000;

    /// Those of the picture `bytes`, a file of `kind`; none where its head does not say them.
    pub(crate) fn of(kind: FileKind, bytes: &[u8]) -> Option<Dimensions> {
        match kind {
            FileKind::Png => Dimensions::png(bytes),
            FileKind::Jpeg => Dimensions::jpeg(bytes),
            FileKind::Webp => Dimensions::webp(bytes),
            FileKind::Gif => Dimensions::gif(bytes),
            FileKind::Pdf | FileKind::Text | FileKind::Other => None,
        }
    }

    /// Whether a session may be given such a picture: a small file can unpack to gigabytes.
    pub(crate) fn fit(self) -> bool {
        self.width.max(self.height) <= Dimensions::SIDE
            && u64::from(self.width) * u64::from(self.height) <= Dimensions::PIXELS
    }

    fn png(bytes: &[u8]) -> Option<Dimensions> {
        let head: &[u8; 8] = bytes.get(16..)?.first_chunk()?;
        let [a, b, c, d, e, f, g, h] = *head;
        Some(Dimensions {
            width: u32::from_be_bytes([a, b, c, d]),
            height: u32::from_be_bytes([e, f, g, h]),
        })
    }

    fn gif(bytes: &[u8]) -> Option<Dimensions> {
        let [a, b, c, d] = *bytes.get(6..)?.first_chunk()?;
        Some(Dimensions {
            width: u16::from_le_bytes([a, b]).into(),
            height: u16::from_le_bytes([c, d]).into(),
        })
    }

    /// Those in the first frame's header, behind as many segments as stand before it.
    fn jpeg(bytes: &[u8]) -> Option<Dimensions> {
        let mut rest = bytes.get(2..)?;
        loop {
            let [0xff, marker, after @ ..] = rest else {
                return None;
            };
            match marker {
                // A marker may have more than one such byte before it.
                0xff => rest = rest.get(1..)?,
                0x01 | 0xd0..=0xd8 => rest = after,
                0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                    let [a, b, c, d] = *after.get(3..)?.first_chunk()?;
                    return Some(Dimensions {
                        width: u16::from_be_bytes([c, d]).into(),
                        height: u16::from_be_bytes([a, b]).into(),
                    });
                }
                _ => {
                    let length = u16::from_be_bytes(*after.first_chunk()?);
                    rest = after.get(usize::from(length)..)?;
                }
            }
        }
    }

    fn webp(bytes: &[u8]) -> Option<Dimensions> {
        let data = bytes.get(20..)?;
        match bytes.get(12..16)? {
            b"VP8 " => {
                let [a, b, c, d] = *data.get(6..)?.first_chunk()?;
                // The two highest bits of each say how it is scaled.
                let side =
                    |low, high| u32::from(u16::from_le_bytes([low, high]) & 0x3fff);
                Some(Dimensions {
                    width: side(a, b),
                    height: side(c, d),
                })
            }
            b"VP8L" => {
                let sides = u32::from_le_bytes(*data.get(1..)?.first_chunk()?);
                Some(Dimensions {
                    width: (sides & 0x3fff) + 1,
                    height: (sides >> 14 & 0x3fff) + 1,
                })
            }
            b"VP8X" => {
                let [a, b, c, d, e, f] = *data.get(4..)?.first_chunk()?;
                Some(Dimensions {
                    width: u32::from_le_bytes([a, b, c, 0]) + 1,
                    height: u32::from_le_bytes([d, e, f, 0]) + 1,
                })
            }
            _ => None,
        }
    }
}
