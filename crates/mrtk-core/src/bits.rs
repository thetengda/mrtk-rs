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
