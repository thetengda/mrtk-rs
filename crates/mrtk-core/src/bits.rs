//! MSB-first bit access. fidelity: mrtk_bits.c getbitu/getbits/setbitu/setbits.

pub fn getbitu(buff: &[u8], pos: usize, len: usize) -> u32 {
    let mut bits = 0u32;
    for i in pos..pos + len {
        bits = (bits << 1) + u32::from((buff[i / 8] >> (7 - i % 8)) & 1);
    }
    bits
}

pub fn getbits(buff: &[u8], pos: usize, len: usize) -> i32 {
    let bits = getbitu(buff, pos, len);
    if len == 0 || len >= 32 || (bits & (1u32 << (len - 1))) == 0 {
        return bits as i32;
    }
    (bits | (!0u32 << len)) as i32
}

pub fn setbitu(buff: &mut [u8], pos: usize, len: usize, data: u32) {
    if len == 0 || len > 32 {
        return;
    }
    let mut mask = 1u32 << (len - 1);
    for i in pos..pos + len {
        if data & mask != 0 {
            buff[i / 8] |= 1u8 << (7 - i % 8);
        } else {
            buff[i / 8] &= !(1u8 << (7 - i % 8));
        }
        mask >>= 1;
    }
}

pub fn setbits(buff: &mut [u8], pos: usize, len: usize, data: i32) {
    if len == 0 || len > 32 {
        return;
    }
    let mut u = data as u32;
    if data < 0 {
        u |= 1u32 << (len - 1);
    } else {
        u &= !(1u32 << (len - 1));
    }
    setbitu(buff, pos, len, u);
}

/// fidelity: rtk_crc32 — NovAtel reflected CRC-32 with zero initial state.
pub fn crc32(buff: &[u8]) -> u32 {
    const POLYCRC32: u32 = 0xEDB88320;
    let mut crc = 0u32;
    for &byte in buff {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ POLYCRC32;
            } else {
                crc >>= 1;
            }
        }
    }
    crc
}

/// fidelity: rtk_crc24q — CRC-24Q used by SBAS/RTCM3 with zero initial state.
pub fn crc24q(buff: &[u8]) -> u32 {
    const POLY: u32 = 0x1864CFB;
    let mut crc = 0u32;
    for &byte in buff {
        crc ^= u32::from(byte) << 16;
        for _ in 0..8 {
            crc <<= 1;
            if crc & 0x1000000 != 0 {
                crc ^= POLY;
            }
            crc &= 0xFFFFFF;
        }
    }
    crc
}

/// fidelity: rtk_crc16 — CRC-16/CCITT-FALSE-style table result with zero seed.
pub fn crc16(buff: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in buff {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}
