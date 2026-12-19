//! HTTP chunked transfer encoding — fidelity: src/stream/ntrip_chunk.h
//! chunk_decode/chunk_encode byte-exact port.

pub const CHUNK_HDR_MAX: usize = 16;
pub const CHUNK_SIZE_MAX: u32 = 0xFFFFFF;

/// chunked transfer decoder state — fidelity: chunk_dec_t
pub struct ChunkDec {
    pub state: i32, // 0:size, 1:data, 2:trail, 3:done, 4:final_trail
    pub remain: i32,
    pub hdr: [u8; CHUNK_HDR_MAX],
    pub nhdr: i32, // -1: frozen after extension
    pub at_sol: i32,
}

impl ChunkDec {
    pub fn new() -> Self {
        ChunkDec {
            state: 0,
            remain: 0,
            hdr: [0; CHUNK_HDR_MAX],
            nhdr: 0,
            at_sol: 1,
        }
    }
}

impl Default for ChunkDec {
    fn default() -> Self {
        Self::new()
    }
}

fn hexval(h: u8) -> Option<u32> {
    match h {
        b'0'..=b'9' => Some((h - b'0') as u32),
        b'a'..=b'f' => Some((h - b'a' + 10) as u32),
        b'A'..=b'F' => Some((h - b'A' + 10) as u32),
        _ => None,
    }
}

/// incremental decoder — fidelity: chunk_decode; consumes from input slice,
/// returns (bytes_written, input_consumed) or Err on malformed input
#[allow(clippy::result_unit_err)]
pub fn chunk_decode(
    dec: &mut ChunkDec,
    input: &[u8],
    out: &mut [u8],
) -> Result<(usize, usize), ()> {
    let mut pos = 0usize; // read position in input
    let mut nw = 0usize; // bytes written to out
    let nout = out.len();

    while pos < input.len() && dec.state != 3 {
        match dec.state {
            0 => {
                // SIZE: accumulate hex digits until \n
                let mut progressed = false;
                while pos < input.len() {
                    let c = input[pos];
                    pos += 1;
                    progressed = true;
                    if c == b'\n' {
                        let mut size: u32 = 0;
                        let mut ndigits = 0;
                        let nhex = if dec.nhdr >= 0 {
                            dec.nhdr as usize
                        } else {
                            // frozen: digits up to the nul terminator
                            dec.hdr
                                .iter()
                                .position(|&b| b == 0)
                                .unwrap_or(CHUNK_HDR_MAX)
                        };
                        let valid = true;
                        for &hb in dec.hdr.iter().take(nhex) {
                            match hexval(hb) {
                                Some(d) => {
                                    size = (size << 4) | d;
                                    ndigits += 1;
                                }
                                None => break,
                            }
                        }
                        dec.nhdr = 0;
                        if ndigits == 0 || size > CHUNK_SIZE_MAX {
                            return Err(());
                        }
                        let _ = valid;
                        dec.remain = size as i32;
                        if dec.remain == 0 {
                            dec.state = 4;
                            dec.at_sol = 1;
                        } else {
                            dec.state = 1;
                        }
                        break;
                    }
                    if dec.nhdr >= 0 {
                        if hexval(c).is_some() {
                            if (dec.nhdr as usize) < CHUNK_HDR_MAX - 1 {
                                dec.hdr[dec.nhdr as usize] = c;
                                dec.nhdr += 1;
                            } else {
                                return Err(()); // too many hex digits — malformed
                            }
                        } else if c != b'\r' {
                            // non-hex non-CR: freeze accumulation (extension)
                            dec.hdr[dec.nhdr as usize] = 0;
                            dec.nhdr = -1;
                        }
                    }
                }
                let _ = progressed;
            }
            1 => {
                // DATA: copy chunk payload
                let avail = (input.len() - pos).min(dec.remain as usize);
                let space = nout - nw;
                let copy = avail.min(space);
                if copy > 0 {
                    out[nw..nw + copy].copy_from_slice(&input[pos..pos + copy]);
                    nw += copy;
                    pos += copy;
                    dec.remain -= copy as i32;
                }
                if dec.remain == 0 {
                    dec.state = 2;
                }
                if nw >= nout {
                    return Ok((nw, pos));
                }
                // need more input
                if pos >= input.len() {
                    return Ok((nw, pos));
                }
            }
            2 => {
                // TRAIL: consume the \r\n after chunk data
                while pos < input.len() {
                    let c = input[pos];
                    pos += 1;
                    if c == b'\n' {
                        dec.state = 0;
                        break;
                    }
                }
            }
            4 => {
                // FINAL_TRAIL: consume trailer lines until an empty line — fidelity:
                // upstream tracks at_sol; blank line terminates to state 3
                while pos < input.len() {
                    let c = input[pos];
                    pos += 1;
                    if c == b'\n' {
                        if dec.at_sol == 1 {
                            dec.state = 3; // empty line — done
                            break;
                        }
                        dec.at_sol = 1;
                    } else if c != b'\r' {
                        dec.at_sol = 0;
                    }
                }
            }
            _ => break,
        }
    }
    Ok((nw, pos))
}

/// encoder — fidelity: chunk_encode: "sizehex\r\n<payload>" or the zero terminator;
/// returns bytes written or Err if the buffer is too small
#[allow(clippy::result_unit_err)]
pub fn chunk_encode(out: &mut [u8], data: &[u8]) -> Result<usize, ()> {
    let hdr = format!("{:x}\r\n", data.len());
    let need = hdr.len() + data.len() + 2;
    // fidelity: upstream writes hdr + payload + trailing \r\n; empty chunk is the
    // terminator "0\r\n\r\n"
    if out.len() < need {
        return Err(());
    }
    let mut n = 0;
    out[n..n + hdr.len()].copy_from_slice(hdr.as_bytes());
    n += hdr.len();
    out[n..n + data.len()].copy_from_slice(data);
    n += data.len();
    out[n] = b'\r';
    out[n + 1] = b'\n';
    n += 2;
    Ok(n)
}

/// header terminator scan — fidelity: http_header_end; returns offset past \r\n\r\n or 0
pub fn http_header_end(buff: &[u8]) -> usize {
    if buff.len() < 4 {
        return 0;
    }
    for i in 0..=buff.len() - 4 {
        if buff[i] == b'\r' && buff[i + 1] == b'\n' && buff[i + 2] == b'\r' && buff[i + 3] == b'\n'
        {
            return i + 4;
        }
    }
    0
}

/// status line parse — fidelity: http_status_code; exactly 3 digits after the first
/// space of an HTTP/ line, 0 otherwise (ICY/RTSP lines return 0 upstream)
pub fn http_status_code(buff: &[u8]) -> i32 {
    let nb = buff.len();
    if nb < 12 || !buff.starts_with(b"HTTP/") {
        return 0;
    }
    for i in 5..nb {
        if buff[i] == b' ' {
            if i + 3 >= nb {
                return 0;
            }
            let d = |k: usize| buff[k].wrapping_sub(b'0');
            if (1..=3).all(|k| buff[i + k].is_ascii_digit()) {
                return (d(i + 1) as i32) * 100 + (d(i + 2) as i32) * 10 + d(i + 3) as i32;
            }
            return 0;
        }
    }
    0
}

/// case-insensitive line-anchored header field lookup — fidelity: http_find_header;
/// value trimmed of leading whitespace, terminated at \r/\n
pub fn http_find_header<'a>(buff: &'a [u8], name: &str) -> Option<&'a [u8]> {
    let nb = buff.len();
    let nlen = name.len();
    let lower = name
        .as_bytes()
        .iter()
        .map(|c| c.to_ascii_lowercase())
        .collect::<Vec<_>>();
    let mut p = 0usize;
    while p < nb {
        if p + nlen < nb
            && buff[p..p + nlen]
                .iter()
                .map(|c| c.to_ascii_lowercase())
                .eq(lower.iter().copied())
            && buff[p + nlen] == b':'
        {
            let mut v = p + nlen + 1;
            while v < nb && (buff[v] == b' ' || buff[v] == b'\t') {
                v += 1;
            }
            let start = v;
            while v < nb && buff[v] != b'\r' && buff[v] != b'\n' {
                v += 1;
            }
            return Some(&buff[start..v]);
        }
        while p < nb && buff[p] != b'\n' {
            p += 1;
        }
        if p < nb {
            p += 1;
        }
    }
    None
}
