//! fidelity: mrtk_bits.c crc24q + mrtk_rtcm.c input_rtcm3 frame synchronization

/// fidelity: rtk_crc24q
pub fn crc24q(buff: &[u8]) -> u32 {
    mrtk_core::bits::crc24q(buff)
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
