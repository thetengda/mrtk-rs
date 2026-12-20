//! fidelity: mrtk_bits.c crc24q + mrtk_rtcm.c input_rtcm3 frame synchronization

/// crc-24q (qualcomm) table, generated from the polynomial
fn crc24q_table() -> [u32; 256] {
    let mut tbl = [0u32; 256];
    for (b, slot) in tbl.iter_mut().enumerate() {
        let mut crc = (b as u32) << 16;
        for _ in 0..8 {
            crc <<= 1;
            if crc & 0x1000000 != 0 {
                crc ^= 0x1864CFB;
            }
        }
        *slot = crc & 0xFFFFFF;
    }
    tbl
}

/// fidelity: rtk_crc24q
pub fn crc24q(buff: &[u8]) -> u32 {
    let tbl = crc24q_table();
    let mut crc = 0u32;
    for &b in buff {
        crc = ((crc << 8) & 0xFFFFFF) ^ tbl[(((crc >> 16) ^ b as u32) & 0xFF) as usize];
    }
    crc
}

/// fidelity: getbitu — MSB-first bit field read
pub fn getbitu(buff: &[u8], pos: usize, len: usize) -> u64 {
    let mut v = 0u64;
    for i in pos..pos + len {
        let byte = if i / 8 < buff.len() { buff[i / 8] } else { 0 };
        v = (v << 1) | (((byte >> (7 - i % 8)) & 1) as u64);
    }
    v
}

/// fidelity: setbitu — MSB-first bit field write
pub fn setbitu(buff: &mut [u8], pos: usize, len: usize, data: u64) {
    for i in pos..pos + len {
        let bit = (data >> (pos + len - 1 - i)) & 1;
        let byte = i / 8;
        let bpos = 7 - (i % 8);
        buff[byte] = (buff[byte] & !(1u8 << bpos)) | ((bit as u8) << bpos);
    }
}
