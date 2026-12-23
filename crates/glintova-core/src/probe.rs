// SPDX-License-Identifier: GPL-3.0-or-later
//! Lightweight container-header duration probe for playlist rows.
//!
//! Only reads a few header/tail bytes (no decoding, no mpv core), so it is
//! cheap enough to fill in the duration column of a whole folder of files in
//! the background. Supported containers: MP4/MOV/M4A/3GP (`moov/mvhd`),
//! Matroska / WebM (`Segment/Info`, including unknown-size Segment), WAV
//! (`fmt `/`data`), FLAC (`STREAMINFO`), MP3 (`Xing`/`Info` header or CBR
//! estimate), Ogg Vorbis / Opus (last page granule position), AVI (`avih`),
//! FLV (AMF0 `onMetaData` duration) and ASF / WMV (File Properties object).
//! Anything else returns `None` and the UI shows `--:--`.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub fn probe_duration(path: &Path) -> Option<f64> {
    let mut f = File::open(path).ok()?;
    let mut head = [0u8; 16];
    let n = f.read(&mut head).ok()?;
    if n < 12 {
        return None;
    }
    let d = if &head[0..4] == b"RIFF" {
        if &head[8..12] == b"AVI " {
            avi_duration(&mut f)
        } else {
            wav_duration(&mut f)
        }
    } else if head[0..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        mkv_duration(&mut f)
    } else if &head[0..4] == b"fLaC" {
        flac_duration(&mut f)
    } else if &head[0..4] == b"OggS" {
        ogg_duration(&mut f)
    } else if &head[0..3] == b"FLV" && head[3] == 1 {
        flv_duration(&mut f)
    } else if head == ASF_HEADER_GUID {
        asf_duration(&mut f)
    } else if &head[0..3] == b"ID3" || (head[0] == 0xFF && (head[1] & 0xE0) == 0xE0) {
        mp3_duration(&mut f)
    } else if matches!(
        &head[4..8],
        b"ftyp" | b"moov" | b"mdat" | b"free" | b"wide" | b"skip" | b"pnot"
    ) {
        mp4_duration(&mut f)
    } else {
        None
    };
    d.filter(|v| v.is_finite() && *v > 0.0)
}

fn be_u32(b: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(..4)?.try_into().ok()?))
}
fn be_u64(b: &[u8]) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(..8)?.try_into().ok()?))
}
fn le_u32(b: &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(..4)?.try_into().ok()?))
}

fn find_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

// ---- ISO BMFF (mp4 / mov / m4a / 3gp) --------------------------------------

fn mp4_duration(f: &mut File) -> Option<f64> {
    let len = f.metadata().ok()?.len();
    let mut pos: u64 = 0;
    let mut steps = 0;
    while pos + 8 <= len && steps < 256 {
        steps += 1;
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h[..8]).ok()?;
        let mut size = be_u32(&h[0..4])? as u64;
        let typ: [u8; 4] = h[4..8].try_into().ok()?;
        let mut hdr: u64 = 8;
        if size == 1 {
            f.read_exact(&mut h[8..16]).ok()?;
            size = be_u64(&h[8..16])?;
            hdr = 16;
        } else if size == 0 {
            size = len - pos;
        }
        if size < hdr {
            return None;
        }
        if &typ == b"moov" {
            return mp4_moov_duration(f, pos + hdr, size - hdr);
        }
        pos = pos.checked_add(size)?;
    }
    None
}

fn mp4_moov_duration(f: &mut File, start: u64, len: u64) -> Option<f64> {
    let mut off: u64 = 0;
    let mut steps = 0;
    while off + 8 <= len && steps < 256 {
        steps += 1;
        f.seek(SeekFrom::Start(start + off)).ok()?;
        let mut h = [0u8; 8];
        f.read_exact(&mut h).ok()?;
        let size = be_u32(&h[0..4])? as u64;
        if size < 8 {
            return None;
        }
        if &h[4..8] == b"mvhd" {
            let mut b = [0u8; 40];
            let n = f.read(&mut b).ok()?;
            let version = b[0];
            let (timescale, duration) = if version == 1 {
                (be_u32(b.get(20..24)?)? as f64, be_u64(b.get(24..32)?)? as f64)
            } else {
                if n < 20 {
                    return None;
                }
                (be_u32(b.get(12..16)?)? as f64, be_u32(b.get(16..20)?)? as f64)
            };
            if timescale > 0.0 {
                return Some(duration / timescale);
            }
            return None;
        }
        off = off.checked_add(size)?;
    }
    None
}

// ---- WAV -------------------------------------------------------------------

fn wav_duration(f: &mut File) -> Option<f64> {
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(12)).ok()?;
    let mut pos: u64 = 12;
    let mut byte_rate: Option<f64> = None;
    let mut steps = 0;
    while pos + 8 <= len && steps < 64 {
        steps += 1;
        let mut h = [0u8; 8];
        f.read_exact(&mut h).ok()?;
        let size = le_u32(&h[4..8])? as u64;
        if &h[0..4] == b"fmt " {
            let mut fmt = [0u8; 16];
            let n = f.read(&mut fmt).ok()?;
            if n >= 12 {
                byte_rate = le_u32(&fmt[8..12]).map(|v| v as f64);
            }
        } else if &h[0..4] == b"data" {
            if let Some(br) = byte_rate {
                if br > 0.0 {
                    let dsize = if size == 0 || size == u32::MAX as u64 { len.saturating_sub(pos + 8) } else { size };
                    return Some(dsize as f64 / br);
                }
            }
            return None;
        }
        // chunk data is word-aligned
        let skip = size + (size & 1);
        pos = pos.checked_add(8)?.checked_add(skip)?;
        f.seek(SeekFrom::Start(pos)).ok()?;
    }
    None
}

// ---- FLAC ------------------------------------------------------------------

fn flac_duration(f: &mut File) -> Option<f64> {
    f.seek(SeekFrom::Start(4)).ok()?;
    let mut hdr = [0u8; 4];
    f.read_exact(&mut hdr).ok()?;
    let block_type = hdr[0] & 0x7F;
    let block_len = ((hdr[1] as usize) << 16) | ((hdr[2] as usize) << 8) | hdr[3] as usize;
    if block_type != 0 || block_len < 18 {
        return None;
    }
    let mut b = [0u8; 18];
    f.read_exact(&mut b).ok()?;
    // STREAMINFO: bytes 10..18 hold sample rate (20 bits) + channels (3) + bps (5) + total samples (36)
    let x = u64::from_be_bytes(b[10..18].try_into().ok()?);
    let sample_rate = (x >> 44) & 0xF_FFFF;
    let total = x & 0xF_FFFF_FFFF;
    if sample_rate == 0 || total == 0 {
        return None;
    }
    Some(total as f64 / sample_rate as f64)
}

// ---- MP3 -------------------------------------------------------------------

fn mp3_duration(f: &mut File) -> Option<f64> {
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(0)).ok()?;
    let mut id3 = [0u8; 10];
    f.read_exact(&mut id3).ok()?;
    let mut pos: u64 = 0;
    if &id3[0..3] == b"ID3" {
        // ID3v2 header: synchsafe size; 10 extra bytes when a footer is present.
        let size = ((id3[6] as u64 & 0x7F) << 21)
            | ((id3[7] as u64 & 0x7F) << 14)
            | ((id3[8] as u64 & 0x7F) << 7)
            | (id3[9] as u64 & 0x7F);
        pos = 10 + size + if id3[5] & 0x10 != 0 { 10 } else { 0 };
    }
    if pos + 4 > len {
        return None;
    }
    f.seek(SeekFrom::Start(pos)).ok()?;
    let mut h = [0u8; 4];
    f.read_exact(&mut h).ok()?;
    if h[0] != 0xFF || (h[1] & 0xE0) != 0xE0 {
        return None;
    }
    let ver = (h[1] >> 3) & 0x03; // 3 = MPEG1, 2 = MPEG2, 0 = MPEG2.5
    let layer = (h[1] >> 1) & 0x03; // 3 = I, 2 = II, 1 = III
    if ver == 1 || layer == 0 {
        return None;
    }
    let br_idx = ((h[2] >> 4) & 0x0F) as usize;
    let sr_idx = ((h[2] >> 2) & 0x03) as usize;
    let channel_mode = (h[3] >> 6) & 0x03;
    if br_idx == 0 || br_idx == 15 || sr_idx == 3 {
        return None;
    }
    let mpeg1 = ver == 3;
    const L1_V1: [u32; 16] = [0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448, 0];
    const L2_V1: [u32; 16] = [0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 0];
    const L3_V1: [u32; 16] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0];
    const L1_V2: [u32; 16] = [0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256, 0];
    const L23_V2: [u32; 16] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0];
    let bitrate_kbps = if mpeg1 {
        match layer {
            3 => L1_V1[br_idx],
            2 => L2_V1[br_idx],
            _ => L3_V1[br_idx],
        }
    } else if layer == 3 {
        L1_V2[br_idx]
    } else {
        L23_V2[br_idx]
    };
    if bitrate_kbps == 0 {
        return None;
    }
    let sample_rate: u32 = match ver {
        3 => [44100, 48000, 32000][sr_idx],
        2 => [22050, 24000, 16000][sr_idx],
        _ => [11025, 12000, 8000][sr_idx],
    };
    let samples_per_frame: u32 = match layer {
        3 => 384,
        2 => 1152,
        _ => if mpeg1 { 1152 } else { 576 },
    };

    // Xing / Info VBR header sits after the side information block.
    let side_info: u64 = if mpeg1 {
        if channel_mode == 3 { 17 } else { 32 }
    } else if channel_mode == 3 {
        9
    } else {
        17
    };
    let xing_off = pos + 4 + side_info;
    if xing_off + 12 <= len {
        let mut x = [0u8; 12];
        if f.seek(SeekFrom::Start(xing_off)).is_ok() && f.read_exact(&mut x).is_ok()
            && (&x[0..4] == b"Xing" || &x[0..4] == b"Info")
        {
            let flags = be_u32(&x[4..8])?;
            if flags & 0x01 != 0 {
                let frames = be_u32(&x[8..12])? as f64;
                if frames > 0.0 {
                    return Some(frames * samples_per_frame as f64 / sample_rate as f64);
                }
            }
        }
    }

    // CBR estimate from the first frame's bitrate.
    let audio_bytes = len.saturating_sub(pos) as f64;
    Some(audio_bytes * 8.0 / (bitrate_kbps as f64 * 1000.0))
}

// ---- Ogg (Vorbis / Opus) ---------------------------------------------------

fn ogg_duration(f: &mut File) -> Option<f64> {
    let len = f.metadata().ok()?.len();
    let mut head = vec![0u8; len.min(512) as usize];
    f.seek(SeekFrom::Start(0)).ok()?;
    let hn = f.read(&mut head).ok()?;
    head.truncate(hn);
    let (rate, preskip): (f64, f64) = if let Some(i) = find_bytes(&head, b"OpusHead") {
        let pre = u16::from_le_bytes(head.get(i + 10..i + 12)?.try_into().ok()?);
        (48000.0, pre as f64)
    } else {
        let i = find_bytes(&head, b"\x01vorbis")?;
        let r = le_u32(head.get(i + 12..i + 16)?)?;
        (r as f64, 0.0)
    };
    if rate <= 0.0 {
        return None;
    }
    // The last Ogg page's granule position is the total PCM sample count.
    let tail_len = len.min(65_536) as usize;
    let mut tail = vec![0u8; tail_len];
    f.seek(SeekFrom::Start(len - tail_len as u64)).ok()?;
    let tn = f.read(&mut tail).ok()?;
    tail.truncate(tn);
    if tail.len() < 14 {
        return None;
    }
    let mut granule: Option<u64> = None;
    for i in (0..=tail.len() - 14).rev() {
        if &tail[i..i + 4] == b"OggS" && tail[i + 4] == 0 {
            let g = u64::from_le_bytes(tail[i + 6..i + 14].try_into().ok()?);
            if g != u64::MAX {
                granule = Some(g);
                break;
            }
        }
    }
    let g = granule? as f64;
    Some((g - preskip) / rate)
}

// ---- AVI -------------------------------------------------------------------

fn avi_duration(f: &mut File) -> Option<f64> {
    let len = f.metadata().ok()?.len();
    let mut pos: u64 = 12;
    let mut steps = 0;
    while pos + 12 <= len && steps < 128 {
        steps += 1;
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut h = [0u8; 12];
        f.read_exact(&mut h).ok()?;
        let size = le_u32(&h[4..8])? as u64;
        if &h[0..4] == b"LIST" && &h[8..12] == b"hdrl" {
            let body_start = pos + 12;
            let body_len = size.saturating_sub(4).min(len.saturating_sub(body_start));
            return avi_hdrl_duration(f, body_start, body_len);
        }
        pos = pos.checked_add(8)?.checked_add(size + (size & 1))?;
    }
    None
}

fn avi_hdrl_duration(f: &mut File, start: u64, len: u64) -> Option<f64> {
    let mut off: u64 = 0;
    let mut steps = 0;
    while off + 8 <= len && steps < 64 {
        steps += 1;
        f.seek(SeekFrom::Start(start + off)).ok()?;
        let mut h = [0u8; 8];
        f.read_exact(&mut h).ok()?;
        let size = le_u32(&h[4..8])? as u64;
        if &h[0..4] == b"avih" {
            let mut b = [0u8; 24];
            let n = f.read(&mut b).ok()?;
            if n < 20 {
                return None;
            }
            let us_per_frame = le_u32(&b[0..4])? as f64;
            let total_frames = le_u32(&b[16..20])? as f64;
            if us_per_frame <= 0.0 || total_frames <= 0.0 {
                return None;
            }
            return Some(us_per_frame * total_frames / 1e6);
        }
        off = off.checked_add(8)?.checked_add(size + (size & 1))?;
    }
    None
}

// ---- Matroska / WebM -------------------------------------------------------

struct Ebml<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Ebml<'a> {
    /// Element ID: keeps the length-marker bits.
    fn id(&mut self) -> Option<u64> {
        let first = *self.b.get(self.i)?;
        let len = if first & 0x80 != 0 {
            1
        } else if first & 0x40 != 0 {
            2
        } else if first & 0x20 != 0 {
            3
        } else if first & 0x10 != 0 {
            4
        } else {
            return None;
        };
        let mut v: u64 = 0;
        for k in 0..len {
            v = (v << 8) | *self.b.get(self.i + k)? as u64;
        }
        self.i += len;
        Some(v)
    }
    /// Element size (strips the marker bit). `None` = unknown size.
    fn size(&mut self) -> Option<Option<u64>> {
        let first = *self.b.get(self.i)?;
        let len = first.leading_zeros() as usize + 1;
        if len > 8 {
            return None;
        }
        let mut v: u64 = (first as u64) & ((1u64 << (8 - len)) - 1);
        for k in 1..len {
            v = (v << 8) | *self.b.get(self.i + k)? as u64;
        }
        self.i += len;
        let all_ones = (1u64 << (7 * len)) - 1;
        Some(if v == all_ones { None } else { Some(v) })
    }
}

fn mkv_duration(f: &mut File) -> Option<f64> {
    // The EBML header and the Segment's first children (SeekHead, Info) sit in
    // the first few hundred KB in every practical file.
    f.seek(SeekFrom::Start(0)).ok()?;
    let mut buf = vec![0u8; 1 << 20];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);
    let mut e = Ebml { b: &buf, i: 0 };
    while e.i + 4 < e.b.len() {
        let id = e.id()?;
        let sz = e.size()?;
        if id == 0x1853_8067 {
            // Segment: children start right here. A live WebM recording often
            // has an unknown (all-ones) Segment size — scan to the buffer end.
            let end = match sz {
                Some(s) => e.i.saturating_add(usize::try_from(s).ok()?).min(e.b.len()),
                None => e.b.len(),
            };
            return mkv_info(&buf[e.i..end]);
        }
        e.i = e.i.checked_add(usize::try_from(sz?).ok()?)?;
    }
    None
}

fn mkv_info(seg: &[u8]) -> Option<f64> {
    let mut e = Ebml { b: seg, i: 0 };
    while e.i + 4 < e.b.len() {
        let id = e.id()?;
        let sz = e.size()?;
        if id == 0x1549_A966 {
            // Info (unknown size = rest of the segment)
            let body_end = match sz {
                Some(s) => e.i.saturating_add(usize::try_from(s).ok()?).min(seg.len()),
                None => seg.len(),
            };
            let body = seg.get(e.i..body_end)?;
            let mut ie = Ebml { b: body, i: 0 };
            let mut scale: f64 = 1_000_000.0;
            let mut dur: Option<f64> = None;
            while ie.i + 2 < ie.b.len() {
                let cid = ie.id()?;
                let Some(Some(csz)) = ie.size() else { break };
                let csz = usize::try_from(csz).ok()?;
                let data = ie.b.get(ie.i..ie.i + csz)?;
                match cid {
                    0x002A_D7B1 => {
                        let mut v: u64 = 0;
                        for &x in data.iter().take(8) {
                            v = (v << 8) | x as u64;
                        }
                        if v > 0 {
                            scale = v as f64;
                        }
                    }
                    0x4489 => {
                        if data.len() == 4 {
                            dur = Some(f32::from_be_bytes(data.try_into().ok()?) as f64);
                        } else if data.len() == 8 {
                            dur = Some(f64::from_be_bytes(data.try_into().ok()?));
                        }
                    }
                    _ => {}
                }
                ie.i += csz;
            }
            return dur.map(|d| d * scale / 1e9);
        }
        e.i += usize::try_from(sz.unwrap_or(0)).ok()?;
    }
    None
}

// ---- FLV -------------------------------------------------------------------

/// Read one AMF0 u16/u32 big-endian field and advance the cursor.
fn amf_read<const N: usize>(data: &[u8], i: &mut usize) -> Option<[u8; N]> {
    let raw = data.get(*i..i.checked_add(N)?)?.try_into().ok()?;
    *i += N;
    Some(raw)
}

/// Find `duration` in an AMF0 `onMetaData` script tag payload.
fn amf_metadata_duration(data: &[u8]) -> Option<f64> {
    let mut i = 0usize;
    if *data.get(i)? != 0x02 {
        return None;
    }
    i += 1;
    let n = u16::from_be_bytes(amf_read::<2>(data, &mut i)?) as usize;
    let name = data.get(i..i.checked_add(n)?)?;
    i += n;
    if name != b"onMetaData" {
        return None;
    }
    let marker = *data.get(i)?;
    i += 1;
    if marker == 0x08 {
        // ECMA array: followed by an advisory element count.
        let _ = amf_read::<4>(data, &mut i)?;
    } else if marker != 0x03 {
        return None;
    }
    loop {
        if *data.get(i)? == 0x09 {
            return None; // object-end marker
        }
        let klen = u16::from_be_bytes(amf_read::<2>(data, &mut i)?) as usize;
        let key = data.get(i..i.checked_add(klen)?)?;
        i += klen;
        let vtype = *data.get(i)?;
        i += 1;
        match vtype {
            0x00 => {
                let raw = amf_read::<8>(data, &mut i)?;
                if key == b"duration" {
                    return Some(f64::from_be_bytes(raw));
                }
            }
            0x01 => {
                i += 1;
            }
            0x02 => {
                let l = u16::from_be_bytes(amf_read::<2>(data, &mut i)?) as usize;
                i += l;
            }
            // Other AMF0 types (nested objects, arrays, dates…) are not worth
            // parsing: encoders put `duration` among the leading numbers.
            _ => return None,
        }
    }
}

fn flv_duration(f: &mut File) -> Option<f64> {
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(0)).ok()?;
    let mut h = [0u8; 9];
    f.read_exact(&mut h).ok()?;
    let data_offset = be_u32(&h[5..9])? as u64;
    let mut pos = data_offset.checked_add(4)?; // skip PreviousTagSize0
    let mut steps = 0;
    while pos + 11 <= len && steps < 64 {
        steps += 1;
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut th = [0u8; 11];
        f.read_exact(&mut th).ok()?;
        let tag_type = th[0] & 0x1F;
        let data_size = ((th[1] as u64) << 16) | ((th[2] as u64) << 8) | th[3] as u64;
        if pos.checked_add(11 + data_size)? > len {
            return None;
        }
        if tag_type == 18 && data_size > 0 && data_size <= 64 * 1024 {
            let mut data = vec![0u8; data_size as usize];
            f.read_exact(&mut data).ok()?;
            if let Some(d) = amf_metadata_duration(&data) {
                return Some(d);
            }
        }
        pos = pos.checked_add(11 + data_size + 4)?; // tag header + data + PreviousTagSize
    }
    None
}

// ---- ASF / WMV -------------------------------------------------------------

const ASF_HEADER_GUID: [u8; 16] = [
    0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C,
];
const ASF_FILE_PROPERTIES_GUID: [u8; 16] = [
    0xA1, 0xDC, 0xAB, 0x8C, 0x47, 0xA9, 0xCF, 0x11, 0x8E, 0xE4, 0x00, 0xC0, 0x0C, 0x20, 0x53, 0x65,
];

fn asf_duration(f: &mut File) -> Option<f64> {
    let len = f.metadata().ok()?.len();
    // Header object: GUID(16) + size(8) + object count(4) + reserved(2).
    let mut pos: u64 = 30;
    let mut steps = 0;
    while pos + 24 <= len && steps < 64 {
        steps += 1;
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut h = [0u8; 24];
        f.read_exact(&mut h).ok()?;
        let size = u64::from_le_bytes(h[16..24].try_into().ok()?);
        if size < 24 {
            return None;
        }
        if h[0..16] == ASF_FILE_PROPERTIES_GUID {
            // File ID(16) File Size(8) Creation(8) Packets(8) Play Duration(8)
            // Send Duration(8) Preroll(8ms) …
            let mut d = [0u8; 64];
            f.read_exact(&mut d).ok()?;
            let play = u64::from_le_bytes(d[40..48].try_into().ok()?) as f64 / 1e7;
            let preroll = u64::from_le_bytes(d[56..64].try_into().ok()?) as f64 / 1000.0;
            // Play Duration includes the preroll buffer.
            return Some(play - preroll);
        }
        pos = pos.checked_add(size)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    static SEQ: AtomicU32 = AtomicU32::new(0);

    fn probe_bytes(ext: &str, data: &[u8]) -> Option<f64> {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let p: PathBuf = std::env::temp_dir()
            .join(format!("glintova-probe-{}-{}.{ext}", std::process::id(), n));
        std::fs::write(&p, data).unwrap();
        let d = probe_duration(&p);
        let _ = std::fs::remove_file(&p);
        d
    }

    fn assert_secs(got: Option<f64>, want: f64) {
        let got = got.expect("probe returned None");
        assert!((got - want).abs() < 1e-3, "got {got}, want {want}");
    }

    #[test]
    fn missing_and_garbage_files() {
        assert!(probe_duration(Path::new("Z:/definitely/does/not/exist.mp4")).is_none());
        assert!(probe_bytes("bin", b"not a media file at all").is_none());
        assert!(probe_bytes("bin", b"").is_none());
    }

    #[test]
    fn wav_16bit_mono_1s() {
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36u32 + 16000).to_le_bytes());
        w.extend_from_slice(b"WAVE");
        w.extend_from_slice(b"fmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes()); // PCM
        w.extend_from_slice(&1u16.to_le_bytes()); // mono
        w.extend_from_slice(&8000u32.to_le_bytes()); // sample rate
        w.extend_from_slice(&16000u32.to_le_bytes()); // byte rate
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&16000u32.to_le_bytes());
        w.extend(std::iter::repeat_n(0u8, 16000));
        assert_secs(probe_bytes("wav", &w), 1.0);
    }

    #[test]
    fn flac_streaminfo_2s() {
        let mut b = Vec::new();
        b.extend_from_slice(b"fLaC");
        b.push(0x80); // last metadata block, type 0 (STREAMINFO)
        b.extend_from_slice(&[0, 0, 34]);
        let mut si = vec![0u8; 34];
        let x: u64 = (44100u64 << 44) | ((2 - 1) << 41) | ((16 - 1) << 36) | 88200;
        si[10..18].copy_from_slice(&x.to_be_bytes());
        b.extend_from_slice(&si);
        assert_secs(probe_bytes("flac", &b), 2.0);
    }

    fn bbox(typ: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut v = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(typ);
        v.extend_from_slice(payload);
        v
    }

    #[test]
    fn mp4_mvhd_5s() {
        let mut mvhd = vec![0u8; 100];
        mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes()); // timescale
        mvhd[16..20].copy_from_slice(&5000u32.to_be_bytes()); // duration
        let moov = bbox(b"moov", &bbox(b"mvhd", &mvhd));
        let ftyp = bbox(b"ftyp", b"isom\0\0\0\0isom");
        let mut data = ftyp;
        data.extend_from_slice(&moov);
        assert_secs(probe_bytes("mp4", &data), 5.0);
    }

    /// MPEG1 Layer III 128 kbps 44.1 kHz frame header.
    const MP3_HDR: [u8; 4] = [0xFF, 0xFB, 0x90, 0x00];

    #[test]
    fn mp3_cbr_estimate() {
        let mut d = MP3_HDR.to_vec();
        d.extend(std::iter::repeat_n(0u8, 4166));
        let want = d.len() as f64 * 8.0 / 128_000.0;
        assert_secs(probe_bytes("mp3", &d), want);
    }

    #[test]
    fn mp3_skips_id3_and_reads_xing_frames() {
        let mut d = Vec::new();
        d.extend_from_slice(b"ID3");
        d.extend_from_slice(&[4, 0, 0]); // version 2.4, no flags
        d.extend_from_slice(&[0, 0, 0, 10]); // synchsafe size = 10
        d.extend(std::iter::repeat_n(0u8, 10)); // tag body
        let audio_start = d.len();
        d.extend_from_slice(&MP3_HDR);
        d.extend(std::iter::repeat_n(0u8, 32)); // stereo side info
        d.extend_from_slice(b"Xing");
        d.extend_from_slice(&1u32.to_be_bytes()); // frames flag
        d.extend_from_slice(&100u32.to_be_bytes());
        d.extend(std::iter::repeat_n(0u8, 64));
        assert!(d.len() > audio_start);
        assert_secs(probe_bytes("mp3", &d), 100.0 * 1152.0 / 44100.0);
    }

    fn ogg_page(granule: u64, header_type: u8, payload: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(b"OggS");
        v.push(0);
        v.push(header_type);
        v.extend_from_slice(&granule.to_le_bytes());
        v.extend_from_slice(&1u32.to_le_bytes()); // serial
        v.extend_from_slice(&1u32.to_le_bytes()); // sequence
        v.extend_from_slice(&0u32.to_le_bytes()); // crc (not checked by the probe)
        v.push(1);
        v.push(payload.len() as u8);
        v.extend_from_slice(payload);
        v
    }

    #[test]
    fn ogg_opus_granule_minus_preskip() {
        let mut oh = Vec::new();
        oh.extend_from_slice(b"OpusHead");
        oh.push(1); // version
        oh.push(2); // channels
        oh.extend_from_slice(&312u16.to_le_bytes()); // pre-skip
        oh.extend_from_slice(&48000u32.to_le_bytes());
        oh.extend_from_slice(&0u16.to_le_bytes());
        oh.push(0);
        let mut d = ogg_page(0, 2, &oh);
        d.extend_from_slice(&[0u8; 4096]);
        d.extend_from_slice(&ogg_page(48000 + 312, 4, &[]));
        assert_secs(probe_bytes("opus", &d), 1.0);
    }

    #[test]
    fn ogg_vorbis_granule() {
        let mut vh = Vec::new();
        vh.push(0x01);
        vh.extend_from_slice(b"vorbis");
        vh.extend_from_slice(&0u32.to_le_bytes()); // version
        vh.push(2); // channels
        vh.extend_from_slice(&44100u32.to_le_bytes()); // sample rate
        vh.extend_from_slice(&[0u8; 16]);
        let mut d = ogg_page(0, 2, &vh);
        d.extend_from_slice(&ogg_page(88200, 4, &[]));
        assert_secs(probe_bytes("ogg", &d), 2.0);
    }

    fn mkv_bytes(unknown_segment_size: bool) -> Vec<u8> {
        let mut d = Vec::new();
        // EBML header: id + 1-byte size (4) + 4 payload bytes
        d.extend_from_slice(&[0x1A, 0x45, 0xDF, 0xA3, 0x84, 0, 0, 0, 0]);
        // Segment
        d.extend_from_slice(&[0x18, 0x53, 0x80, 0x67]);
        if unknown_segment_size {
            d.extend_from_slice(&[0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        } else {
            d.push(0x80 | 23); // known size: Info element is 23 bytes total
        }
        // Info element: 4 id bytes + 1 size byte + payload
        let mut info = Vec::new();
        // TimecodeScale = 1_000_000
        info.extend_from_slice(&[0x2A, 0xD7, 0xB1, 0x83, 0x0F, 0x42, 0x40]);
        // Duration = 2000.0 (f64 BE)
        info.extend_from_slice(&[0x44, 0x89, 0x88]);
        info.extend_from_slice(&2000.0f64.to_be_bytes());
        d.extend_from_slice(&[0x15, 0x49, 0xA9, 0x66, 0x80 | info.len() as u8]);
        d.extend_from_slice(&info);
        d
    }

    #[test]
    fn mkv_known_segment_size() {
        assert_secs(probe_bytes("mkv", &mkv_bytes(false)), 2.0);
    }

    #[test]
    fn mkv_unknown_segment_size() {
        assert_secs(probe_bytes("webm", &mkv_bytes(true)), 2.0);
    }

    #[test]
    fn avi_avih_duration() {
        let mut avih = vec![0u8; 56];
        avih[0..4].copy_from_slice(&40000u32.to_le_bytes()); // us per frame (25 fps)
        avih[16..20].copy_from_slice(&50u32.to_le_bytes()); // total frames
        let hdrl_len: u32 = 4 + 8 + 56;
        let mut d = Vec::new();
        d.extend_from_slice(b"RIFF");
        d.extend_from_slice(&(4 + 8 + hdrl_len).to_le_bytes());
        d.extend_from_slice(b"AVI ");
        d.extend_from_slice(b"LIST");
        d.extend_from_slice(&hdrl_len.to_le_bytes());
        d.extend_from_slice(b"hdrl");
        d.extend_from_slice(b"avih");
        d.extend_from_slice(&56u32.to_le_bytes());
        d.extend_from_slice(&avih);
        assert_secs(probe_bytes("avi", &d), 2.0);
    }

    #[test]
    fn flv_onmetadata_duration() {
        let mut payload = vec![0x02, 0x00, 0x0A];
        payload.extend_from_slice(b"onMetaData");
        payload.push(0x08); // ECMA array
        payload.extend_from_slice(&2u32.to_be_bytes());
        payload.extend_from_slice(&[0x00, 0x05]);
        payload.extend_from_slice(b"width");
        payload.push(0x00); // number
        payload.extend_from_slice(&640.0f64.to_be_bytes());
        payload.extend_from_slice(&[0x00, 0x08]);
        payload.extend_from_slice(b"duration");
        payload.push(0x00);
        payload.extend_from_slice(&12.5f64.to_be_bytes());
        payload.extend_from_slice(&[0x00, 0x00, 0x09]);
        let mut d = Vec::new();
        d.extend_from_slice(b"FLV");
        d.extend_from_slice(&[1, 0x05]);
        d.extend_from_slice(&9u32.to_be_bytes());
        d.extend_from_slice(&0u32.to_be_bytes()); // PreviousTagSize0
        d.push(18); // script tag
        let sz = payload.len() as u32;
        d.extend_from_slice(&[(sz >> 16) as u8, (sz >> 8) as u8, sz as u8]);
        d.extend_from_slice(&[0, 0, 0, 0]); // timestamp + ext
        d.extend_from_slice(&[0, 0, 0]); // stream id
        d.extend_from_slice(&payload);
        d.extend_from_slice(&(11 + sz).to_be_bytes());
        assert_secs(probe_bytes("flv", &d), 12.5);
    }

    #[test]
    fn asf_wmv_file_properties_duration() {
        let mut d = Vec::new();
        d.extend_from_slice(&ASF_HEADER_GUID);
        d.extend_from_slice(&(30u64 + 24 + 104).to_le_bytes()); // header object size
        d.extend_from_slice(&1u32.to_le_bytes());
        d.extend_from_slice(&[0x01, 0x02]); // reserved
        d.extend_from_slice(&ASF_FILE_PROPERTIES_GUID);
        d.extend_from_slice(&128u64.to_le_bytes()); // object size incl. 24-byte header
        let mut prop = [0u8; 104];
        prop[40..48].copy_from_slice(&80_000_000u64.to_le_bytes()); // play 8.0 s
        prop[56..64].copy_from_slice(&500u64.to_le_bytes()); // preroll 500 ms
        d.extend_from_slice(&prop);
        assert_secs(probe_bytes("wmv", &d), 7.5);
    }
}
