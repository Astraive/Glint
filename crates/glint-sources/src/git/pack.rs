//! Reading a pack: the one file in which a Git server sends its objects.
//!
//! Everything in it is untrusted. Every size is checked against a limit before
//! memory is taken for it, and an object is known only by the ID that is
//! computed from what was really unpacked.

use std::collections::HashMap;

use flate2::{Decompress, FlushDecompress, Status};

use super::cache::Store;
use super::{Kind, Oid, protocol};
use crate::SourceError;

const MIB: u64 = 1024 * 1024;
/// Largest object that is unpacked. More than a package's file may have.
pub(super) const MAX_OBJECT_BYTES: u64 = 128 * MIB;
/// Limit on everything unpacked from one pack, and on what is read again as the
/// base of a delta: many small deltas to one large object are work too.
const MAX_UNPACKED_BYTES: u64 = 1024 * MIB;
/// Limit on the objects of one pack.
const MAX_OBJECTS: u32 = 200_000;
/// How much memory is taken at a time while unpacking.
const CHUNK_BYTES: u64 = MIB;

/// Put every object of `pack` into `store`.
pub(super) fn unpack(pack: &[u8], store: &Store) -> Result<(), SourceError> {
    unpack_within(pack, store, MAX_UNPACKED_BYTES)
}

/// The same, with `left` bytes for everything that is unpacked.
fn unpack_within(pack: &[u8], store: &Store, mut left: u64) -> Result<(), SourceError> {
    let damaged = || protocol("the pack from the server is damaged");
    let mut input = Input { bytes: pack, at: 0 };
    let version = input
        .take(8)
        .and_then(|head| head.strip_prefix(b"PACK"))
        .ok_or_else(damaged)?;
    if version != [0, 0, 0, 2] {
        return Err(protocol("the server sent a pack of an unknown version"));
    }
    let count = input.take(4).ok_or_else(damaged)?;
    let count = u32::from_be_bytes(count.try_into().expect("four bytes"));
    if count > MAX_OBJECTS {
        return Err(too_much());
    }
    let mut at_offset: HashMap<usize, Oid> = HashMap::new();
    for _ in 0..count {
        let start = input.at;
        let (kind, size) = input.entry_header().ok_or_else(damaged)?;
        let base = match kind {
            // A delta to the object that started that many bytes before.
            6 => {
                let distance = input.offset().ok_or_else(damaged)?;
                let base = start
                    .checked_sub(distance)
                    .and_then(|start| at_offset.get(&start));
                Some(*base.ok_or_else(damaged)?)
            }
            // A delta to an object by its ID.
            7 => {
                let id = input.take(20).ok_or_else(damaged)?;
                Some(Oid(id.try_into().expect("twenty bytes")))
            }
            _ => None,
        };
        let content = input.inflate(size, &mut left)?.ok_or_else(damaged)?;
        let id = match base {
            Some(base) => {
                // Packs are asked for whole, and a base comes before its deltas.
                let (kind, base) = store.read(base).ok_or_else(damaged)?;
                account(base.len() as u64, &mut left)?;
                let content = apply(&base, &content, &mut left)?.ok_or_else(damaged)?;
                store.write(kind, &content)?
            }
            None => {
                let kind = match kind {
                    1 => Kind::Commit,
                    2 => Kind::Tree,
                    3 => Kind::Blob,
                    4 => Kind::Tag,
                    _ => return Err(damaged()),
                };
                store.write(kind, &content)?
            }
        };
        at_offset.insert(start, id);
    }
    Ok(())
}

fn too_much() -> SourceError {
    protocol("the repository is larger than Glint downloads")
}

/// Take `size` more unpacked bytes from what is `left`.
fn account(size: u64, left: &mut u64) -> Result<(), SourceError> {
    if size > MAX_OBJECT_BYTES {
        return Err(too_much());
    }
    *left = left.checked_sub(size).ok_or_else(too_much)?;
    Ok(())
}

struct Input<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Input<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let found = self.bytes.get(self.at..self.at.checked_add(count)?)?;
        self.at += count;
        Some(found)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|bytes| bytes[0])
    }

    /// The type of the next object and its unpacked size: three bits of type
    /// and four of size, then seven more of size in each byte.
    fn entry_header(&mut self) -> Option<(u8, u64)> {
        let first = self.byte()?;
        let mut size = u64::from(first & 15);
        let mut shift = 4;
        let mut more = first & 0x80 != 0;
        while more {
            let next = self.byte()?;
            size |= shifted(next & 0x7f, shift)?;
            shift += 7;
            more = next & 0x80 != 0;
        }
        Some(((first >> 4) & 7, size))
    }

    /// How far before a delta its base starts.
    fn offset(&mut self) -> Option<usize> {
        let mut next = self.byte()?;
        let mut distance = usize::from(next & 0x7f);
        while next & 0x80 != 0 {
            next = self.byte()?;
            distance = distance
                .checked_add(1)?
                .checked_mul(128)?
                .checked_add(usize::from(next & 0x7f))?;
        }
        Some(distance)
    }

    /// The next zlib stream, which must hold exactly `size` bytes.
    fn inflate(&mut self, size: u64, left: &mut u64) -> Result<Option<Vec<u8>>, SourceError> {
        account(size, left)?;
        let mut stream = Decompress::new(true);
        let mut content = Vec::new();
        loop {
            // Room for one byte more, to see that the stream ends there. It
            // grows with what is really there, not with what `size` says.
            let room = (size + 1).saturating_sub(content.len() as u64);
            content.reserve(usize::try_from(room.min(CHUNK_BYTES)).expect("a small number"));
            let before = (stream.total_in(), stream.total_out());
            let rest = &self.bytes[self.at..];
            let status = stream.decompress_vec(rest, &mut content, FlushDecompress::None);
            let used = usize::try_from(stream.total_in() - before.0).expect("part of a slice");
            self.at += used;
            let stuck = before == (stream.total_in(), stream.total_out());
            match status {
                Ok(Status::StreamEnd) => {
                    return Ok((content.len() as u64 == size).then_some(content));
                }
                Ok(_) if !stuck && content.len() as u64 <= size => {}
                _ => return Ok(None),
            }
        }
    }
}

fn shifted(bits: u8, shift: u32) -> Option<u64> {
    let value = u64::from(bits).checked_shl(shift)?;
    (value >> shift == u64::from(bits)).then_some(value)
}

/// `base` changed by `delta`: two sizes, then pieces to copy from `base` and
/// pieces that are given.
fn apply(base: &[u8], delta: &[u8], left: &mut u64) -> Result<Option<Vec<u8>>, SourceError> {
    let mut input = Input {
        bytes: delta,
        at: 0,
    };
    let sizes = (input.length(), input.length());
    let (Some(from), Some(to)) = sizes else {
        return Ok(None);
    };
    if from != base.len() as u64 {
        return Ok(None);
    }
    account(to, left)?;
    Ok(input.pieces(base, to))
}

impl Input<'_> {
    fn length(&mut self) -> Option<u64> {
        let mut size = 0;
        let mut shift = 0;
        loop {
            let next = self.byte()?;
            size |= shifted(next & 0x7f, shift)?;
            shift += 7;
            if next & 0x80 == 0 {
                return Some(size);
            }
        }
    }

    fn pieces(&mut self, base: &[u8], size: u64) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        while self.at < self.bytes.len() {
            let command = self.byte()?;
            let piece = if command & 0x80 != 0 {
                // Bits 0 to 3 say which bytes of the offset follow, 4 to 6
                // which of the size.
                let mut number = |bits: std::ops::Range<u8>| {
                    let mut value = 0_usize;
                    for (index, bit) in bits.enumerate() {
                        if command & (1 << bit) != 0 {
                            value |= usize::from(self.byte()?) << (8 * index);
                        }
                    }
                    Some(value)
                };
                let start = number(0..4)?;
                let count = match number(4..7)? {
                    0 => 0x10000,
                    count => count,
                };
                base.get(start..start.checked_add(count)?)?
            } else if command != 0 {
                self.take(usize::from(command))?
            } else {
                return None;
            };
            if (out.len() + piece.len()) as u64 > size {
                return None;
            }
            out.extend_from_slice(piece);
        }
        (out.len() as u64 == size).then_some(out)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::ZlibEncoder;

    use super::{MAX_OBJECT_BYTES, apply, unpack, unpack_within};
    use crate::git::cache::Cache;
    use crate::git::{Kind, Oid};

    fn packed(content: &[u8]) -> Vec<u8> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(content).unwrap();
        encoder.finish().unwrap()
    }

    fn pack(count: u8, entries: &[&[u8]]) -> Vec<u8> {
        let mut pack = b"PACK\0\0\0\x02\0\0\0".to_vec();
        pack.push(count);
        pack.extend(entries.concat());
        pack
    }

    #[test]
    fn a_delta_copies_and_inserts() {
        let base = b"The quick brown fox";
        // 19 bytes become 13: copy 4 at 0, insert "slow ", copy 4 at 15.
        let delta = b"\x13\x0d\x90\x04\x05slow \x91\x0f\x04";
        let mut left = 100;
        let made = apply(base, delta, &mut left).unwrap();
        assert_eq!(made.as_deref(), Some(&b"The slow  fox"[..]));
        assert_eq!(left, 87);

        for bad in [
            &b""[..],
            b"\x13",
            b"\x12\x0d\x90\x04",                                 // another base
            b"\x13\x0d\x90\x04",                                 // too short
            b"\x13\x03\x90\x04",                                 // too long
            b"\x13\x04\x91\x10\x04",                             // beyond the base
            b"\x13\x04\x05slo",                                  // cut off
            b"\x13\x04\x00",                                     // reserved command
            b"\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\x01", // no such size
        ] {
            assert_eq!(apply(base, bad, &mut 1000).unwrap(), None, "{bad:x?}");
        }
    }

    #[test]
    fn a_pack_is_taken_apart_and_a_damaged_one_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = Cache::new(dir.path().into())
            .open("https://a.example/r.git")
            .unwrap();
        let hello = [&[0x36][..], &packed(b"hello\n")].concat();
        let delta = b"\x06\x06\x90\x05\x01!";
        let distance = u8::try_from(hello.len()).unwrap();
        // A blob, and a delta to it by offset.
        let good = pack(2, &[&hello, &[0x66, distance], &packed(delta)]);
        unpack(&good, &store).unwrap();
        let id = Oid::parse("ce013625030ba8dba906f756967f9e9ca394464a").unwrap();
        assert_eq!(store.read(id), Some((Kind::Blob, b"hello\n".to_vec())));
        // `printf 'hello!' | git hash-object --stdin`
        let id = Oid::parse("3462721fd4da6b3f451e6e720c547d0bbd546db3").unwrap();
        assert_eq!(store.read(id), Some((Kind::Blob, b"hello!".to_vec())));

        for cut in 0..good.len() {
            assert!(unpack(&good[..cut], &store).is_err(), "{cut}");
        }
        for bad in [
            pack(1, &[&[0x37], &packed(b"hello\n")]), // another size
            pack(1, &[&[0x56], &packed(b"hello\n")]), // no such type
            pack(1, &[&[0x66, 1], &packed(delta)]),   // no base there
            pack(1, &[&[0x76], &[9; 20], &packed(delta)]), // unknown base
        ] {
            assert!(unpack(&bad, &store).is_err());
        }
    }

    /// Each delta makes one byte, from a base that has to be read and hashed.
    #[test]
    fn many_deltas_to_one_large_object_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = Cache::new(dir.path().into())
            .open("https://a.example/r.git")
            .unwrap();
        let base = store.write(Kind::Blob, &[7; 1000]).unwrap();
        // From 1000 bytes to one byte, which is given.
        let delta = packed(b"\xe8\x07\x01\x01!");
        let entry = [&[0x75][..], &base.0, &delta].concat();
        unpack_within(&pack(9, &[&entry[..]; 9]), &store, 10_000).unwrap();
        let error = unpack_within(&pack(10, &[&entry[..]; 10]), &store, 10_000).unwrap_err();
        assert!(error.to_string().contains("larger"), "{error}");
    }

    /// A few bytes that say they become gigabytes.
    #[test]
    fn a_bomb_is_refused_by_its_size() {
        let dir = tempfile::tempdir().unwrap();
        let store = Cache::new(dir.path().into())
            .open("https://a.example/r.git")
            .unwrap();
        let mut size = MAX_OBJECT_BYTES + 1;
        let mut entry = vec![0xb0 | (size & 15) as u8];
        size >>= 4;
        while size > 0 {
            entry.push((size & 0x7f) as u8 | if size > 0x7f { 0x80 } else { 0 });
            size >>= 7;
        }
        let error = unpack(&pack(1, &[&entry, &packed(b"")]), &store).unwrap_err();
        assert!(error.to_string().contains("larger"), "{error}");
        let many = b"PACK\0\0\0\x02\xff\xff\xff\xff";
        assert!(unpack(many, &store).is_err());
    }
}
