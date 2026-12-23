// SPDX-License-Identifier: GPL-3.0-or-later
//! Embedded JPEG preview extraction for camera RAW files (no RAW development).
//!
//! Meant for culling/picking photos: almost every camera RAW container embeds
//! a camera-rendered JPEG (the camera's own JPEG rendition or a large preview).
//! This module locates the largest embedded JPEG in mainstream RAW containers
//! using only `std` — no LibRaw / dcraw / rawler dependency — and returns its
//! bytes plus the EXIF orientation needed to display it upright.
//!
//! * TIFF / TIFF variants (CR2, NEF/NRW, ARW/SR2/SRF, ORF, RW2, PEF, DNG,
//!   SRW, RWL, ERF, KDC, MEF, MOS, 3FR, FFF, IIQ): walk IFD0/IFD chains and
//!   SubIFDs and pick the largest baseline-JPEG strip image that is not
//!   CFA/LinearRaw sensor data.
//! * Fujifilm RAF: fixed-header JPEG offset/length.
//! * Canon CR3 (ISO-BMFF): `PRVW` / `THMB` boxes containing a JPEG stream.
//! * Anything else (CRW, MRW, X3F, ...): bounded scan for the largest valid
//!   JPEG stream.
//!
//! JPEG previews are never decoded here; mpv displays the extracted bytes.

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Camera RAW extensions (keep in sync with `MEDIA_EXTS` / `IMAGE_EXTS` in
/// `app.rs` and `is_image_name` in `overlay.rs`).
pub const RAW_EXTS: &[&str] = &[
    "cr2", "cr3", "crw", "nef", "nrw", "nefx", "arw", "sr2", "srf", "raf", "orf", "rw2", "raw",
    "pef", "srw", "dng", "rwl", "3fr", "fff", "iiq", "x3f", "erf", "kdc", "mef", "mos", "mrw",
];

/// Upper bound for an accepted embedded preview (protects against bogus
/// strip lengths / accidental markers).
const MAX_PREVIEW_BYTES: usize = 48 * 1024 * 1024;
/// Previews whose long edge is below this are treated as thumbnails, not as
/// usable culling previews.
const MIN_USEFUL_EDGE: u32 = 640;
/// Cap for the fallback byte scan in legacy containers (CRW, MRW, X3F, ...).
const MAX_SCAN_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct RawPreview {
    pub jpeg: Vec<u8>,
    /// EXIF orientation (1 = normal; 6 = rotate 90° CW to display; ...).
    pub orientation: u16,
}

pub fn is_raw_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            let e = e.to_ascii_lowercase();
            RAW_EXTS.contains(&e.as_str())
        })
        .unwrap_or(false)
}

/// Extract the best embedded JPEG preview from `path`.
pub fn extract_preview(path: &Path) -> Result<RawPreview, String> {
    let mut f = File::open(path).map_err(|e| format!("open: {e}"))?;
    let len = f.metadata().map_err(|e| format!("metadata: {e}"))?.len();
    if len < 16 {
        return Err("file too small".to_string());
    }
    let mut head = [0u8; 32];
    let n = f.read(&mut head).map_err(|e| format!("read header: {e}"))?;
    if n < 16 {
        return Err("file too small".to_string());
    }
    let structured = if &head[0..16] == b"FUJIFILMCCD-RAW " {
        extract_raf(&mut f, len)
    } else if is_bmff_cr3(&head[..n]) {
        extract_cr3(&mut f, len)
    } else if let Some(t) = TiffInfo::parse(&head[..n]) {
        extract_tiff(&mut f, len, &t)
    } else {
        None
    };
    let cand = match structured {
        Some(c) => c,
        None => scan_for_jpeg(&mut f, len)
            .ok_or_else(|| "no embedded JPEG preview found".to_string())?,
    };
    if cand.w.max(cand.h) < MIN_USEFUL_EDGE {
        return Err(format!(
            "embedded preview too small ({}x{})",
            cand.w, cand.h
        ));
    }
    let orientation = jpeg_exif_orientation(&cand.jpeg)
        .unwrap_or(cand.orientation)
        .clamp(1, 8);
    Ok(RawPreview {
        jpeg: cand.jpeg,
        orientation,
    })
}

struct Candidate {
    jpeg: Vec<u8>,
    w: u32,
    h: u32,
    /// Fallback orientation (e.g. from the RAW IFD0) when the preview JPEG
    /// carries no EXIF orientation of its own.
    orientation: u16,
}

fn make_candidate(jpeg: Vec<u8>, orientation: u16) -> Option<Candidate> {
    if jpeg.len() < 4 || jpeg.len() > MAX_PREVIEW_BYTES {
        return None;
    }
    let (w, h) = jpeg_dimensions(&jpeg)?;
    if w == 0 || h == 0 {
        return None;
    }
    Some(Candidate {
        jpeg,
        w,
        h,
        orientation: if (1..=8).contains(&orientation) {
            orientation
        } else {
            1
        },
    })
}

fn better(best: Option<Candidate>, cand: Candidate) -> Option<Candidate> {
    match &best {
        Some(b) if (b.w as u64 * b.h as u64) >= (cand.w as u64 * cand.h as u64) => best,
        _ => Some(cand),
    }
}

fn read_at(f: &mut File, len: u64, off: u64, size: usize) -> Result<Vec<u8>, String> {
    if size == 0 {
        return Ok(Vec::new());
    }
    let end = off.checked_add(size as u64).ok_or_else(|| "offset overflow".to_string())?;
    if end > len {
        return Err("range outside file".to_string());
    }
    f.seek(SeekFrom::Start(off)).map_err(|e| format!("seek: {e}"))?;
    let mut buf = vec![0u8; size];
    f.read_exact(&mut buf).map_err(|e| format!("read: {e}"))?;
    Ok(buf)
}

// ---------------------------------------------------------------------------
// TIFF / TIFF variants (CR2, NEF, ARW, ORF, RW2, PEF, DNG, SRW, ...)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct TiffInfo {
    little: bool,
    ifd0: u32,
}

struct TiffEntry {
    tag: u16,
    typ: u16,
    count: u32,
    raw: [u8; 4],
}

impl TiffInfo {
    fn parse(head: &[u8]) -> Option<TiffInfo> {
        if head.len() < 8 {
            return None;
        }
        let little = if head[0] == b'I' && head[1] == b'I' {
            true
        } else if head[0] == b'M' && head[1] == b'M' {
            false
        } else {
            return None;
        };
        let version = if little {
            u16::from_le_bytes([head[2], head[3]])
        } else {
            u16::from_be_bytes([head[2], head[3]])
        };
        // 42 = TIFF; 0x4F52 / 0x5352 = Olympus ORF; 85 = Panasonic RW2.
        if !matches!(version, 42 | 0x4F52 | 0x5352 | 85) {
            return None;
        }
        let ifd0 = if little {
            u32::from_le_bytes([head[4], head[5], head[6], head[7]])
        } else {
            u32::from_be_bytes([head[4], head[5], head[6], head[7]])
        };
        if ifd0 < 8 {
            return None;
        }
        Some(TiffInfo { little, ifd0 })
    }

    fn u16_from(&self, b: &[u8], off: usize) -> Option<u16> {
        let s = b.get(off..)?.get(..2)?;
        Some(if self.little {
            u16::from_le_bytes([s[0], s[1]])
        } else {
            u16::from_be_bytes([s[0], s[1]])
        })
    }

    fn u32_from(&self, b: &[u8], off: usize) -> Option<u32> {
        let s = b.get(off..)?.get(..4)?;
        Some(if self.little {
            u32::from_le_bytes([s[0], s[1], s[2], s[3]])
        } else {
            u32::from_be_bytes([s[0], s[1], s[2], s[3]])
        })
    }
}

fn type_size(typ: u16) -> Option<usize> {
    match typ {
        1 | 2 | 6 | 7 => Some(1),
        3 | 8 => Some(2),
        4 | 9 | 11 | 13 => Some(4),
        5 | 10 | 12 => Some(8),
        _ => None,
    }
}

fn read_ifd(f: &mut File, len: u64, t: &TiffInfo, off: u32) -> Option<(Vec<TiffEntry>, u32)> {
    if off == 0 || off as u64 >= len {
        return None;
    }
    let mut cnt_buf = [0u8; 2];
    f.seek(SeekFrom::Start(off as u64)).ok()?;
    f.read_exact(&mut cnt_buf).ok()?;
    let count = t.u16_from(&cnt_buf, 0)? as usize;
    if count == 0 || count > 512 {
        return None;
    }
    let total = count.checked_mul(12)?.checked_add(4)?;
    let mut buf = vec![0u8; total];
    f.read_exact(&mut buf).ok()?;
    let mut entries = Vec::with_capacity(count);
    for i in 0..count {
        let b = i * 12;
        entries.push(TiffEntry {
            tag: t.u16_from(&buf, b)?,
            typ: t.u16_from(&buf, b + 2)?,
            count: t.u32_from(&buf, b + 4)?,
            raw: [buf[b + 8], buf[b + 9], buf[b + 10], buf[b + 11]],
        });
    }
    let next = t.u32_from(&buf, count * 12).unwrap_or(0);
    Some((entries, next))
}

fn entry_values(t: &TiffInfo, e: &TiffEntry, f: &mut File, len: u64) -> Vec<u32> {
    let Some(sz) = type_size(e.typ) else {
        return Vec::new();
    };
    let Some(total) = (e.count as usize).checked_mul(sz) else {
        return Vec::new();
    };
    if total == 0 || total > 1024 * 1024 {
        return Vec::new();
    }
    let bytes = if total <= 4 {
        e.raw[..total].to_vec()
    } else {
        let Some(off) = t.u32_from(&e.raw, 0) else {
            return Vec::new();
        };
        match read_at(f, len, off as u64, total) {
            Ok(b) => b,
            Err(_) => return Vec::new(),
        }
    };
    match e.typ {
        3 | 8 => bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| t.u16_from(c, 0).map(|v| v as u32).unwrap_or(0))
            .collect(),
        4 | 9 | 13 => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| t.u32_from(c, 0).unwrap_or(0))
            .collect(),
        1 | 6 | 7 => bytes.iter().map(|&b| b as u32).collect(),
        _ => Vec::new(),
    }
}

fn entry_first(t: &TiffInfo, e: &TiffEntry, f: &mut File, len: u64) -> Option<u32> {
    entry_values(t, e, f, len).into_iter().next()
}

fn extract_tiff(f: &mut File, len: u64, t: &TiffInfo) -> Option<Candidate> {
    let mut best: Option<Candidate> = None;
    let mut raw_orientation: u16 = 1;
    let mut queue: Vec<(u32, u8)> = vec![(t.ifd0, 0)];
    let mut visited: HashSet<u32> = HashSet::new();
    let mut budget = 48usize;
    while let Some((off, depth)) = queue.pop() {
        if budget == 0 {
            break;
        }
        if off == 0 || !visited.insert(off) {
            continue;
        }
        budget -= 1;
        let Some((entries, next)) = read_ifd(f, len, t, off) else {
            continue;
        };
        let mut compression: Option<u32> = None;
        let mut photometric: Option<u32> = None;
        let mut strip_offsets: Vec<u32> = Vec::new();
        let mut strip_counts: Vec<u32> = Vec::new();
        let mut jpeg_off: Option<u32> = None;
        let mut jpeg_len: Option<u32> = None;
        let mut ifd_orient: Option<u16> = None;
        let mut sub_ifds: Vec<u32> = Vec::new();
        for e in &entries {
            match e.tag {
                0x0103 => compression = entry_first(t, e, f, len),
                0x0106 => photometric = entry_first(t, e, f, len),
                0x0111 => strip_offsets = entry_values(t, e, f, len),
                0x0117 => strip_counts = entry_values(t, e, f, len),
                0x0201 => jpeg_off = entry_first(t, e, f, len),
                0x0202 => jpeg_len = entry_first(t, e, f, len),
                0x0112 => match entry_first(t, e, f, len) {
                    Some(v) if (1..=8).contains(&v) => ifd_orient = Some(v as u16),
                    _ => {}
                },
                0x014A => sub_ifds = entry_values(t, e, f, len),
                _ => {}
            }
        }
        if depth == 0 && off == t.ifd0 {
            if let Some(o) = ifd_orient {
                raw_orientation = o;
            }
        }
        let orient = ifd_orient.unwrap_or(raw_orientation);
        // 32803 = CFA (Bayer/X-Trans raw), 34892 = LinearRaw (DNG raw).
        let is_cfa = matches!(photometric, Some(32803) | Some(34892));

        // Baseline JPEG (Compression 6, or unspecified with strips) stored as
        // TIFF strips: this is how almost every camera stores its preview.
        if matches!(compression, Some(6) | None)
            && !is_cfa
            && !strip_offsets.is_empty()
            && strip_offsets.len() == strip_counts.len()
        {
            let total: u64 = strip_counts.iter().map(|&c| c as u64).sum();
            if total > 0 && total <= MAX_PREVIEW_BYTES as u64 {
                let mut data = Vec::with_capacity(total as usize);
                let mut ok = true;
                for (&o, &c) in strip_offsets.iter().zip(strip_counts.iter()) {
                    match read_at(f, len, o as u64, c as usize) {
                        Ok(part) => data.extend_from_slice(&part),
                        Err(_) => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok && data.starts_with(&[0xFF, 0xD8]) {
                    if let Some(c) = make_candidate(data, orient) {
                        best = better(best, c);
                    }
                }
            }
        }

        // Classic JPEGInterchangeFormat/JPEGInterchangeFormatLength pair.
        if !is_cfa {
            if let (Some(o), Some(l)) = (jpeg_off, jpeg_len) {
                if l > 0 && l as usize <= MAX_PREVIEW_BYTES {
                    if let Ok(data) = read_at(f, len, o as u64, l as usize) {
                        if data.starts_with(&[0xFF, 0xD8]) {
                            if let Some(c) = make_candidate(data, orient) {
                                best = better(best, c);
                            }
                        }
                    }
                }
            }
        }

        for s in sub_ifds {
            if depth < 2 {
                queue.push((s, depth + 1));
            }
        }
        if next != 0 {
            queue.push((next, depth));
        }
    }
    best
}

// ---------------------------------------------------------------------------
// Fujifilm RAF
// ---------------------------------------------------------------------------

fn extract_raf(f: &mut File, len: u64) -> Option<Candidate> {
    let hdr = read_at(f, len, 0, 0x60).ok()?;
    // Header fields 0x54 / 0x58: big-endian u32 JPEG offset and length.
    let off = u32::from_be_bytes([hdr[0x54], hdr[0x55], hdr[0x56], hdr[0x57]]);
    let size = u32::from_be_bytes([hdr[0x58], hdr[0x59], hdr[0x5A], hdr[0x5B]]);
    if size == 0 || size as usize > MAX_PREVIEW_BYTES {
        return None;
    }
    if off as u64 + size as u64 > len {
        return None;
    }
    let data = read_at(f, len, off as u64, size as usize).ok()?;
    if !data.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    make_candidate(data, 1)
}

// ---------------------------------------------------------------------------
// Canon CR3 (ISO-BMFF)
// ---------------------------------------------------------------------------

fn is_bmff_cr3(head: &[u8]) -> bool {
    head.len() >= 12
        && &head[4..8] == b"ftyp"
        && (&head[8..12] == b"crx " || &head[8..12] == b"crx\0")
}

fn extract_cr3(f: &mut File, len: u64) -> Option<Candidate> {
    let mut best: Option<Candidate> = None;
    let mut off: u64 = 0;
    let mut guard = 0usize;
    while off + 8 <= len && guard < 1024 {
        guard += 1;
        let Ok(hdr) = read_at(f, len, off, 8) else {
            break;
        };
        let mut size = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as u64;
        let typ = [hdr[4], hdr[5], hdr[6], hdr[7]];
        let mut header_len: u64 = 8;
        if size == 1 {
            let Ok(ext) = read_at(f, len, off + 8, 8) else {
                break;
            };
            size = u64::from_be_bytes([
                ext[0], ext[1], ext[2], ext[3], ext[4], ext[5], ext[6], ext[7],
            ]);
            header_len = 16;
        } else if size == 0 {
            size = len - off;
        }
        if size < header_len || off.saturating_add(size) > len {
            break;
        }
        if &typ == b"PRVW" || &typ == b"THMB" {
            let payload_len = size - header_len;
            if payload_len >= 4 && payload_len <= MAX_PREVIEW_BYTES as u64 {
                if let Ok(payload) = read_at(f, len, off + header_len, payload_len as usize) {
                    if let Some(jpeg) = locate_jpeg_in(&payload) {
                        let orient = jpeg_exif_orientation(&jpeg).unwrap_or(1);
                        if let Some(c) = make_candidate(jpeg, orient) {
                            best = better(best, c);
                        }
                    }
                }
            }
        }
        off += size;
    }
    best
}

fn locate_jpeg_in(buf: &[u8]) -> Option<Vec<u8>> {
    let start = find_soi(buf)?;
    let end = jpeg_stream_end(buf, start)?;
    Some(buf[start..end].to_vec())
}

// ---------------------------------------------------------------------------
// Fallback scan (CRW, MRW, X3F, exotic containers)
// ---------------------------------------------------------------------------

fn find_soi(buf: &[u8]) -> Option<usize> {
    let mut i = 0usize;
    while i + 2 < buf.len() {
        if buf[i] == 0xFF && buf[i + 1] == 0xD8 && buf[i + 2] == 0xFF {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn scan_for_jpeg(f: &mut File, len: u64) -> Option<Candidate> {
    let take = len.min(MAX_SCAN_BYTES) as usize;
    if take < 4 {
        return None;
    }
    let buf = read_at(f, len, 0, take).ok()?;
    let mut best: Option<Candidate> = None;
    let mut pos = 0usize;
    while let Some(rel) = find_soi(&buf[pos..]) {
        let start = pos + rel;
        if let Some(end) = jpeg_stream_end(&buf, start) {
            if end > start && end - start <= MAX_PREVIEW_BYTES {
                let data = buf[start..end].to_vec();
                if let Some(c) = make_candidate(data, 1) {
                    best = better(best, c);
                    pos = end;
                    continue;
                }
            }
        }
        pos = start + 2;
    }
    best
}

// ---------------------------------------------------------------------------
// JPEG helpers (headers only: dimensions, stream end, EXIF orientation)
// ---------------------------------------------------------------------------

/// Parse frame dimensions from the first SOF marker of a JPEG stream.
fn jpeg_dimensions(buf: &[u8]) -> Option<(u32, u32)> {
    if buf.len() < 4 || buf[0] != 0xFF || buf[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 3 < buf.len() {
        if buf[i] != 0xFF {
            i += 1;
            continue;
        }
        let mut m = buf[i + 1];
        let mut j = i + 2;
        while m == 0xFF {
            if j >= buf.len() {
                return None;
            }
            m = buf[j];
            j += 1;
        }
        match m {
            0x01 | 0xD0..=0xD7 => i = j,
            0xD9 | 0xDA => return None,
            _ => {
                if j + 2 > buf.len() {
                    return None;
                }
                let seg = u16::from_be_bytes([buf[j], buf[j + 1]]) as usize;
                if seg < 2 || j.checked_add(seg)? > buf.len() {
                    return None;
                }
                if (0xC0..=0xCF).contains(&m) && m != 0xC4 && m != 0xC8 && m != 0xCC {
                    if seg < 7 {
                        return None;
                    }
                    let h = u16::from_be_bytes([buf[j + 3], buf[j + 4]]) as u32;
                    let w = u16::from_be_bytes([buf[j + 5], buf[j + 6]]) as u32;
                    if w == 0 || h == 0 {
                        return None;
                    }
                    return Some((w, h));
                }
                i = j + seg;
            }
        }
    }
    None
}

/// Return the offset just past the EOI marker of the JPEG starting at `soi`,
/// walking the marker/segment structure so an EXIF thumbnail's own EOI inside
/// an APP1 segment is not mistaken for the end of the outer image.
fn jpeg_stream_end(buf: &[u8], soi: usize) -> Option<usize> {
    if soi + 4 > buf.len() || buf[soi] != 0xFF || buf[soi + 1] != 0xD8 {
        return None;
    }
    let mut i = soi + 2;
    loop {
        if i + 1 >= buf.len() {
            return None;
        }
        if buf[i] != 0xFF {
            i += 1;
            continue;
        }
        let mut m = buf[i + 1];
        let mut j = i + 2;
        while m == 0xFF {
            if j >= buf.len() {
                return None;
            }
            m = buf[j];
            j += 1;
        }
        match m {
            0xD9 => return Some(j),
            0x01 | 0xD0..=0xD7 => i = j,
            0xDA => {
                // Start of scan: segment header, then entropy-coded data.
                if j + 2 > buf.len() {
                    return None;
                }
                let seg = u16::from_be_bytes([buf[j], buf[j + 1]]) as usize;
                if seg < 2 {
                    return None;
                }
                let mut k = j.checked_add(seg)?;
                loop {
                    if k + 1 >= buf.len() {
                        return None;
                    }
                    if buf[k] != 0xFF {
                        k += 1;
                        continue;
                    }
                    let b = buf[k + 1];
                    if b == 0x00 || (0xD0..=0xD7).contains(&b) {
                        k += 2;
                    } else if b == 0xFF {
                        k += 1;
                    } else if b == 0xD9 {
                        return Some(k + 2);
                    } else {
                        // Next marker (e.g. a further SOS in progressive JPEG).
                        i = k;
                        break;
                    }
                }
            }
            _ => {
                if j + 2 > buf.len() {
                    return None;
                }
                let seg = u16::from_be_bytes([buf[j], buf[j + 1]]) as usize;
                if seg < 2 {
                    return None;
                }
                i = j.checked_add(seg)?;
            }
        }
    }
}

/// EXIF orientation from a JPEG's leading APP1 `Exif` segment, if present.
fn jpeg_exif_orientation(buf: &[u8]) -> Option<u16> {
    if buf.len() < 4 || buf[0] != 0xFF || buf[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 4 <= buf.len() {
        if buf[i] != 0xFF {
            break;
        }
        let m = buf[i + 1];
        if m == 0xDA || m == 0xD9 {
            break;
        }
        let seg = u16::from_be_bytes([buf[i + 2], buf[i + 3]]) as usize;
        if seg < 2 {
            break;
        }
        let end = match i.checked_add(2 + seg) {
            Some(e) if e <= buf.len() => e,
            _ => break,
        };
        if m == 0xE1 && seg >= 16 {
            let payload = &buf[i + 4..end];
            if payload.starts_with(b"Exif\0\0") {
                if let Some(o) = tiff_orientation(&payload[6..]) {
                    return Some(o);
                }
            }
        }
        i = end;
    }
    None
}

/// Orientation tag (0x0112) from a TIFF/EXIF IFD0 block.
fn tiff_orientation(t: &[u8]) -> Option<u16> {
    let info = TiffInfo::parse(t)?;
    let off = info.ifd0 as usize;
    let count = info.u16_from(t, off)? as usize;
    if count == 0 || count > 256 {
        return None;
    }
    for k in 0..count {
        let base = off.checked_add(2 + k * 12)?;
        let tag = info.u16_from(t, base)?;
        if tag != 0x0112 {
            continue;
        }
        let typ = info.u16_from(t, base + 2)?;
        let cnt = info.u32_from(t, base + 4)?;
        if typ == 3 && cnt >= 1 {
            if let Some(v) = info.u16_from(t, base + 8) {
                if (1..=8).contains(&v) {
                    return Some(v);
                }
            }
        }
        return None;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_path(ext: &str) -> std::path::PathBuf {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "glintova-raw-test-{}-{n}.{ext}",
            std::process::id()
        ))
    }

    /// Minimal JPEG stream (SOI + SOF0 + EOI) with the given dimensions.
    fn minimal_jpeg(w: u16, h: u16) -> Vec<u8> {
        let mut v = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x0B, 0x08];
        v.extend_from_slice(&h.to_be_bytes());
        v.extend_from_slice(&w.to_be_bytes());
        v.extend_from_slice(&[0x01, 0x01, 0x11, 0x00, 0xFF, 0xD9]);
        v
    }

    fn jpeg_with_exif_orientation(w: u16, h: u16, orientation: u16) -> Vec<u8> {
        // APP1 payload: "Exif\0\0" + little-endian TIFF header + 1 IFD entry.
        let mut exif = Vec::new();
        exif.extend_from_slice(b"Exif\0\0");
        exif.extend_from_slice(&[b'I', b'I', 42, 0, 8, 0, 0, 0]);
        exif.extend_from_slice(&1u16.to_le_bytes()); // entry count
        exif.extend_from_slice(&0x0112u16.to_le_bytes()); // orientation
        exif.extend_from_slice(&3u16.to_le_bytes()); // SHORT
        exif.extend_from_slice(&1u32.to_le_bytes()); // count
        exif.extend_from_slice(&orientation.to_le_bytes());
        exif.extend_from_slice(&[0, 0]); // pad value field to 4 bytes
        exif.extend_from_slice(&[0, 0, 0, 0]); // next IFD
        let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
        out.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(&exif);
        // SOF0 + EOI
        out.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x0B, 0x08]);
        out.extend_from_slice(&h.to_be_bytes());
        out.extend_from_slice(&w.to_be_bytes());
        out.extend_from_slice(&[0x01, 0x01, 0x11, 0x00, 0xFF, 0xD9]);
        out
    }

    #[test]
    fn parses_jpeg_dimensions_and_exif_orientation() {
        let j = jpeg_with_exif_orientation(1600, 1000, 8);
        assert_eq!(jpeg_dimensions(&j), Some((1600, 1000)));
        assert_eq!(jpeg_exif_orientation(&j), Some(8));
        assert_eq!(jpeg_stream_end(&j, 0), Some(j.len()));
    }

    #[test]
    fn stream_end_ignores_exif_thumbnail_eoi() {
        // APP1 payload that itself contains an FFD9 byte pair.
        let payload: Vec<u8> = vec![0x11, 0xFF, 0xD9, 0x22, 0x33];
        let mut j = vec![0xFF, 0xD8, 0xFF, 0xE1];
        j.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
        j.extend_from_slice(&payload);
        j.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x03, 0xE8, 0x06, 0x40, 0x01, 0x01, 0x11, 0x00]);
        j.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00]);
        j.extend_from_slice(&[0x12, 0xFF, 0x00, 0x34, 0xFF, 0x00, 0x56, 0xFF, 0xD9]);
        assert_eq!(jpeg_stream_end(&j, 0), Some(j.len()));
    }

    #[test]
    fn extracts_preview_from_tiff_raw() {
        let jpeg = minimal_jpeg(1600, 1000);
        // IFD0 at offset 8 with 5 entries: Compression=6, ImageWidth,
        // ImageLength, StripOffsets, StripByteCounts, Orientation=6.
        let count = 6u16;
        let ifd_len = 2 + count as usize * 12 + 4;
        let data_off = 8 + ifd_len;
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II");
        tiff.extend_from_slice(&42u16.to_le_bytes());
        tiff.extend_from_slice(&8u32.to_le_bytes());
        tiff.extend_from_slice(&count.to_le_bytes());
        let entry = |t: &mut Vec<u8>, tag: u16, typ: u16, cnt: u32, val: u32| {
            t.extend_from_slice(&tag.to_le_bytes());
            t.extend_from_slice(&typ.to_le_bytes());
            t.extend_from_slice(&cnt.to_le_bytes());
            t.extend_from_slice(&val.to_le_bytes());
        };
        // Inline SHORT value sits in the low 2 bytes of the 4-byte field.
        entry(&mut tiff, 0x0103, 3, 1, 6);
        entry(&mut tiff, 0x0100, 3, 1, 1600);
        entry(&mut tiff, 0x0101, 3, 1, 1000);
        entry(&mut tiff, 0x0111, 4, 1, data_off as u32);
        entry(&mut tiff, 0x0117, 4, 1, jpeg.len() as u32);
        entry(&mut tiff, 0x0112, 3, 1, 6);
        tiff.extend_from_slice(&0u32.to_le_bytes()); // next IFD
        tiff.extend_from_slice(&jpeg);
        let path = temp_path("nef");
        fs::write(&path, &tiff).unwrap();
        let r = extract_preview(&path).unwrap();
        let _ = fs::remove_file(&path);
        assert_eq!(r.orientation, 6);
        assert!(r.jpeg.starts_with(&[0xFF, 0xD8]));
    }

    #[test]
    fn extracts_preview_from_raf_and_cr3_and_scanned_container() {
        let jpeg = minimal_jpeg(2000, 1500);

        // RAF: JPEG offset/length in the header at 0x54 / 0x58.
        let mut raf = vec![0u8; 0x80];
        raf[..16].copy_from_slice(b"FUJIFILMCCD-RAW ");
        let joff = raf.len() as u32;
        raf[0x54..0x58].copy_from_slice(&joff.to_be_bytes());
        raf[0x58..0x5C].copy_from_slice(&(jpeg.len() as u32).to_be_bytes());
        raf.extend_from_slice(&jpeg);
        let p = temp_path("raf");
        fs::write(&p, &raf).unwrap();
        let r = extract_preview(&p).unwrap();
        let _ = fs::remove_file(&p);
        assert_eq!(r.jpeg.len(), jpeg.len());

        // CR3: ftyp(crx) + PRVW box containing a JPEG payload.
        let mut cr3 = Vec::new();
        cr3.extend_from_slice(&16u32.to_be_bytes());
        cr3.extend_from_slice(b"ftyp");
        cr3.extend_from_slice(b"crx ");
        cr3.extend_from_slice(&0u32.to_be_bytes());
        let box_size = (8 + jpeg.len()) as u32;
        cr3.extend_from_slice(&box_size.to_be_bytes());
        cr3.extend_from_slice(b"PRVW");
        cr3.extend_from_slice(&jpeg);
        let p = temp_path("cr3");
        fs::write(&p, &cr3).unwrap();
        let r = extract_preview(&p).unwrap();
        let _ = fs::remove_file(&p);
        assert_eq!(r.jpeg.len(), jpeg.len());

        // Unknown container (CRW/MRW/X3F style): generic scan finds the JPEG.
        let mut blob = vec![0x5Au8; 40];
        blob[0] = 0x00;
        blob[1] = b'M';
        blob[2] = b'R';
        blob[3] = b'M';
        blob.extend_from_slice(&jpeg);
        blob.extend_from_slice(&[0u8; 32]);
        let p = temp_path("mrw");
        fs::write(&p, &blob).unwrap();
        let r = extract_preview(&p).unwrap();
        let _ = fs::remove_file(&p);
        assert_eq!(r.jpeg.len(), jpeg.len());
    }

    #[test]
    fn rejects_files_without_usable_preview() {
        let p = temp_path("cr2");
        fs::write(&p, b"not a raw file at all").unwrap();
        assert!(extract_preview(&p).is_err());
        let _ = fs::remove_file(&p);
        assert!(is_raw_path(Path::new("IMG_0001.CR3")));
        assert!(is_raw_path(Path::new("DSC_0001.NEF")));
        assert!(!is_raw_path(Path::new("video.mp4")));
    }
}
