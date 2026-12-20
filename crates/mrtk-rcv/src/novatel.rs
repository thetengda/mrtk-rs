//! fidelity: mrtk_rcv_novatel.c — frame machines + crc + dispatch skeleton.
//! IN PROGRESS port: sync/len/crc gates are complete (the negative-test
//! robustness surface); message decode lanes land corpus-driven — rangecmpb
//! and its track-stat chain first (ledger-tracked)

use crate::sbf::Raw;

pub const OEM4HLEN: usize = 28;
pub const MAXRAWLEN: usize = 8192;

/// fidelity: sync_oem4 — AA 44 12
fn sync_oem4(win: &mut [u8; 3], data: u8) -> bool {
    win[0] = win[1];
    win[1] = win[2];
    win[2] = data;
    win[0] == 0xAA && win[1] == 0x44 && win[2] == 0x12
}

/// fidelity: sync_oem3 — AA 44 11
fn sync_oem3(win: &mut [u8; 3], data: u8) -> bool {
    win[0] = win[1];
    win[1] = win[2];
    win[2] = data;
    win[0] == 0xAA && win[1] == 0x44 && win[2] == 0x11
}

/// fidelity: rtk_crc32 — the crc lane shared by the frame machines
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB88320 } else { crc >> 1 };
        }
    }
    crc
}

/// fidelity: decode_oem4 header gates — crc, time status, message form
pub fn decode_oem4(raw: &mut Raw) -> i32 {
    let len = raw.len;
    if len + 4 > raw.buff.len() {
        return -1;
    }
    let crcgot = u32::from_le_bytes(raw.buff[len..len + 4].try_into().unwrap());
    if crc32(&raw.buff[..len]) != crcgot {
        return -1;
    }
    let stat = raw.buff[13];
    let week = u16::from_le_bytes([raw.buff[14], raw.buff[15]]);
    if stat == 20 || week == 0 {
        return 0;
    }
    /* decode lanes (rangecmpb/rangeb/ephemerides) land corpus-driven */
    0
}

/// fidelity: input_oem4 — AA4412 sync, len at offset 8, crc-tail frame
pub fn input_oem4(raw: &mut Raw, data: u8) -> i32 {
    if raw.nbyte == 0 {
        let mut win = [raw.buff[0], raw.buff[1], raw.buff[2]];
        let hit = sync_oem4(&mut win, data);
        raw.buff[..3].copy_from_slice(&win);
        if hit {
            raw.nbyte = 3;
        }
        return 0;
    }
    if raw.nbyte < raw.buff.len() {
        raw.buff[raw.nbyte] = data;
    }
    raw.nbyte += 1;
    if raw.nbyte == 10 {
        raw.len = u16::from_le_bytes([raw.buff[8], raw.buff[9]]) as usize + OEM4HLEN;
        if raw.len > MAXRAWLEN - 4 {
            raw.nbyte = 0;
            return -1;
        }
    }
    if raw.nbyte < 10 || raw.nbyte < raw.len + 4 {
        return 0;
    }
    raw.nbyte = 0;
    decode_oem4(raw)
}

/// fidelity: input_oem3 — AA4411 sync, 4-byte length at offset 4
pub fn input_oem3(raw: &mut Raw, data: u8) -> i32 {
    if raw.nbyte == 0 {
        let mut win = [raw.buff[0], raw.buff[1], raw.buff[2]];
        let hit = sync_oem3(&mut win, data);
        raw.buff[..3].copy_from_slice(&win);
        if hit {
            raw.nbyte = 3;
        }
        return 0;
    }
    if raw.nbyte < raw.buff.len() {
        raw.buff[raw.nbyte] = data;
    }
    raw.nbyte += 1;
    if raw.nbyte == 8 {
        raw.len = u32::from_le_bytes(raw.buff[4..8].try_into().unwrap()) as usize + 12;
        if raw.len > MAXRAWLEN - 4 {
            raw.nbyte = 0;
            return -1;
        }
    }
    if raw.nbyte < 8 || raw.nbyte < raw.len {
        return 0;
    }
    raw.nbyte = 0;
    /* oem3 decode lanes land with the corpus seeds */
    0
}
