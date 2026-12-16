#![allow(dead_code)]

pub const REGULAR: u8 = b'0';
pub const DIRECTORY: u8 = b'5';
pub const GNU_MAGIC: &[u8; 8] = b"ustar  \0";
pub const POSIX_MAGIC: &[u8; 8] = b"ustar\x0000";

pub fn header(name: &str, size: u64, typeflag: u8, magic: &[u8; 8]) -> [u8; 512] {
    let mut h = [0u8; 512];
    h[..name.len()].copy_from_slice(name.as_bytes());
    h[100..107].copy_from_slice(b"0000644");
    h[108..115].copy_from_slice(b"0000000");
    h[116..123].copy_from_slice(b"0000000");
    h[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
    h[136..147].copy_from_slice(b"00000000000");
    h[156] = typeflag;
    h[257..265].copy_from_slice(magic);
    set_checksum(&mut h);
    h
}

pub fn set_checksum(h: &mut [u8; 512]) {
    h[148..156].copy_from_slice(b"        ");
    let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
    h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
}

pub fn entry(out: &mut Vec<u8>, header: [u8; 512], data: &[u8]) {
    out.extend_from_slice(&header);
    out.extend_from_slice(data);
    out.resize(out.len().div_ceil(512) * 512, 0);
}

pub fn tar(entries: &[(&str, u8, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, typeflag, data) in entries {
        entry(
            &mut out,
            header(name, data.len() as u64, *typeflag, GNU_MAGIC),
            data,
        );
    }
    out.resize(out.len() + 1024, 0);
    out
}

pub fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |mut crc, &b| {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
        crc
    })
}

#[derive(Default, Clone)]
pub struct Gzip {
    pub extra: Option<Vec<u8>>,
    pub name: Option<Vec<u8>>,
    pub comment: Option<Vec<u8>>,
    pub header_crc: bool,
    pub flags: Option<u8>,
    pub magic: Option<[u8; 2]>,
    pub method: Option<u8>,
}

impl Gzip {
    pub fn header(&self) -> Vec<u8> {
        let mut flags = 0u8;
        if self.header_crc {
            flags |= 0x02;
        }
        if self.extra.is_some() {
            flags |= 0x04;
        }
        if self.name.is_some() {
            flags |= 0x08;
        }
        if self.comment.is_some() {
            flags |= 0x10;
        }
        let mut out = self.magic.unwrap_or([0x1f, 0x8b]).to_vec();
        out.push(self.method.unwrap_or(8));
        out.push(self.flags.unwrap_or(flags));
        out.extend_from_slice(&[0, 0, 0, 0, 0, 3]);
        if let Some(extra) = &self.extra {
            out.extend_from_slice(&(extra.len() as u16).to_le_bytes());
            out.extend_from_slice(extra);
        }
        for text in [&self.name, &self.comment].into_iter().flatten() {
            out.extend_from_slice(text);
            out.push(0);
        }
        if self.header_crc {
            let crc = crc32(&out) as u16;
            out.extend_from_slice(&crc.to_le_bytes());
        }
        out
    }

    pub fn wrap(&self, raw: &[u8]) -> Vec<u8> {
        let mut out = self.header();
        out.extend(miniz_oxide::deflate::compress_to_vec(raw, 6));
        out.extend_from_slice(&crc32(raw).to_le_bytes());
        out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        out
    }
}

pub fn gzip(raw: &[u8]) -> Vec<u8> {
    Gzip::default().wrap(raw)
}
