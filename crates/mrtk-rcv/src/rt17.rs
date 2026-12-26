//! fidelity: mrtk_rcv_rt17.c — Trimble RT17 packet framing/checksum and
//! RETSVDATA navigation, RAWDATA Type17/29, and GSOF lanes. Receiver serial
//! string depth and almanac-only records intentionally return no event upstream.

use crate::sbf::Raw;
use mrtk_core::time::Gtime;
use mrtk_rtcm::msm::{
    freq_num2freq_idx, satno_of, CODE_L1C, CODE_L1P, CODE_L2C, CODE_L2P, CODE_L2W, CODE_NONE,
    NEXOBS, NFREQ, SYS_GPS,
};

const STX: u8 = 0x02;
const ETX: u8 = 0x03;
const GENOUT: u8 = 0x40;
const RETSVDATA: u8 = 0x55;
const RAWDATA: u8 = 0x57;
const MBUFF_LENGTH: usize = 8192;
const PBUFF_LENGTH: usize = 4 + 255 + 2;
const M_WEEK_OPTION: u32 = 1;
const M_WEEK_EPH: u32 = 2;
const M_WEEK_TIME: u32 = 4;
const M_WEEK_SCAN: u32 = 8;

/// fidelity: rt17_t positional state (buffers are inline rather than heap)
#[derive(Clone)]
pub struct Rt17State {
    pub message: [u8; MBUFF_LENGTH],
    pub packet: [u8; PBUFF_LENGTH],
    pub tow: f64,
    pub flags: u32,
    pub message_bytes: usize,
    pub message_length: usize,
    pub packet_bytes: usize,
    pub packet_length: usize,
    pub page: u32,
    pub reply: u32,
    pub week: i32,
}

impl Default for Rt17State {
    fn default() -> Self {
        Self {
            message: [0; MBUFF_LENGTH],
            packet: [0; PBUFF_LENGTH],
            tow: 0.0,
            flags: 0,
            message_bytes: 0,
            message_length: 0,
            packet_bytes: 0,
            packet_length: 0,
            page: 0,
            reply: 0,
            week: 0,
        }
    }
}

fn u1(b: &[u8], off: usize) -> u8 {
    b[off]
}
fn i2(b: &[u8], off: usize) -> i32 {
    i16::from_be_bytes([b[off], b[off + 1]]) as i32
}
fn u2(b: &[u8], off: usize) -> u32 {
    u16::from_be_bytes([b[off], b[off + 1]]) as u32
}
fn i4(b: &[u8], off: usize) -> i32 {
    i32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}
fn u4(b: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}
fn r4(b: &[u8], off: usize) -> f32 {
    f32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}
fn r8(b: &[u8], off: usize) -> f64 {
    f64::from_be_bytes([
        b[off],
        b[off + 1],
        b[off + 2],
        b[off + 3],
        b[off + 4],
        b[off + 5],
        b[off + 6],
        b[off + 7],
    ])
}
fn checksum_packet(packet: &[u8]) -> bool {
    let length = packet[3] as usize + 3;
    let mut checksum = 0u8;
    for i in 1..=length {
        checksum = checksum.wrapping_add(packet[i]);
    }
    checksum == packet[length + 1]
}
fn clear_packet(st: &mut Rt17State) {
    st.packet[..4].fill(0);
    st.packet_bytes = 0;
    st.packet_length = 0;
}
fn clear_message(st: &mut Rt17State) {
    st.message[..4].fill(0);
    st.message_bytes = 0;
    st.message_length = 0;
    st.page = 0;
}

#[allow(clippy::approx_constant)]
const SC2RAD: f64 = 3.1415926535898;

/// fidelity: DecodeGPSEphemeris — explicit big-endian RETSVDATA subtype1
fn decode_gps_ephemeris(raw: &mut Raw) -> i32 {
    let st = raw.rt17.clone();
    if st.packet_length < 182 {
        return -1;
    }
    let p = &raw.rt17.packet;
    let prn = u1(p, 5) as i32;
    let sat = satno_of(SYS_GPS, prn);
    if sat == 0 {
        return -1;
    }
    let mut eph = mrtk_nav::eph::Eph {
        week: u2(p, 6) as i32,
        iodc: u2(p, 8) as i32,
        iode: u1(p, 11) as i32,
        ..Default::default()
    };
    let tow = i4(p, 12);
    let toc = i4(p, 16);
    let toe = u4(p, 20);
    eph.tgd[0] = r8(p, 24);
    eph.f2 = r8(p, 32);
    eph.f1 = r8(p, 40);
    eph.f0 = r8(p, 48);
    eph.crs = r8(p, 56);
    eph.deln = r8(p, 64) * SC2RAD;
    eph.m0 = r8(p, 72) * SC2RAD;
    eph.cuc = r8(p, 80) * SC2RAD;
    eph.e = r8(p, 88);
    eph.cus = r8(p, 96) * SC2RAD;
    let sqrta = r8(p, 104);
    eph.cic = r8(p, 112) * SC2RAD;
    eph.omg0 = r8(p, 120) * SC2RAD;
    eph.cis = r8(p, 128) * SC2RAD;
    eph.i0 = r8(p, 136) * SC2RAD;
    eph.crc = r8(p, 144);
    eph.omg = r8(p, 152) * SC2RAD;
    eph.omgd = r8(p, 160) * SC2RAD;
    eph.idot = r8(p, 168) * SC2RAD;
    let flags = u4(p, 176);
    if flags & (1 << 10) != 0 {
        eph.fit = match eph.iodc {
            240..=247 => 8.0,
            248..=255 | 496 => 14.0,
            497..=503 => 26.0,
            504..=510 => 50.0,
            511 | 752..=756 => 74.0,
            757..=763 => 98.0,
            764..=767 | 1008..=1010 => 122.0,
            1011..=1020 => 146.0,
            _ => 6.0,
        };
    } else {
        eph.fit = 4.0;
    }
    eph.flag = (flags & 1) as i32;
    eph.code = ((flags >> 1) & 3) as i32;
    eph.svh = ((flags >> 4) & 127) as i32;
    eph.sva = ((flags >> 11) & 15) as i32;
    eph.a = sqrta * sqrta;
    eph.toes = toe as f64;
    eph.toc = Gtime::gpst(eph.week, toc as f64);
    eph.toe = Gtime::gpst(eph.week, toe as f64);
    eph.ttr = Gtime::gpst(eph.week, tow as f64);
    if raw.rt17.flags & M_WEEK_OPTION == 0
        && (raw.rt17.week == 0 || raw.rt17.flags & M_WEEK_TIME != 0 || eph.week > raw.rt17.week)
    {
        raw.rt17.flags &= !M_WEEK_TIME;
        raw.rt17.flags |= M_WEEK_EPH;
        raw.rt17.week = eph.week;
    }
    if !raw.opt.contains("-EPHALL") && eph.iode == raw.nav_eph[(sat - 1) as usize].iode {
        return 0;
    }
    eph.sat = sat;
    raw.nav_eph[(sat - 1) as usize] = eph;
    raw.ephsat = sat;
    2
}

/// fidelity: GetWeek — receiver option, ephemeris-learned week, then host time
fn get_week(raw: &mut Raw, tow: f64) -> i32 {
    if raw.rt17.flags & M_WEEK_OPTION != 0 {
        if tow != 0.0 && raw.rt17.tow != 0.0 && tow < raw.rt17.tow {
            raw.rt17.week += 1;
        }
        if tow != 0.0 {
            raw.rt17.tow = tow;
        }
    } else if raw.rt17.flags & M_WEEK_SCAN == 0 {
        raw.rt17.flags |= M_WEEK_SCAN;
        if let Some(pos) = raw.opt.find("-WEEK=") {
            let rest = &raw.opt[pos + 6..];
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(week) = digits.parse::<i32>() {
                if week > 0 {
                    raw.rt17.week = week;
                    raw.rt17.flags |= M_WEEK_OPTION;
                }
            }
        }
    }
    let mut week = raw.rt17.week;
    if week == 0 && raw.rt17.flags & (M_WEEK_OPTION | M_WEEK_EPH) == 0 {
        if raw.time.sec == 0 && raw.time.frac == 0.0 {
            raw.time = mrtk_rtcm::ephdec::timeget();
        }
        week = raw.time.gpst_week();
        if tow != 0.0 {
            raw.time = Gtime::gpst(week, tow);
        }
        raw.rt17.week = week;
        raw.rt17.flags |= M_WEEK_TIME;
    }
    week
}

/// fidelity: DecodeIONAndUTCData — explicit ionosphere/UTC subtype3. RT17
/// leaves utc[5..] zero because WN_LSF/DN fields are not consumed upstream.
fn decode_ion_utc(raw: &mut Raw) -> i32 {
    if raw.rt17.packet_length < 129 {
        return -1;
    }
    let week = get_week(raw, 0.0);
    let p = &raw.rt17.packet;
    for i in 0..8 {
        raw.ion_gps[i] = r8(p, 6 + i * 8);
    }
    raw.utc_gps = [0.0; 8];
    raw.utc_gps[0] = r8(p, 70);
    raw.utc_gps[1] = r8(p, 78);
    raw.utc_gps[2] = r8(p, 86);
    raw.utc_gps[3] = week as f64;
    raw.utc_gps[4] = r8(p, 94);
    9
}

/// fidelity: DecodeRetsvdata — subtype switch. Other navigation families land
/// incrementally; upstream ignores non-decoded subtypes with ret0.
fn decode_retsvdata(raw: &mut Raw) -> i32 {
    match raw.rt17.packet[4] {
        1 => decode_gps_ephemeris(raw),
        3 => decode_ion_utc(raw),
        /* upstream GLONASS/Galileo/QZSS/BDS handlers are explicit ret0 stubs */
        9 | 11 | 14 | 21 => 0,
        _ => 0,
    }
}

fn sync_packet(st: &mut Rt17State, data: u8) -> bool {
    st.packet[0] = st.packet[1];
    st.packet[1] = st.packet[2];
    st.packet[2] = st.packet[3];
    st.packet[3] = data;
    let ty = st.packet[2];
    st.packet[0] == STX && data != 0 && matches!(ty, GENOUT | RAWDATA | RETSVDATA)
}

const M_CONCISE: u32 = 1;
const M_ENHANCED: u32 = 2;

/// fidelity: place_bands — move decoded L1/L2 storage into signal-plan slots
fn place_bands(obs: &mut mrtk_rtcm::msm::Obsd, plan: &mrtk_rtcm::msm::SigPlan) {
    let src = *obs;
    for j in 0..2 {
        obs.p[j] = 0.0;
        obs.l[j] = 0.0;
        obs.d[j] = 0.0;
        obs.snr[j] = 0;
        obs.lli[j] = 0;
        obs.code[j] = 0;
    }
    for (j, band) in [1, 2].iter().enumerate() {
        let f = freq_num2freq_idx(SYS_GPS, *band, plan);
        if f < 0 || f as usize >= NFREQ + NEXOBS {
            continue;
        }
        let f = f as usize;
        obs.p[f] = src.p[j];
        obs.l[f] = src.l[j];
        obs.d[f] = src.d[j];
        obs.snr[f] = src.snr[j];
        obs.lli[f] = src.lli[j];
        obs.code[f] = src.code[j];
    }
}

/// fidelity: DecodeType17 — concise/expanded GPS measurement records,
/// including the upstream bit5 dual use for L2 phase/range validity
fn decode_type17(raw: &mut Raw, rif: u32) -> i32 {
    let mut p = 0usize;
    let msg = raw.rt17.message;
    let tow = r8(&msg, p) * 0.001;
    p += 8;
    let _clock_offset = r8(&msg, p) * 0.001;
    p += 8;
    let week = get_week(raw, tow);
    let time = Gtime::gpst(week, tow);
    let nsat = msg[p] as usize;
    p += 1;
    let mut n = 0usize;
    for _ in 0..nsat {
        if n >= raw.obs.data.len() {
            break;
        }
        let mut obs = mrtk_rtcm::msm::Obsd {
            time,
            ..Default::default()
        };
        let prn;
        let flags1;
        let flags2;
        if rif & M_CONCISE != 0 {
            prn = msg[p] as i32;
            p += 1;
            flags1 = msg[p] as i32;
            p += 1;
            flags2 = msg[p] as i32;
            p += 1;
            p += 3;
            if flags1 & (1 << 6) != 0 {
                obs.snr[0] = mrtk_rtcm::msm::obsd_snr_u16(msg[p] as f64 * 0.25);
                p += 1;
                obs.p[0] = r8(&msg, p);
                p += 8;
                if flags1 & (1 << 4) != 0 {
                    obs.l[0] = -r8(&msg, p);
                }
                p += 8;
                obs.d[0] = mrtk_rtcm::msm::obsd_doppler(r4(&msg, p) as f64);
                p += 4;
            }
            if flags1 & 1 != 0 {
                obs.snr[1] = mrtk_rtcm::msm::obsd_snr_u16(msg[p] as f64 * 0.25);
                p += 1;
                if flags1 & (1 << 5) != 0 {
                    obs.l[1] = -r8(&msg, p);
                }
                p += 8;
                if flags1 & (1 << 5) != 0 {
                    obs.p[1] = obs.p[0] + r4(&msg, p) as f64;
                }
                p += 4;
            }
            if rif & M_ENHANCED != 0 {
                p += 3;
            }
        } else {
            prn = msg[p] as i32;
            p += 1;
            flags1 = msg[p] as i32;
            p += 1;
            flags2 = msg[p] as i32;
            p += 1;
            let flag_status = msg[p] as i32;
            p += 1;
            p += 4;
            if flag_status & 1 == 0 {
                return 0;
            }
            if flags1 & (1 << 6) != 0 {
                obs.snr[0] = mrtk_rtcm::msm::obsd_snr_u16(r8(&msg, p));
                p += 8;
                obs.p[0] = r8(&msg, p);
                p += 8;
                if flags1 & (1 << 4) != 0 {
                    obs.l[0] = -r8(&msg, p);
                }
                p += 8;
                obs.d[0] = mrtk_rtcm::msm::obsd_doppler(r8(&msg, p));
                p += 8;
                p += 8;
            }
            if flags1 & 1 != 0 {
                obs.snr[1] = mrtk_rtcm::msm::obsd_snr_u16(r8(&msg, p));
                p += 8;
                if flags1 & (1 << 5) != 0 {
                    obs.l[1] = -r8(&msg, p);
                }
                p += 8;
                if flags1 & (1 << 5) != 0 {
                    obs.p[1] = obs.p[0] + r8(&msg, p);
                }
                p += 8;
            }
            if rif & M_ENHANCED != 0 {
                p += 4;
                obs.d[1] = mrtk_rtcm::msm::obsd_doppler(r8(&msg, p));
                p += 8;
            }
        }
        obs.code[0] = if obs.p[0] == 0.0 {
            CODE_NONE
        } else if flags2 & 1 != 0 {
            CODE_L1P
        } else {
            CODE_L1C
        };
        obs.code[1] = if obs.p[1] == 0.0 {
            CODE_NONE
        } else if flags2 & 4 != 0 {
            CODE_L2W
        } else if flags2 & 2 != 0 {
            CODE_L2P
        } else {
            CODE_L2C
        };
        if flags1 & 2 != 0 {
            obs.lli[0] |= 1;
        }
        if flags1 & 4 != 0 {
            obs.lli[1] |= 1;
        }
        if flags2 & 4 != 0 && obs.p[1] != 0.0 {
            obs.lli[1] |= 4;
        }
        obs.sat = satno_of(SYS_GPS, prn);
        if obs.sat == 0 {
            continue;
        }
        place_bands(&mut obs, &raw.sigplan);
        raw.obs.data[n] = obs;
        n += 1;
    }
    raw.time = time;
    raw.obs.n = n;
    if n > 0 {
        1
    } else {
        0
    }
}

/// fidelity: UnwrapRawdata — strip per-page headers/trailers/framing in place
fn unwrap_rawdata(raw: &mut Raw) -> u32 {
    let len_total = raw.rt17.message_length;
    let mut input = 0usize;
    let mut output = 0usize;
    let rif = if len_total >= 8 {
        raw.rt17.message[7] as u32
    } else {
        0
    };
    while input < len_total {
        let remaining = len_total - input;
        if remaining < 8
            || raw.rt17.message[input + 3] < 4
            || raw.rt17.message[input + 3] as usize + 6 > remaining
        {
            break;
        }
        let input_len = raw.rt17.message[input + 3] as usize + 6;
        let output_len = raw.rt17.message[input + 3] as usize - 4;
        raw.rt17
            .message
            .copy_within(input + 8..input + 8 + output_len, output);
        input += input_len;
        output += output_len;
    }
    raw.rt17.message_bytes = output;
    raw.rt17.message_length = output;
    rif
}

/// fidelity: SetWeek — update learned week unless explicitly option-pinned
fn set_week(raw: &mut Raw, week: i32, tow: f64) {
    if raw.rt17.flags & M_WEEK_OPTION == 0 {
        raw.rt17.week = week;
    }
    if week != 0 && tow != 0.0 {
        raw.time = Gtime::gpst(week, tow);
    }
}

/// fidelity: DecodeType29 — enhanced position record only carries week/tow
fn decode_type29(raw: &mut Raw) -> i32 {
    let p = &raw.rt17.message;
    if p[0] >= 7 {
        set_week(raw, i2(p, 1), i4(p, 3) as f64 * 0.001);
    }
    0
}

/// fidelity: UnwrapGenout — strip GENOUT packet/page framing in place
fn unwrap_genout(raw: &mut Raw) {
    let len_total = raw.rt17.message_length;
    let mut input = 0usize;
    let mut output = 0usize;
    while input < len_total {
        let remaining = len_total - input;
        if remaining < 7
            || raw.rt17.message[input + 3] < 3
            || raw.rt17.message[input + 3] as usize + 6 > remaining
        {
            break;
        }
        let input_len = raw.rt17.message[input + 3] as usize + 6;
        let output_len = raw.rt17.message[input + 3] as usize - 3;
        raw.rt17
            .message
            .copy_within(input + 7..input + 7 + output_len, output);
        input += input_len;
        output += output_len;
    }
    raw.rt17.message_bytes = output;
    raw.rt17.message_length = output;
}

/// fidelity: DecodeGSOF — upstream record switch. Only ECEF position yields
/// an event; time records update receiver week/time state.
fn decode_gsof(raw: &mut Raw) -> i32 {
    unwrap_genout(raw);
    let mut input_len = raw.rt17.message_length as i32;
    let mut off = 0usize;
    let mut ret = 0;
    while input_len >= 2 {
        let record_type = raw.rt17.message[off];
        let record_len = raw.rt17.message[off + 1] as usize;
        if record_len + 2 > input_len as usize {
            break;
        }
        let poff = off;
        match record_type {
            1 | 26 | 41 => {
                if record_len >= 6 {
                    set_week(
                        raw,
                        i2(&raw.rt17.message, poff + 6),
                        i4(&raw.rt17.message, poff + 2) as f64 * 0.001,
                    );
                }
                ret = 0;
            }
            3 => {
                if record_len >= 24 {
                    raw.sta_pos[0] = r8(&raw.rt17.message, poff + 2);
                    raw.sta_pos[1] = r8(&raw.rt17.message, poff + 10);
                    raw.sta_pos[2] = r8(&raw.rt17.message, poff + 18);
                }
                ret = 5;
            }
            15 => {
                ret = 0;
            }
            16 => {
                if record_len >= 9 && raw.rt17.message[poff + 10] & 1 != 0 {
                    set_week(
                        raw,
                        i2(&raw.rt17.message, poff + 6),
                        i4(&raw.rt17.message, poff + 2) as f64 * 0.001,
                    );
                }
                ret = 0;
            }
            _ => {}
        }
        let adv = record_len + 2;
        off += adv;
        input_len -= adv as i32;
    }
    ret
}

/// fidelity: DecodeRawdata — record type switch after page unwrapping
fn decode_rawdata(raw: &mut Raw) -> i32 {
    let record_type = raw.rt17.message[4];
    let rif = unwrap_rawdata(raw);
    match record_type {
        0 => decode_type17(raw, rif),
        7 => decode_type29(raw),
        _ => 0,
    }
}

/// fidelity: input_rt17f — unlike most receiver file wrappers this upstream
/// function is a byte pump over input_rt17, but it returns 0 after each batch
/// of at most 4096 file bytes when no event was decoded.
pub fn input_rt17f<R: std::io::Read>(raw: &mut Raw, reader: &mut R) -> i32 {
    for _ in 0..4096 {
        let mut data = [0u8; 1];
        if reader.read_exact(&mut data).is_err() {
            return -2;
        }
        let ret = input_rt17(raw, data[0]);
        if ret != 0 {
            return ret;
        }
    }
    0
}

/// fidelity: input_rt17 — packet sync/checksum/trailer and page accumulation.
/// RETSVDATA is immediate; RAWDATA/GENOUT reassemble pages before family decode.
pub fn input_rt17(raw: &mut Raw, data: u8) -> i32 {
    if raw.rt17.packet_bytes == 0 {
        if sync_packet(&mut raw.rt17, data) {
            raw.rt17.packet_length = 4 + raw.rt17.packet[3] as usize + 2;
            raw.rt17.packet_bytes = 4;
        }
        return 0;
    }
    let idx = raw.rt17.packet_bytes;
    if idx < raw.rt17.packet.len() {
        raw.rt17.packet[idx] = data;
    }
    raw.rt17.packet_bytes += 1;
    if raw.rt17.packet_bytes < raw.rt17.packet_length {
        return 0;
    }
    if raw.rt17.packet[raw.rt17.packet_length - 1] != ETX || !checksum_packet(&raw.rt17.packet) {
        clear_packet(&mut raw.rt17);
        return 0;
    }
    let ty = raw.rt17.packet[2];
    if ty == RETSVDATA {
        let ret = decode_retsvdata(raw);
        clear_packet(&mut raw.rt17);
        return ret;
    }
    if ty == RAWDATA || ty == GENOUT {
        /* Preserve packet accumulation semantics even before downstream decode
        lands so page order/sequence drops match upstream. */
        let (page, pages, reply) = if ty == RAWDATA {
            (
                (raw.rt17.packet[5] >> 4) as u32,
                (raw.rt17.packet[5] & 15) as u32,
                raw.rt17.packet[6] as u32,
            )
        } else {
            (
                raw.rt17.packet[5] as u32,
                raw.rt17.packet[6] as u32,
                raw.rt17.packet[4] as u32,
            )
        };
        let first_page = if ty == RAWDATA { 1 } else { 0 };
        if raw.rt17.message_bytes == 0 {
            if page != first_page {
                clear_packet(&mut raw.rt17);
                return 0;
            }
            raw.rt17.reply = reply;
        } else if reply != raw.rt17.reply || page != raw.rt17.page + 1 {
            clear_message(&mut raw.rt17);
            clear_packet(&mut raw.rt17);
            return 0;
        }
        if raw.rt17.message_bytes + raw.rt17.packet_bytes > MBUFF_LENGTH {
            clear_message(&mut raw.rt17);
            clear_packet(&mut raw.rt17);
            return 0;
        }
        let start = raw.rt17.message_bytes;
        let count = raw.rt17.packet_bytes;
        raw.rt17.message[start..start + count].copy_from_slice(&raw.rt17.packet[..count]);
        raw.rt17.message_bytes += count;
        raw.rt17.message_length += raw.rt17.packet_length;
        clear_packet(&mut raw.rt17);
        if page == pages {
            let ret = if ty == RAWDATA {
                decode_rawdata(raw)
            } else {
                decode_gsof(raw)
            };
            clear_message(&mut raw.rt17);
            return ret;
        }
        raw.rt17.page = page;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type17_expanded_doppler_uses_upstream_float_storage() {
        let mut msg = Vec::new();
        msg.extend_from_slice(&123000.0f64.to_be_bytes()); // ms of week
        msg.extend_from_slice(&0.0f64.to_be_bytes());
        msg.push(1); // nsat
        msg.push(3); // PRN
        msg.push(0x71); // L1 present+phase, L2 present+phase
        msg.push(0); // C/A + L2C code flags
        msg.push(1); // flag_status bit0: valid
        msg.extend_from_slice(&[0; 4]);
        for v in [45.0f64, 22_500_000.0, -23_000_000.0, 1.1, 0.0] {
            msg.extend_from_slice(&v.to_be_bytes());
        }
        for v in [40.0f64, -18_000_000.0, 12.5] {
            msg.extend_from_slice(&v.to_be_bytes());
        }
        msg.extend_from_slice(&[0; 4]);
        msg.extend_from_slice(&2.2f64.to_be_bytes());

        let mut raw = Raw::default();
        raw.rt17.week = 2000;
        raw.rt17.message[..msg.len()].copy_from_slice(&msg);
        raw.rt17.message_bytes = msg.len();
        raw.rt17.message_length = msg.len();

        assert_eq!(decode_type17(&mut raw, M_ENHANCED), 1);
        let obs = raw.obs.data[0];
        assert_eq!(obs.d[0], 1.1f32 as f64);
        assert_ne!(obs.d[0], 1.1f64);
        assert_eq!(obs.d[1], 2.2f32 as f64);
        assert_ne!(obs.d[1], 2.2f64);
    }
}
