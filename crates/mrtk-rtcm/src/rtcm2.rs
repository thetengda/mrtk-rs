//! fidelity: mrtk_rtcm2.c + the input_rtcm2 frame machine of mrtk_rtcm.c —
//! RTCM ver.2: 6-of-8 encoded bytes, 30-bit parity words, preamble 0x66

use crate::rtcm::Rtcm;
use mrtk_core::time::Gtime;

pub const RTCM2PREAMB: u8 = 0x66;

/// fidelity: decode_word — hamming parity over the 30-bit word; a word with
/// bit30 set is inverted first (the polarity chaining of the 6-of-8 stream)
pub fn decode_word(word: u32, data: &mut [u8]) -> bool {
    const HAMMING: [u32; 6] = [
        0xBB1F3480, 0x5D8F9A40, 0xAEC7CD00, 0x5763E680, 0x6BB1F340, 0x8B7A89C0,
    ];
    let mut word = word;
    if word & 0x40000000 != 0 {
        word ^= 0x3FFFFFC0;
    }
    let mut parity = 0u32;
    for h in HAMMING {
        parity <<= 1;
        let mut w = (word & h) >> 6;
        while w != 0 {
            parity ^= w & 1;
            w >>= 1;
        }
    }
    if parity != word & 0x3F {
        return false;
    }
    for i in 0..3 {
        data[i] = (word >> (22 - i * 8)) as u8;
    }
    true
}

pub fn getbitu(buff: &[u8], pos: usize, len: usize) -> u32 {
    let mut v = 0u32;
    for i in pos..pos + len {
        v = (v << 1) | ((buff[i / 8] >> (7 - i % 8)) & 1) as u32;
    }
    v
}

pub fn getbits(buff: &[u8], pos: usize, len: usize) -> i32 {
    let v = getbitu(buff, pos, len) as i32;
    if len < 32 && (v >> (len - 1)) & 1 != 0 {
        v - (1i32 << len)
    } else {
        v
    }
}

/// fidelity: adjhour — zcnt within the hour against the current time
fn adjhour(rtcm: &mut Rtcm, zcnt: f64) {
    if rtcm.time.sec == 0 {
        rtcm.time = Gtime::gpst(rtcm.time.gpst_week(), 0.0);
    }
    let (week, tow) = rtcm.time.time2gpst();
    let hour = (tow / 3600.0).floor();
    let sec = tow - hour * 3600.0;
    let mut z = zcnt;
    if z < sec - 1800.0 {
        z += 3600.0;
    } else if z > sec + 1800.0 {
        z -= 3600.0;
    }
    rtcm.time = Gtime::gpst(week, hour * 3600.0 + z);
}

fn satno2(sys_glo: bool, prn: i32) -> i32 {
    if !sys_glo && (1..=32).contains(&prn) {
        prn
    } else if sys_glo && (1..=27).contains(&prn) {
        32 + prn
    } else {
        0
    }
}

fn obsindex(rtcm: &mut Rtcm, time: Gtime, sat: i32) -> i32 {
    for i in 0..rtcm.obs.n {
        if rtcm.obs.data[i].sat == sat {
            return i as i32;
        }
    }
    let i = rtcm.obs.n;
    if i >= rtcm.obs.data.len() {
        return -1;
    }
    rtcm.obs.data[i].time = time;
    rtcm.obs.data[i].sat = sat;
    rtcm.obs.n += 1;
    i as i32
}

/// fidelity: decode_type18 — rtk uncorrected carrier-phase
fn decode_type18(rtcm: &mut Rtcm) -> i32 {
    let mut i = 48usize;
    if i + 24 > rtcm.len * 8 {
        return -1;
    }
    let mut freq = getbitu(&rtcm.buff, i, 2) as usize;
    i += 4;
    let usec = getbitu(&rtcm.buff, i, 20) as f64;
    i += 20;
    if freq & 0x1 != 0 {
        return -1;
    }
    freq >>= 1;
    let mut sync = 1;
    while i + 48 <= rtcm.len * 8 && rtcm.obs.n < rtcm.obs.data.len() {
        sync = getbitu(&rtcm.buff, i, 1) as i32;
        i += 1;
        let code = getbitu(&rtcm.buff, i, 1);
        i += 1;
        let sys = getbitu(&rtcm.buff, i, 1);
        i += 1;
        let mut prn = getbitu(&rtcm.buff, i, 5) as i32;
        i += 8;
        let loss = getbitu(&rtcm.buff, i, 5) as i32;
        i += 5;
        let cp = getbits(&rtcm.buff, i, 32) as f64;
        i += 32;
        if prn == 0 {
            prn = 32;
        }
        let sat = satno2(sys != 0, prn);
        if sat == 0 {
            continue;
        }
        let time = rtcm.time.timeadd(usec * 1e-6);
        let tt = if rtcm.obs.data[0].time.sec == 0 {
            1.0
        } else {
            rtcm.obs.data[0].time.timediff(&time)
        };
        if rtcm.obsflag != 0 || tt.abs() > 1e-9 {
            rtcm.obs.n = 0;
            rtcm.obsflag = 0;
        }
        let f = freq;
        let index = obsindex(rtcm, time, sat);
        if index >= 0 {
            let idx = index as usize;
            rtcm.obs.data[idx].l[f] = -cp / 256.0;
            rtcm.obs.data[idx].lli[f] =
                (rtcm.loss[(sat - 1) as usize * 10 + freq] as i32 != loss) as u8;
            rtcm.obs.data[idx].code[f] = if freq == 0 {
                if code != 0 {
                    2
                } else {
                    1
                }
            } else if code != 0 {
                20
            } else {
                14
            };
            rtcm.loss[(sat - 1) as usize * 10 + freq] = loss as u16;
        }
    }
    rtcm.obsflag = if sync == 0 { 1 } else { 0 };
    if sync != 0 {
        0
    } else {
        1
    }
}

/// fidelity: decode_type19 — rtk uncorrected pseudorange
fn decode_type19(rtcm: &mut Rtcm) -> i32 {
    let mut i = 48usize;
    if i + 24 > rtcm.len * 8 {
        return -1;
    }
    let mut freq = getbitu(&rtcm.buff, i, 2) as usize;
    i += 4;
    let usec = getbitu(&rtcm.buff, i, 20) as f64;
    i += 20;
    if freq & 0x1 != 0 {
        return -1;
    }
    freq >>= 1;
    let mut sync = 1;
    while i + 48 <= rtcm.len * 8 && rtcm.obs.n < rtcm.obs.data.len() {
        sync = getbitu(&rtcm.buff, i, 1) as i32;
        i += 1;
        let code = getbitu(&rtcm.buff, i, 1);
        i += 1;
        let sys = getbitu(&rtcm.buff, i, 1);
        i += 1;
        let mut prn = getbitu(&rtcm.buff, i, 5) as i32;
        i += 13;
        let pr = getbitu(&rtcm.buff, i, 32) as f64;
        i += 32;
        if prn == 0 {
            prn = 32;
        }
        let sat = satno2(sys != 0, prn);
        if sat == 0 {
            continue;
        }
        let time = rtcm.time.timeadd(usec * 1e-6);
        let tt = if rtcm.obs.data[0].time.sec == 0 {
            1.0
        } else {
            rtcm.obs.data[0].time.timediff(&time)
        };
        if rtcm.obsflag != 0 || tt.abs() > 1e-9 {
            rtcm.obs.n = 0;
            rtcm.obsflag = 0;
        }
        let f = freq;
        let index = obsindex(rtcm, time, sat);
        if index >= 0 {
            let idx = index as usize;
            rtcm.obs.data[idx].p[f] = pr * 0.02;
            rtcm.obs.data[idx].code[f] = if freq == 0 {
                if code != 0 {
                    2
                } else {
                    1
                }
            } else if code != 0 {
                20
            } else {
                14
            };
        }
    }
    rtcm.obsflag = if sync == 0 { 1 } else { 0 };
    if sync != 0 {
        0
    } else {
        1
    }
}

/// fidelity: decode_rtcm2 — z-count gate, station-id discipline, dispatch
pub fn decode_rtcm2(rtcm: &mut Rtcm) -> i32 {
    let type_ = getbitu(&rtcm.buff, 8, 6) as i32;
    let zcnt = getbitu(&rtcm.buff, 24, 13) as f64 * 0.6;
    if zcnt >= 3600.0 {
        return -1;
    }
    adjhour(rtcm, zcnt);
    let staid = getbitu(&rtcm.buff, 14, 10) as i32;
    let seqno = getbitu(&rtcm.buff, 37, 3) as i32;
    rtcm.seqno = seqno;
    if type_ == 3 || type_ == 22 || type_ == 23 || type_ == 24 {
        rtcm.staid = staid;
    }
    if rtcm.staid != 0 && staid != rtcm.staid {
        return -1;
    }
    let ret = match type_ {
        18 => decode_type18(rtcm),
        19 => decode_type19(rtcm),
        /* types without decode lanes upstream return 0 through their stubs */
        _ => 0,
    };
    ret
}

/// fidelity: input_rtcm2 — 6-of-8 byte disassembly into 30-bit words
pub fn input_rtcm2(rtcm: &mut Rtcm, data: u8) -> i32 {
    if data & 0xC0 != 0x40 {
        return 0;
    }
    let mut data = data;
    for _ in 0..6 {
        rtcm.word = (rtcm.word << 1) + (data as u32 & 1);
        data >>= 1;
        if rtcm.nbyte == 0 {
            let mut preamb = (rtcm.word >> 22) as u8;
            if rtcm.word & 0x40000000 != 0 {
                preamb ^= 0xFF;
            }
            if preamb != RTCM2PREAMB {
                continue;
            }
            let mut head = [0u8; 3];
            if !decode_word(rtcm.word, &mut head) {
                continue;
            }
            rtcm.buff[..3].copy_from_slice(&head);
            rtcm.nbyte = 3;
            rtcm.nbit = 0;
            continue;
        }
        rtcm.nbit += 1;
        if rtcm.nbit < 30 {
            continue;
        }
        rtcm.nbit = 0;
        let nb = rtcm.nbyte;
        if nb + 3 > rtcm.buff.len() {
            rtcm.nbyte = 0;
            rtcm.word &= 0x3;
            continue;
        }
        let mut w = [0u8; 3];
        if !decode_word(rtcm.word, &mut w) {
            rtcm.nbyte = 0;
            rtcm.word &= 0x3;
            continue;
        }
        rtcm.buff[nb..nb + 3].copy_from_slice(&w);
        rtcm.nbyte += 3;
        if rtcm.nbyte == 6 {
            rtcm.len = (rtcm.buff[5] >> 3) as usize * 3 + 6;
            if rtcm.len > rtcm.buff.len() {
                rtcm.nbyte = 0;
                continue;
            }
        }
        if rtcm.nbyte < rtcm.len {
            continue;
        }
        rtcm.nbyte = 0;
        return decode_rtcm2(rtcm);
    }
    0
}
