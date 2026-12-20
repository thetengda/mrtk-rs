//! byte-stream state machine — fidelity port of clas_input_cssr (mrtk_clas.c).
//! assembles 218-byte L6 frames into 1695-bit CSSR subframe segments per channel,
//! with the frame-gap discard rule and subframe bitmap tracking.

use crate::l6::{l6_parse_header, L6Header, L6Service, L6_FRAME_LEN};

pub const CLAS_CH_NUM: usize = 2;
pub const CSSR_REF_MAX: usize = 13; // subtype index space (1-12 + slot 0)
const L6FRMPREAMB: u32 = 0x1ACFFC1D;
const BLEN_MSG: usize = L6_FRAME_LEN;

/// fidelity: clas_l6buf_t — per-channel byte/bit assembly state
pub struct L6Buf {
    pub buff: [u8; 1200],
    pub fbuff: [u8; BLEN_MSG],
    pub nbyte: usize,
    pub len: usize,
    pub nbit: i32,
    pub havebit: i32,
    pub nframe: usize,
    pub decode_start: bool,
    pub tow: i32,
    pub tow0: i32,
    pub preamble: u32,
    pub frame: u8,
    pub ctype: i32,
    pub subtype: i32,
    pub ftag: f64,
    pub ftag_last: f64,
    pub tow_last: i32,
    pub week_ref: [i32; CSSR_REF_MAX],
    pub tow_ref: [i32; CSSR_REF_MAX],
    /// fidelity: l6->time — epoch of the last decoded message, unix seconds
    /// (week_base + week_ref delta). week_base is the feed-time week stashed
    /// by feed_byte; week_ref is the per-subtype rollover delta
    pub time: f64,
    pub week_base: i32,
}

impl Default for L6Buf {
    fn default() -> Self {
        L6Buf {
            buff: [0; 1200],
            fbuff: [0; BLEN_MSG],
            nbyte: 0,
            len: 0,
            nbit: 0,
            havebit: 0,
            nframe: 0,
            decode_start: false,
            tow: 0,
            tow0: 0,
            preamble: 0,
            frame: 0,
            ctype: 0,
            subtype: 0,
            ftag: 0.0,
            ftag_last: 0.0,
            tow_last: 0,
            week_ref: [0; CSSR_REF_MAX],
            tow_ref: [-1; CSSR_REF_MAX],
            time: 0.0,
            week_base: 0,
        }
    }
}

/// fidelity: setbitu (rtklib bitbuffer) — write len bits of v MSB-first at bitpos
pub fn setbitu(buff: &mut [u8], pos: usize, len: usize, v: u64) {
    for i in 0..len {
        let bit = ((v >> (len - 1 - i)) & 1) as u8;
        let p = pos + i;
        buff[p / 8] &= !(1u8 << (7 - p % 8));
        buff[p / 8] |= bit << (7 - p % 8);
    }
}

/// fidelity: setbits — write len bits of a signed value two-complement MSB-first
pub fn setbits(buff: &mut [u8], pos: usize, len: usize, v: i64) {
    let mask = if len >= 64 {
        u64::MAX
    } else {
        (1u64 << len) - 1
    };
    setbitu(buff, pos, len, (v as u64) & mask);
}

/// fidelity: getbitu — read len bits MSB-first at bitpos
pub fn getbitu(buff: &[u8], pos: usize, len: usize) -> u64 {
    let mut v = 0u64;
    for i in 0..len {
        let p = pos + i;
        let byte = if p / 8 < buff.len() { buff[p / 8] } else { 0 };
        v = (v << 1) | (((byte >> (7 - p % 8)) & 1) as u64);
    }
    v
}

/// fidelity: clas_input_cssr — returns 0 normally (message decode signalling is
/// the caller's layer: upstream returns decode_qzs_msg results separately)
pub fn input_cssr(l6: &mut L6Buf, delivery: &mut u8, data: u8) -> bool {
    if l6.nbyte == 0 {
        l6.preamble = (l6.preamble << 8) | data as u32;
        if l6.preamble != L6FRMPREAMB {
            return false;
        }
        l6.preamble = 0;
        l6.fbuff[l6.nbyte] = ((L6FRMPREAMB >> 24) & 0xff) as u8;
        l6.nbyte += 1;
        l6.fbuff[l6.nbyte] = ((L6FRMPREAMB >> 16) & 0xff) as u8;
        l6.nbyte += 1;
        l6.fbuff[l6.nbyte] = ((L6FRMPREAMB >> 8) & 0xff) as u8;
        l6.nbyte += 1;
        l6.fbuff[l6.nbyte] = data;
        l6.nbyte += 1;
        return false;
    }
    l6.fbuff[l6.nbyte] = data;
    l6.nbyte += 1;
    l6.len = BLEN_MSG;
    if l6.nbyte < l6.len {
        return false;
    }
    l6.nbyte = 0;
    let mut hdr = L6Header::default();
    l6_parse_header(&l6.fbuff, &mut hdr);
    if hdr.svc != L6Service::Clas {
        return false;
    }
    *delivery = hdr.prn;
    // frame-gap rule: a lost frame inside the subframe shifts the bit position
    // irrecoverably — discard the whole subframe (fidelity: mrtk_clas.c:3410)
    if l6.ftag > 0.0 && l6.ftag_last > 0.0 && hdr.sf_ind == 0 && l6.decode_start && l6.nframe < 5 {
        let dt = l6.ftag - l6.ftag_last;
        if dt <= 0.0 || dt > 1.5 {
            l6.nbit = -1;
            l6.frame = 0;
            l6.nframe = 5;
        }
    }
    l6.ftag_last = l6.ftag;
    l6.ftag = 0.0;
    if hdr.sf_ind != 0 {
        // first data part indicator — restart assembly
        l6.havebit = 0;
        l6.decode_start = true;
        l6.nbit = 0;
        l6.frame = 0;
        l6.nframe = 0;
    } else if l6.nframe >= 5 {
        return false;
    }
    if l6.decode_start {
        let mut ii = 1695 * l6.nframe;
        setbitu(&mut l6.buff, ii, 7, (l6.fbuff[6] & 0x7f) as u64);
        ii += 7;
        for jj in 0..211 {
            setbitu(&mut l6.buff, ii, 8, l6.fbuff[7 + jj] as u64);
            ii += 8;
        }
        l6.havebit += 1695;
        l6.frame |= 1 << l6.nframe;
        l6.nframe += 1;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_frame(prn: u8, sf_ind: u8, payload: u8) -> [u8; BLEN_MSG] {
        let mut f = [0u8; BLEN_MSG];
        f[0] = 0x1A;
        f[1] = 0xCF;
        f[2] = 0xFC;
        f[3] = 0x1D;
        f[4] = prn;
        f[5] = (5 << 5) | (sf_ind & 1); // vid 5 CLAS + subframe indicator bit
        f[6] = payload; // first data byte (7 bits used)
        for b in f[7..].iter_mut() {
            *b = payload;
        }
        f
    }

    fn feed(l6: &mut L6Buf, delivery: &mut u8, frame: &[u8; BLEN_MSG]) {
        for i in 4..BLEN_MSG {
            // preamble bytes are consumed by the sync hunt; feed whole frame from byte 4
            input_cssr(l6, delivery, frame[i]);
        }
    }

    #[test]
    fn bitbuffer_roundtrip() {
        let mut b = [0u8; 16];
        setbitu(&mut b, 0, 4, 0b1011);
        assert_eq!(getbitu(&b, 0, 4), 0b1011);
        setbitu(&mut b, 4, 8, 0xA5);
        assert_eq!(getbitu(&b, 4, 8), 0xA5);
        assert_eq!(getbitu(&b, 0, 12), 0b1011_10100101);
    }

    #[test]
    fn frame_assembly_five_frames() {
        let mut l6 = L6Buf::default();
        let mut delivery = 0u8;
        // preamble sync first
        for &b in &[0x1Au8, 0xCF, 0xFC, 0x1D] {
            input_cssr(&mut l6, &mut delivery, b);
        }
        assert_eq!(l6.nbyte, 4);
        let f1 = make_frame(194, 1, 0x55);
        feed(&mut l6, &mut delivery, &f1);
        assert_eq!(delivery, 194);
        assert!(l6.decode_start);
        assert_eq!(l6.nframe, 1);
        assert_eq!(l6.havebit, 1695);
        assert_eq!(l6.frame & 1, 1);
        // 4 continuation frames complete the subframe
        for k in 0..4 {
            let fk = make_frame(194, 0, 0x55 + k);
            for &b in &[0x1Au8, 0xCF, 0xFC, 0x1D] {
                input_cssr(&mut l6, &mut delivery, b);
            }
            feed(&mut l6, &mut delivery, &fk);
        }
        assert_eq!(l6.nframe, 5);
        assert_eq!(l6.havebit, 1695 * 5);
        assert_eq!(l6.frame, 0b11111);
    }

    #[test]
    fn non_clas_frame_skipped() {
        let mut l6 = L6Buf::default();
        let mut delivery = 0u8;
        for &b in &[0x1Au8, 0xCF, 0xFC, 0x1D] {
            input_cssr(&mut l6, &mut delivery, b);
        }
        // MADOCA vid=2 frame
        let mut f = make_frame(204, 1, 0x55);
        f[5] = 2 << 5;
        feed(&mut l6, &mut delivery, &f);
        assert!(!l6.decode_start);
        assert_eq!(l6.nframe, 0);
    }
}
