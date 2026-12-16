use std::ops::Range;

use miniz_oxide::inflate::TINFLStatus;
use miniz_oxide::inflate::core::inflate_flags::{
    TINFL_FLAG_HAS_MORE_INPUT, TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF,
};
use miniz_oxide::inflate::core::{DecompressorOxide, decompress};

use crate::Error;

const BLOCK: usize = 512;
const STEP: usize = 64 * 1024;
const MAX_HEADER_TEXT: usize = 64 * 1024;
const FHCRC: u8 = 0x02;
const FEXTRA: u8 = 0x04;
const FNAME: u8 = 0x08;
const FCOMMENT: u8 = 0x10;
const RESERVED: u8 = 0xe0;

pub(crate) fn extract_member(
    prefix: &[u8],
    member: &str,
    max_bytes: u64,
) -> Result<Vec<u8>, Error> {
    let deflate = &prefix[gzip_body_offset(prefix)?..];
    let limit = usize::try_from(max_bytes).unwrap_or(usize::MAX);
    let mut inflater = Box::<DecompressorOxide>::default();
    let mut out = Vec::new();
    let mut produced = 0;
    let mut consumed = 0;
    let mut next_header = 0;
    let mut stopped = None;
    loop {
        if let Some(range) = locate(&out[..produced], &mut next_header, member, limit)? {
            out.truncate(range.end);
            return Ok(out.split_off(range.start));
        }
        match stopped {
            Some(TINFLStatus::NeedsMoreInput) => {
                return Err(fail(format!(
                    "archive prefix of {} bytes is too short to hold {member}",
                    prefix.len()
                )));
            }
            Some(_) => return Err(fail(format!("{member} not found: the archive ends first"))),
            None => {}
        }
        if produced >= limit {
            return Err(fail(format!(
                "{member} not found in the first {limit} bytes of the archive"
            )));
        }
        out.resize(produced.saturating_add(STEP).min(limit), 0);
        let (status, read, written) = decompress(
            &mut inflater,
            &deflate[consumed..],
            &mut out,
            produced,
            TINFL_FLAG_HAS_MORE_INPUT | TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF,
        );
        consumed += read;
        produced += written;
        match status {
            TINFLStatus::HasMoreOutput => {}
            TINFLStatus::NeedsMoreInput | TINFLStatus::Done => stopped = Some(status),
            other => {
                return Err(fail(format!(
                    "corrupt deflate data in the archive: {other:?}"
                )));
            }
        }
    }
}

fn locate(
    out: &[u8],
    next: &mut usize,
    member: &str,
    limit: usize,
) -> Result<Option<Range<usize>>, Error> {
    loop {
        let Some(block) = next.checked_add(BLOCK).and_then(|end| out.get(*next..end)) else {
            return Ok(None);
        };
        if block.iter().all(|&b| b == 0) {
            return Err(fail(format!("{member} not found: the archive ends first")));
        }
        let header = Header::parse(block)?;
        let data = *next + BLOCK;
        if header.size > limit {
            return Err(fail(format!(
                "tar entry size {} exceeds the {limit} byte limit",
                header.size
            )));
        }
        let too_big = || fail(format!("tar entry for {member} runs past the size limit"));
        let end = data.checked_add(header.size).ok_or_else(too_big)?;
        if header.name == member.as_bytes() {
            if !matches!(header.typeflag, b'0' | 0) {
                return Err(fail(format!(
                    "{member} is not a regular file (tar type {:?})",
                    char::from(header.typeflag)
                )));
            }
            return Ok((out.len() >= end).then_some(data..end));
        }
        *next = end.div_ceil(BLOCK).checked_mul(BLOCK).ok_or_else(too_big)?;
    }
}

struct Header {
    name: Vec<u8>,
    size: usize,
    typeflag: u8,
}

impl Header {
    fn parse(block: &[u8]) -> Result<Self, Error> {
        let stored = octal(&block[148..156])
            .ok_or_else(|| fail("tar header checksum field is not octal".into()))?;
        let actual: u64 = block
            .iter()
            .enumerate()
            .map(|(i, &b)| u64::from(if (148..156).contains(&i) { b' ' } else { b }))
            .sum();
        if stored != actual {
            return Err(fail(format!(
                "tar header checksum mismatch: stored {stored}, computed {actual}"
            )));
        }
        if block[124] & 0x80 != 0 {
            return Err(fail(
                "tar entry size in base-256 form is not supported".into(),
            ));
        }
        let size = octal(&block[124..136])
            .and_then(|size| usize::try_from(size).ok())
            .ok_or_else(|| fail("tar entry size field is not octal".into()))?;
        let mut name = until_nul(&block[..100]).to_vec();
        let prefix = until_nul(&block[345..500]);
        if &block[257..263] == b"ustar\0" && !prefix.is_empty() {
            name = [prefix, b"/", &name].concat();
        }
        Ok(Self {
            name,
            size,
            typeflag: block[156],
        })
    }
}

fn until_nul(field: &[u8]) -> &[u8] {
    field
        .iter()
        .position(|&b| b == 0)
        .map_or(field, |end| &field[..end])
}

fn octal(field: &[u8]) -> Option<u64> {
    let start = field.iter().position(|&b| b != b' ').unwrap_or(field.len());
    let field = &field[start..];
    let len = field
        .iter()
        .position(|b| !(b'0'..=b'7').contains(b))
        .unwrap_or(field.len());
    if !field[len..].iter().all(|&b| b == b' ' || b == 0) {
        return None;
    }
    field[..len].iter().try_fold(0u64, |value, &b| {
        value.checked_mul(8)?.checked_add(u64::from(b - b'0'))
    })
}

fn gzip_body_offset(data: &[u8]) -> Result<usize, Error> {
    let short = || fail("archive prefix is too short: it ends inside the gzip header".into());
    let fixed = data.get(..10).ok_or_else(short)?;
    if fixed[..2] != [0x1f, 0x8b] {
        return Err(fail("not a gzip stream: bad magic bytes".into()));
    }
    if fixed[2] != 8 {
        return Err(fail(format!(
            "gzip compression method {} is not deflate",
            fixed[2]
        )));
    }
    let flags = fixed[3];
    if flags & RESERVED != 0 {
        return Err(fail(format!(
            "gzip header sets reserved flag bits {:#04x}",
            flags & RESERVED
        )));
    }
    let mut pos = 10;
    if flags & FEXTRA != 0 {
        let len = data.get(pos..pos + 2).ok_or_else(short)?;
        pos += 2 + usize::from(u16::from_le_bytes([len[0], len[1]]));
        if pos > data.len() {
            return Err(short());
        }
    }
    for flag in [FNAME, FCOMMENT] {
        if flags & flag == 0 {
            continue;
        }
        let rest = &data[pos..];
        let window = &rest[..rest.len().min(MAX_HEADER_TEXT + 1)];
        match window.iter().position(|&b| b == 0) {
            Some(end) => pos += end + 1,
            None if rest.len() > MAX_HEADER_TEXT => {
                return Err(fail(format!(
                    "gzip header text is longer than {MAX_HEADER_TEXT} bytes"
                )));
            }
            None => return Err(short()),
        }
    }
    if flags & FHCRC != 0 {
        let stored = data.get(pos..pos + 2).ok_or_else(short)?;
        if crc32(&data[..pos]) as u16 != u16::from_le_bytes([stored[0], stored[1]]) {
            return Err(fail("gzip header CRC mismatch".into()));
        }
        pos += 2;
    }
    Ok(pos)
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |mut crc, &b| {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1));
        }
        crc
    })
}

fn fail(message: String) -> Error {
    Error::Fetch(message)
}
