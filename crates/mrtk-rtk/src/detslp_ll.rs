//! LLI bit-level cycle-slip state machine — fidelity: mrtk_rtkpos.c detslp_ll
//! (#160, upstream RTKLIB #673). ssat.slip[f] byte packing: 0x03 epoch
//! slip/half-cycle flags, 0xC0 rover previous LLI, 0x30 base previous LLI
//! (bit positions MSB-first within the low byte). raw-decoder upper bits
//! (LLI_HALFS 0x80 u-blox, LLI_HALFA 0x40 NovAtel, 0x04 RT17) are stored as
//! part of the previous-LLI fields but must never reach the flag bits.

pub const DTTOL: f64 = 0.005;
pub const LLI_SLIP: u8 = 0x01;
pub const LLI_HALFC: u8 = 0x02;

/// one epoch of one receiver's LLI processing against the packed slip byte.
/// slip_byte: the ssat.slip[f] byte (packed); half: ssat.half[f] validity flag;
/// prev_pt: previous phase time of this receiver/frequency (seconds, 0=unset);
/// lli: raw observation LLI; obs_time/prev_pt in the same timebase; tt signed
/// epoch direction (forward positive). returns the updated packed byte and
/// half flag.
pub fn detslp_ll(
    slip_byte: u8,
    half: bool,
    prev_pt: f64,
    lli: u8,
    obs_time: f64,
    tt: f64,
    rcv: u8,
) -> (u8, bool) {
    if (obs_time - prev_pt).abs() < DTTOL {
        return (slip_byte, half);
    }
    // restore previous LLI — rover bits 6-7 (0xC0), base bits 4-5 (0x30)
    let prev_lli = if rcv == 1 {
        (slip_byte >> 6) & 0x3
    } else {
        (slip_byte >> 4) & 0x3
    };
    // slip by the cycle-slip flag — forward reads the current LLI, backward
    // the previous one
    let mut slip = if tt >= 0.0 { lli } else { prev_lli };
    // half-cycle transition: bit-2 parity change in either direction
    if (prev_lli & 2 != 0) != (lli & 2 != 0) {
        slip |= 1;
    }
    // save current LLI into the receiver's field — only the low two bits, the
    // upper raw-decoder bits must not leak into the flag bits (#160). upstream
    // stores the raw lli masked to 2 bits at the field position
    let mut byte = slip_byte;
    if rcv == 1 {
        byte = (byte & !0xC0) | ((lli & 0x3) << 6);
    } else {
        byte = (byte & !0x30) | ((lli & 0x3) << 4);
    }
    byte |= slip & (LLI_SLIP | LLI_HALFC);
    let half_new = lli & 2 == 0;
    (byte, half_new)
}
