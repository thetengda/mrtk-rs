//! fidelity: src/clas/mrtk_clas_l6seq.c — CLAS L6 channels from several L6 frame
//! files (post-processing #373). Files of one transmit pattern form one channel;
//! ordering comes from the ST1 epochs in the CSSR data, read without the CSSR
//! decoder (fixed header bit positions).

use crate::bytestream::getbitu;
use crate::l6::{l6_parse_header, L6Header, L6Service, L6_FRAME_LEN};
use std::io::{Read, Seek, SeekFrom};

const ST1_BIT: usize = 49;
const WEEKSEC: f64 = 604800.0;
const CSSR_MSGNUM: u64 = 4073;
const CSSR_TYPE_MASK: u64 = 1;
const L6_PREAMBLE: u32 = 0x1ACFFC1D;
pub const CLAS_L6SEQ_MAXFILE: usize = 16;

#[derive(Clone, Copy, Default)]
pub struct L6Blk {
    pub off: i64,
    pub t: f64,
    pub nfrm: i32,
}

#[derive(Default)]
pub struct L6File {
    pub path: String,
    pub prn: i32,
    pub ptn: i32,
    pub size: i64,
    pub nlead: i32,
    pub st1off: i64,
    pub blk: Vec<L6Blk>,
}

/// fidelity: clas_l6_scan_file — same frame synchronization as input_cssr so the
/// block offsets fall on the frames the decoder sees
pub fn clas_l6_scan_file(path: &str) -> Option<L6File> {
    let mut f = L6File {
        path: path.to_string(),
        prn: -1,
        ptn: -1,
        ..Default::default()
    };
    let data = std::fs::read(path).ok()?;
    let mut pos: i64 = 0;
    let mut fstart: i64 = 0;
    let mut wrap = 0.0f64;
    let mut nb = 0usize;
    let mut fr = [0u8; L6_FRAME_LEN];
    let mut preamble: u32 = 0;
    for &byte in data.iter() {
        pos += 1;
        if nb == 0 {
            preamble = (preamble << 8) | byte as u32;
            if preamble != L6_PREAMBLE {
                continue;
            }
            preamble = 0;
            fstart = pos - 4;
            fr[0] = (L6_PREAMBLE >> 24) as u8;
            fr[1] = ((L6_PREAMBLE >> 16) & 0xff) as u8;
            fr[2] = ((L6_PREAMBLE >> 8) & 0xff) as u8;
            fr[3] = byte;
            nb = 4;
            continue;
        }
        fr[nb] = byte;
        nb += 1;
        if nb < L6_FRAME_LEN {
            continue;
        }
        nb = 0;
        if !f.blk.is_empty() {
            let n = f.blk.len();
            f.blk[n - 1].nfrm += 1;
        } else {
            f.nlead += 1;
        }
        let mut hdr = L6Header::default();
        l6_parse_header(&fr, &mut hdr);
        if hdr.svc != L6Service::Clas {
            continue;
        }
        if f.ptn < 0 {
            f.ptn = hdr.ptn as i32;
            f.prn = hdr.prn as i32;
        }
        if hdr.sf_ind == 0
            || getbitu(&fr, ST1_BIT, 12) != CSSR_MSGNUM
            || getbitu(&fr, ST1_BIT + 12, 4) != CSSR_TYPE_MASK
        {
            continue;
        }
        let tow = getbitu(&fr, ST1_BIT + 16, 20) as i32;
        if tow as f64 >= WEEKSEC {
            continue;
        }
        let mut t = tow as f64 + wrap;
        if !f.blk.is_empty() && t < f.blk[f.blk.len() - 1].t - WEEKSEC / 2.0 {
            wrap += WEEKSEC;
            t += WEEKSEC;
        }
        if !f.blk.is_empty() && t <= f.blk[f.blk.len() - 1].t {
            continue;
        }
        if !f.blk.is_empty() {
            let n = f.blk.len();
            // the ST1 frame, counted above, starts the new block
            f.blk[n - 1].nfrm -= 1;
        } else {
            f.nlead -= 1;
            f.st1off = fstart;
        }
        let off = if f.blk.is_empty() { 0 } else { fstart };
        f.blk.push(L6Blk { off, t, nfrm: 1 });
    }
    f.size = pos;
    Some(f)
}

#[derive(Clone, Copy, Default)]
pub struct L6Seg {
    pub file: usize,
    pub start: i64,
    pub end: i64,
}

pub struct L6Seq {
    pub path: Vec<String>,
    pub seg: Vec<L6Seg>,
    // seq_getc playback state
    fpfile: i32,
    fp: Option<std::fs::File>,
    pos: i64,
    iseg: usize,
    inseg: bool,
}

impl Clone for L6Seq {
    fn clone(&self) -> Self {
        // a cloned plan describes the same input sequence but has not consumed
        // it; playback state intentionally restarts at the first byte
        Self {
            path: self.path.clone(),
            seg: self.seg.clone(),
            ..Default::default()
        }
    }
}

impl Default for L6Seq {
    fn default() -> Self {
        // fidelity: fpfile starts at -1 — 0 would fake the first file already
        // open and its first segment would be skipped wholesale
        L6Seq {
            path: Vec::new(),
            seg: Vec::new(),
            fpfile: -1,
            fp: None,
            pos: 0,
            iseg: 0,
            inseg: false,
        }
    }
}

impl L6Seq {
    fn add_segment(&mut self, file: usize, start: i64, end: i64) {
        if start >= end {
            return;
        }
        if let Some(s) = self.seg.last_mut() {
            if s.file == file && s.end == start {
                s.end = end;
                return;
            }
        }
        self.seg.push(L6Seg { file, start, end });
    }

    /// fidelity: seq_getc — next byte of the assembled channel
    pub fn getc(&mut self) -> Option<u8> {
        while self.iseg < self.seg.len() {
            let s = self.seg[self.iseg];
            if self.fpfile != s.file as i32 {
                self.fp = std::fs::File::open(&self.path[s.file]).ok();
                self.fpfile = s.file as i32;
                self.pos = 0;
            }
            if self.fp.is_none() {
                self.iseg += 1;
                self.inseg = false;
                continue;
            }
            if !self.inseg {
                if self.pos != s.start
                    && self
                        .fp
                        .as_mut()?
                        .seek(SeekFrom::Start(s.start as u64))
                        .is_err()
                {
                    self.iseg += 1;
                    continue;
                }
                self.pos = s.start;
                self.inseg = true;
            }
            if self.pos >= s.end {
                self.iseg += 1;
                self.inseg = false;
                continue;
            }
            let mut b = [0u8; 1];
            match self.fp.as_mut()?.read(&mut b) {
                Ok(1) => {
                    self.pos += 1;
                    return Some(b[0]);
                }
                _ => {
                    self.iseg += 1;
                    self.inseg = false;
                    continue;
                }
            }
        }
        None
    }
}

/// fidelity: build_channel — one channel from the files in grp, staying on the
/// current file across overlaps and filling gaps from the others
fn build_channel(files: &[L6File], shift: &[f64], grp: &[usize], seq: &mut L6Seq) {
    let ng = grp.len();
    for &k in grp {
        seq.path.push(files[k].path.clone());
    }
    if ng == 1 {
        seq.add_segment(0, 0, files[grp[0]].size);
        return;
    }
    let mut idx = vec![0usize; ng];
    let mut cur: i32 = -1;
    let mut cov = 0.0f64;
    let mut started = false;
    loop {
        for k in 0..ng {
            let f = &files[grp[k]];
            while started
                && k as i32 != cur
                && idx[k] < f.blk.len()
                && f.blk[idx[k]].t + shift[grp[k]] < cov - 0.5
            {
                idx[k] += 1;
            }
        }
        let mut best: i32 = if cur >= 0 && idx[cur as usize] < files[grp[cur as usize]].blk.len() {
            cur
        } else {
            -1
        };
        for k in 0..ng {
            let f = &files[grp[k]];
            if k as i32 == cur || idx[k] >= f.blk.len() {
                continue;
            }
            let tk = f.blk[idx[k]].t + shift[grp[k]];
            let tb = if best >= 0 {
                files[grp[best as usize]].blk[idx[best as usize]].t + shift[grp[best as usize]]
            } else {
                0.0
            };
            if best < 0 || tk < tb {
                best = k as i32;
            }
        }
        if best < 0 {
            break;
        }
        let bu = best as usize;
        let f = &files[grp[bu]];
        let j = idx[bu];
        let mut start = f.blk[j].off;
        if j == 0 && started && (f.blk[0].t + shift[grp[bu]] - f.nlead as f64) < cov - 0.5 {
            // frames before the first ST1 overlap what was read: drop them
            start = f.st1off;
        }
        let end = if j + 1 < f.blk.len() {
            f.blk[j + 1].off
        } else {
            f.size
        };
        seq.add_segment(bu, start, end);
        cov = f.blk[j].t + shift[grp[bu]] + f.blk[j].nfrm as f64;
        started = true;
        idx[bu] += 1;
        cur = best;
    }
}

/// fidelity: clas_l6seq_build — channels in order of first appearance (earliest
/// first block, ties to the earlier file); l6mrg off = one channel takes all
pub fn clas_l6seq_build(
    files: &[L6File],
    l6mrg: bool,
    seqs: &mut [L6Seq],
    chof: Option<&mut [i32]>,
) -> usize {
    let n = files.len().min(CLAS_L6SEQ_MAXFILE);
    let mut shift = vec![0.0f64; n];
    let mut use_: Vec<bool> = vec![false; n];
    let mut ref_i: i32 = -1;
    let mut t0 = 0.0f64;
    let mut chof = chof;
    for i in 0..n {
        use_[i] = files[i].ptn >= 0 && !files[i].blk.is_empty();
        if let Some(c) = chof.as_deref_mut() {
            c[i] = -1;
        }
        if !use_[i] {
            continue;
        }
        if ref_i < 0 {
            ref_i = i as i32;
            t0 = files[i].blk[0].t;
        }
        let mut d = files[i].blk[0].t - t0;
        while d > WEEKSEC / 2.0 {
            d -= WEEKSEC;
            shift[i] -= WEEKSEC;
        }
        while d < -WEEKSEC / 2.0 {
            d += WEEKSEC;
            shift[i] += WEEKSEC;
        }
    }
    let mut nch = 0usize;
    while nch < if l6mrg { seqs.len() } else { 1 } {
        let mut first: i32 = -1;
        for i in 0..n {
            if use_[i]
                && (first < 0
                    || files[i].blk[0].t + shift[i]
                        < files[first as usize].blk[0].t + shift[first as usize])
            {
                first = i as i32;
            }
        }
        if first < 0 {
            break;
        }
        let fu = first as usize;
        let mut grp = Vec::new();
        for i in 0..n {
            if use_[i] && (!l6mrg || files[i].ptn == files[fu].ptn) {
                grp.push(i);
                use_[i] = false;
                if let Some(c) = chof.as_deref_mut() {
                    c[i] = nch as i32;
                }
            }
        }
        build_channel(files, &shift, &grp, &mut seqs[nch]);
        nch += 1;
    }
    nch
}
