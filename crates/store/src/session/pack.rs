//! The file beside a session that holds its long texts.
//!
//! Each text is cut into pieces that are compressed one by one, so that a slice of a very
//! long one can be read alone. An entry is: `BIG1`, the length of the text, the number of
//! pieces, the compressed length of each, and the pieces.

use std::{fs::File, io, ops::Range};

use crate::fsio;

/// A text longer than this leaves its line.
pub(crate) const LONG: usize = 8 * 1024;
/// What stays in the line.
pub(crate) const PREVIEW: usize = 1024;
const PIECE: usize = 256 * 1024;
const MAGIC: &[u8; 4] = b"BIG1";
const HEAD: usize = 16;

pub(crate) fn encode(text: &[u8]) -> io::Result<Vec<u8>> {
    let mut compressor = zstd::bulk::Compressor::new(1)?;
    compressor.include_checksum(true)?;
    let pieces =
        text.chunks(PIECE).map(|piece| compressor.compress(piece)).collect::<io::Result<Vec<_>>>()?;
    let mut out = Vec::with_capacity(HEAD + pieces.iter().map(|p| p.len() + 4).sum::<usize>());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(text.len() as u64).to_le_bytes());
    out.extend_from_slice(&length(pieces.len())?.to_le_bytes());
    for piece in &pieces {
        out.extend_from_slice(&length(piece.len())?.to_le_bytes());
    }
    pieces.iter().for_each(|piece| out.extend_from_slice(piece));
    Ok(out)
}

fn length(n: usize) -> io::Result<u32> {
    u32::try_from(n).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "text is too long"))
}

/// Read a slice of the text of `bytes` bytes that is at `offset`.
pub(crate) fn read(file: &File, offset: u64, bytes: u64, slice: Range<u64>) -> io::Result<Vec<u8>> {
    let broken = || io::Error::new(io::ErrorKind::InvalidData, "the long text is damaged");
    let slice = slice.start.min(bytes)..slice.end.min(bytes);
    if slice.is_empty() {
        return Ok(Vec::new());
    }
    let mut head = [0; HEAD];
    fsio::read_at(file, &mut head, offset)?;
    let number = |range: Range<usize>| head[range].iter().rev().fold(0u64, |n, b| n << 8 | u64::from(*b));
    let count = usize::try_from(number(12..16)).map_err(|_| broken())?;
    if &head[..4] != MAGIC || number(4..12) != bytes || count as u64 != bytes.div_ceil(PIECE as u64) {
        return Err(broken());
    }
    let mut lengths = vec![0; count * 4];
    fsio::read_at(file, &mut lengths, offset + HEAD as u64)?;
    let lengths: Vec<u64> =
        lengths.as_chunks::<4>().0.iter().map(|b| u64::from(u32::from_le_bytes(*b))).collect();

    let first = (slice.start / PIECE as u64) as usize;
    let last = ((slice.end - 1) / PIECE as u64) as usize;
    let mut at = offset + (HEAD + count * 4) as u64 + lengths[..first].iter().sum::<u64>();
    let mut out = Vec::new();
    let mut decompressor = zstd::bulk::Decompressor::new()?;
    for &stored in &lengths[first..=last] {
        // A piece never grows by more than a little, so a larger one is damage.
        if stored > 2 * PIECE as u64 {
            return Err(broken());
        }
        let mut piece = vec![0; stored as usize];
        fsio::read_at(file, &mut piece, at)?;
        out.extend_from_slice(&decompressor.decompress(&piece, PIECE).map_err(|_| broken())?);
        at += stored;
    }
    let skip = (slice.start - first as u64 * PIECE as u64) as usize;
    let end = skip + (slice.end - slice.start) as usize;
    if out.len() < end {
        return Err(broken());
    }
    out.truncate(end);
    out.drain(..skip);
    Ok(out)
}

/// The longest beginning of `text` of at most `bytes` bytes that ends between characters.
pub(crate) fn beginning(text: &str, bytes: usize) -> &str {
    let mut end = bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn any_slice_comes_back_and_damage_is_noticed() {
        let text: Vec<u8> = (0..PIECE * 3 + 77).map(|i| (i * i % 251) as u8).collect();
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(b"before").unwrap();
        file.write_all(&encode(&text).unwrap()).unwrap();
        let len = text.len() as u64;
        let piece = PIECE as u64;
        for slice in
            [0..0, 0..1, 0..len, piece - 1..piece + 1, piece..2 * piece, len - 5..len + 99, len + 1..len + 2]
        {
            let want = &text[slice.start.min(len) as usize..slice.end.min(len) as usize];
            assert_eq!(read(&file, 6, len, slice.clone()).unwrap(), want, "{slice:?}");
        }
        assert!(read(&file, 5, len, 0..9).is_err());
        assert!(read(&file, 6, len + 1, 0..9).is_err());
        let end = file.metadata().unwrap().len();
        fsio::write_at(&file, b"????", end - 40).unwrap();
        assert!(read(&file, 6, len, len - 5..len).is_err());
        assert!(read(&file, 6, len, 0..9).is_ok(), "the other pieces are fine");
    }
}
