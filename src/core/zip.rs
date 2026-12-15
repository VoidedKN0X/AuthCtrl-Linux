// SPDX-License-Identifier: GPL-3.0-only
//! Just enough of the ZIP format to read an icon pack: the central directory, stored and
//! deflated entries, with sizes checked (a ZIP entry's declared size can't be trusted).

use crate::FormatError;

pub struct ZipEntry {
    pub name: String,
    pub is_dir: bool,
    method: u16,
    compressed: usize,
    local_offset: usize,
}

pub struct Zip<'a> {
    data: &'a [u8],
    pub entries: Vec<ZipEntry>,
}

fn u16le(b: &[u8], i: usize) -> Result<u16, FormatError> {
    b.get(i..i + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or_else(damaged)
}

fn u32le(b: &[u8], i: usize) -> Result<u32, FormatError> {
    b.get(i..i + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).ok_or_else(damaged)
}

fn damaged() -> FormatError {
    FormatError::new("This isn't a readable ZIP file")
}

impl<'a> Zip<'a> {
    /// Reads the directory of [data]; at most [max_entries] entries.
    pub fn open(data: &'a [u8], max_entries: usize) -> Result<Zip<'a>, FormatError> {
        // The end of central directory record: within the last 64 KiB + 22 bytes.
        let lowest = data.len().saturating_sub(65_557);
        let mut eocd = None;
        let mut i = data.len().saturating_sub(22);
        loop {
            if data.get(i..i + 4) == Some(b"PK\x05\x06") {
                eocd = Some(i);
                break;
            }
            if i == lowest || i == 0 {
                break;
            }
            i -= 1;
        }
        let e = eocd.ok_or_else(damaged)?;
        let count = u16le(data, e + 10)? as usize;
        let mut pos = u32le(data, e + 16)? as usize;
        if count > max_entries {
            return Err(FormatError::new("The icon pack has too many files"));
        }
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            if data.get(pos..pos + 4) != Some(b"PK\x01\x02") {
                return Err(damaged());
            }
            let method = u16le(data, pos + 10)?;
            let compressed = u32le(data, pos + 20)? as usize;
            let name_len = u16le(data, pos + 28)? as usize;
            let extra_len = u16le(data, pos + 30)? as usize;
            let comment_len = u16le(data, pos + 32)? as usize;
            let local_offset = u32le(data, pos + 42)? as usize;
            let name_bytes = data.get(pos + 46..pos + 46 + name_len).ok_or_else(damaged)?;
            let name = String::from_utf8_lossy(name_bytes).to_string();
            entries.push(ZipEntry { is_dir: name.ends_with('/'), name, method, compressed, local_offset });
            pos += 46 + name_len + extra_len + comment_len;
        }
        Ok(Zip { data, entries })
    }

    pub fn find(&self, name: &str) -> Option<&ZipEntry> {
        self.entries.iter().find(|e| e.name == name)
    }

    /// The contents of [e], at most [max] bytes (more is an error).
    pub fn read(&self, e: &ZipEntry, max: usize) -> Result<Vec<u8>, FormatError> {
        let lo = e.local_offset;
        if self.data.get(lo..lo + 4) != Some(b"PK\x03\x04") {
            return Err(damaged());
        }
        let name_len = u16le(self.data, lo + 26)? as usize;
        let extra_len = u16le(self.data, lo + 28)? as usize;
        let start = lo + 30 + name_len + extra_len;
        let raw = self.data.get(start..start.checked_add(e.compressed).ok_or_else(damaged)?).ok_or_else(damaged)?;
        match e.method {
            0 => {
                if raw.len() > max {
                    return Err(too_big());
                }
                Ok(raw.to_vec())
            }
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, max).map_err(|err| match err.status {
                miniz_oxide::inflate::TINFLStatus::HasMoreOutput => too_big(),
                _ => damaged(),
            }),
            _ => Err(FormatError::new("Unsupported ZIP compression")),
        }
    }
}

fn too_big() -> FormatError {
    FormatError::new("A file in the icon pack is too big")
}

/// A ZIP file of [files] (stored, no compression), for tests.
#[cfg(test)]
pub fn write_stored(files: &[(&str, &[u8])]) -> Vec<u8> {
    write_zip(files, false)
}

/// A ZIP file of [files], deflated (as java.util.zip writes them) or stored, for tests.
#[cfg(test)]
pub fn write_zip(files: &[(&str, &[u8])], deflate: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let off = out.len() as u32;
        let crc = crc32(data);
        let body = if deflate { miniz_oxide::deflate::compress_to_vec(data, 6) } else { data.to_vec() };
        let m: u8 = if deflate { 8 } else { 0 };
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&[20, 0, 0, 0, m, 0, 0, 0, 0, 0]);
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&body);
        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&[20, 0, 20, 0, 0, 0, m, 0, 0, 0, 0, 0]);
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(body.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0u8; 12]);
        central.extend_from_slice(&off.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd_off = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

#[cfg(test)]
fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_stored_and_deflated() {
        let z = write_stored(&[("a.txt", b"hello"), ("dir/", b"")]);
        let zip = Zip::open(&z, 10).unwrap();
        assert_eq!(2, zip.entries.len());
        assert_eq!(b"hello".to_vec(), zip.read(zip.find("a.txt").unwrap(), 100).unwrap());
        assert!(zip.read(zip.find("a.txt").unwrap(), 3).is_err());
        assert!(zip.find("dir/").unwrap().is_dir);
        assert!(Zip::open(&z, 1).is_err());
        assert!(Zip::open(b"not a zip at all, really not", 10).is_err());
        let d = write_zip(&[("b.txt", &[7u8; 5000])], true);
        let zip = Zip::open(&d, 10).unwrap();
        assert_eq!(vec![7u8; 5000], zip.read(zip.find("b.txt").unwrap(), 5000).unwrap());
        assert!(zip.read(zip.find("b.txt").unwrap(), 4999).is_err());
    }
}
