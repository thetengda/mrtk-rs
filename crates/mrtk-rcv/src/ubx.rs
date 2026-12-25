//! fidelity: mrtk_rcv_ublox.c — UBX stream lane (minimal: frame sync, checksum,
//! RXM-QZSSL6 decode + L6 routing). Observation lanes (RXM-RAWX etc) are not
//! ported — the upstream dispatch returns 0 for unhandled types here as well

use crate::mcssr::{Mcssr, Ssr, MAXSAT};

pub const UBXSYNC1: u8 = 0xB5;
pub const UBXSYNC2: u8 = 0x62;
pub const ID_RXMQZSSL6: u16 = 0x0273;
pub const MAXRAWLEN: usize = 16384;

pub struct UbxInput {
    pub nbyte: usize,
    pub len: usize,
    pub buff: Vec<u8>,
    /// fidelity: raw->l6tag — receiver time tag of the last L6 frame
    pub l6tag: f64,
    /// fidelity: rtcm->buff — last routed 250-byte L6 frame
    pub l6frame: [u8; 250],
    pub mcssr: Mcssr,
    pub ssr: Vec<Ssr>,
    pub opt: String,
}

impl Default for UbxInput {
    fn default() -> Self {
        UbxInput {
            nbyte: 0,
            len: 0,
            buff: vec![0u8; MAXRAWLEN],
            l6tag: 0.0,
            l6frame: [0; 250],
            mcssr: Mcssr::default(),
            ssr: vec![Ssr::default(); MAXSAT],
            opt: String::new(),
        }
    }
}

fn sync_ubx(buff: &mut [u8], data: u8) -> bool {
    buff[0] = buff[1];
    buff[1] = data;
    buff[0] == UBXSYNC1 && buff[1] == UBXSYNC2
}

/// fidelity: checksum — Fletcher-8 over bytes 2..len-2
pub fn checksum(buff: &[u8], len: usize) -> bool {
    let mut cka = 0u8;
    let mut ckb = 0u8;
    for i in 2..len - 2 {
        cka = cka.wrapping_add(buff[i]);
        ckb = ckb.wrapping_add(cka);
    }
    cka == buff[len - 2] && ckb == buff[len - 1]
}

/// fidelity: decode_rxmqzssl6 — err-free frames only (stat==1), routed by the
/// L6 header service rather than the L6D/L6E message bit
pub fn decode_rxmqzssl6(inp: &mut UbxInput) -> i32 {
    if inp.len < 272 {
        return -1;
    }
    let p = 6usize;
    let msg = (u16::from_le_bytes([inp.buff[p + 10], inp.buff[p + 11]]) >> 10) & 1;
    let time = u32::from_le_bytes([
        inp.buff[p + 4],
        inp.buff[p + 5],
        inp.buff[p + 6],
        inp.buff[p + 7],
    ]) as f64
        * 1e-3;
    let stat = (u16::from_le_bytes([inp.buff[p + 10], inp.buff[p + 11]]) >> 12) & 3;
    let mut ret = 0;
    if stat == 1 {
        inp.l6frame.copy_from_slice(&inp.buff[p + 14..p + 14 + 250]);
        inp.l6tag = time;
        inp.mcssr.ftag = time;
        let frame = inp.l6frame;
        let mut mc = std::mem::take(&mut inp.mcssr);
        let mut ssr_store = std::mem::take(&mut inp.ssr);
        let mut l6e =
            |fr: &[u8]| -> i32 { crate::mcssr::decode_qzss_l6emsg(&mut mc, fr, &mut ssr_store) };
        ret = crate::l6route::decode_qzss_l6frame(&frame, msg == 0, inp.l6tag, Some(&mut l6e));
        inp.mcssr = mc;
        inp.ssr = ssr_store;
    }
    ret
}

/// fidelity: decode_ubx — checksum gate; only RXM-QZSSL6 is decoded in this lane
fn decode_ubx(inp: &mut UbxInput) -> i32 {
    let type_ = ((inp.buff[2] as u16) << 8) + inp.buff[3] as u16;
    if !checksum(&inp.buff, inp.len) {
        return -1;
    }
    #[allow(clippy::match_single_binding)]
    match type_ {
        ID_RXMQZSSL6 => decode_rxmqzssl6(inp),
        _ => 0,
    }
}

/// fidelity: input_ubx — byte-fed frame sync + length + dispatch
pub fn input_ubx(inp: &mut UbxInput, data: u8) -> i32 {
    if inp.nbyte == 0 {
        if !sync_ubx(&mut inp.buff, data) {
            return 0;
        }
        inp.nbyte = 2;
        return 0;
    }
    inp.buff[inp.nbyte] = data;
    inp.nbyte += 1;
    if inp.nbyte == 6 {
        inp.len = u16::from_le_bytes([inp.buff[4], inp.buff[5]]) as usize + 8;
        if inp.len > MAXRAWLEN {
            inp.nbyte = 0;
            return -1;
        }
    }
    if inp.nbyte < 6 || inp.nbyte < inp.len {
        return 0;
    }
    inp.nbyte = 0;
    decode_ubx(inp)
}
