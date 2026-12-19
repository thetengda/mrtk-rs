//! utest parity: t_ntrip chunk-codec portion — exact byte vectors from the upstream test.

use mrtk_stream::chunk::{chunk_decode, chunk_encode, ChunkDec};

fn decode_all(input: &[u8], outcap: usize) -> (ChunkDec, Vec<u8>, i32) {
    let mut dec = ChunkDec::new();
    let mut out = vec![0u8; outcap];
    let (nw, _consumed) = chunk_decode(&mut dec, input, &mut out).unwrap_or((0, 0));
    out.truncate(nw);
    (dec, out, nw as i32)
}

#[test]
fn chunk_decode_single() {
    let (dec, out, nd) = decode_all(b"5\r\nHello\r\n0\r\n\r\n", 64);
    assert_eq!(nd, 5);
    assert_eq!(&out, b"Hello");
    assert_eq!(dec.state, 3);
}

#[test]
fn chunk_decode_multi() {
    let (dec, out, nd) = decode_all(b"5\r\nHello\r\n6\r\n World\r\n0\r\n\r\n", 64);
    assert_eq!(nd, 11);
    assert_eq!(&out, b"Hello World");
    assert_eq!(dec.state, 3);
}

#[test]
fn chunk_decode_partial() {
    // feed one byte at a time — incremental state machine
    let input = b"a\r\n0123456789\r\n0\r\n\r\n";
    let mut dec = ChunkDec::new();
    let mut outall = Vec::new();
    let mut consumed_total = 0usize;
    for i in 0..input.len() {
        let mut out = [0u8; 64];
        if let Ok((nw, consumed)) = chunk_decode(&mut dec, &input[i..i + 1], &mut out) {
            let _ = consumed;
            outall.extend_from_slice(&out[..nw]);
        }
        consumed_total = i + 1;
    }
    let _ = consumed_total;
    assert_eq!(outall.len(), 10);
    assert_eq!(&outall, b"0123456789");
    assert_eq!(dec.state, 3);
}

#[test]
fn chunk_decode_zero() {
    let (dec, out, nd) = decode_all(b"0\r\n\r\n", 64);
    assert_eq!(nd, 0);
    assert!(out.is_empty());
    assert_eq!(dec.state, 3);
}

#[test]
fn chunk_decode_hex_upper() {
    let (dec, out, nd) = decode_all(b"1A\r\nabcdefghijklmnopqrstuvwxyz\r\n0\r\n\r\n", 64);
    assert_eq!(nd, 26);
    assert_eq!(&out, b"abcdefghijklmnopqrstuvwxyz");
    assert_eq!(dec.state, 3);
}

#[test]
fn chunk_decode_extension() {
    let (dec, out, nd) = decode_all(b"5;ext=1\r\nHello\r\n0\r\n\r\n", 64);
    let _ = dec;
    assert_eq!(nd, 5);
    assert_eq!(&out, b"Hello");
}

#[test]
fn chunk_decode_output_limited() {
    let input = b"a\r\n0123456789\r\n0\r\n\r\n";
    let mut dec = ChunkDec::new();
    let mut out = [0u8; 5];
    let (nw, consumed) = chunk_decode(&mut dec, input, &mut out).unwrap();
    assert_eq!(nw, 5);
    assert_eq!(&out, b"01234");
    // second call continues where the first stopped — fidelity: output-limited resume
    let (nw2, _c2) = chunk_decode(&mut dec, &input[consumed..], &mut out).unwrap();
    assert_eq!(nw2, 5);
    assert_eq!(&out, b"56789");
}

#[test]
fn chunk_encode_basic() {
    let mut out = [0u8; 64];
    let n = chunk_encode(&mut out, b"Hello").unwrap();
    assert!(n > 0);
    assert_eq!(&out[..10], b"5\r\nHello\r\n");
    assert_eq!(n, 10);
}

#[test]
fn chunk_encode_empty() {
    let mut out = [0u8; 64];
    let n = chunk_encode(&mut out, b"").unwrap();
    assert_eq!(&out[..5], b"0\r\n\r\n");
    assert_eq!(n, 5);
}

#[test]
fn chunk_encode_buffer_too_small() {
    let mut out = [0u8; 4];
    assert!(chunk_encode(&mut out, b"Hello").is_err());
}

use mrtk_stream::chunk::{http_find_header, http_header_end, http_status_code};

#[test]
fn chunk_roundtrip() {
    let original = b"RTCM3 correction data payload for GNSS";
    let mut encoded = [0u8; 128];
    let mut elen = chunk_encode(&mut encoded, original).unwrap();
    // zero-length terminator appended — fidelity: upstream writes it in the same buffer
    let tlen = chunk_encode(&mut encoded[elen..], b"").unwrap();
    elen += tlen;
    let mut dec = ChunkDec::new();
    let mut decoded = [0u8; 128];
    let (dlen, _c) = chunk_decode(&mut dec, &encoded[..elen], &mut decoded).unwrap();
    assert_eq!(dlen, original.len());
    assert_eq!(&decoded[..dlen], original);
    assert_eq!(dec.state, 3);
}

#[test]
fn chunk_decode_final_trailer_split() {
    let mut dec = ChunkDec::new();
    let mut out = [0u8; 64];
    let (n1, _) = chunk_decode(&mut dec, b"0\r\n\r", &mut out).unwrap();
    assert_eq!(n1, 0);
    assert_eq!(dec.state, 4); // in final_trail waiting for \n
    let (n2, _) = chunk_decode(&mut dec, b"\n", &mut out).unwrap();
    assert_eq!(n2, 0);
    assert_eq!(dec.state, 3);
}

#[test]
fn chunk_decode_header_too_long() {
    use mrtk_stream::chunk::CHUNK_HDR_MAX;
    let mut dec = ChunkDec::new();
    let mut input = vec![b'F'; CHUNK_HDR_MAX + 1];
    input.push(b'\r');
    input.push(b'\n');
    let mut out = [0u8; 64];
    assert!(chunk_decode(&mut dec, &input, &mut out).is_err());
}

#[test]
fn test_http_header_end() {
    let hdr = b"HTTP/1.1 200 OK\r\nContent-Type: gnss/data\r\n\r\nBODY";
    let off = http_header_end(hdr);
    assert_eq!(off, 44);
    assert_eq!(&hdr[off..off + 4], b"BODY");
    let inc = b"HTTP/1.1 200 OK\r\nContent-Type: gnss/data\r\n";
    assert_eq!(http_header_end(inc), 0);
}

#[test]
fn test_http_status_code() {
    assert_eq!(http_status_code(b"HTTP/1.1 200 OK\r\n"), 200);
    assert_eq!(http_status_code(b"HTTP/1.1 401 Unauthorized\r\n"), 401);
    assert_eq!(http_status_code(b"ICY 200 OK\r\n"), 0);
}

#[test]
fn test_http_find_header() {
    let hdr = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Type: gnss/data\r\nNtrip-Version: Ntrip/2.0\r\n\r\n";
    assert_eq!(
        http_find_header(hdr, "Transfer-Encoding"),
        Some(&b"chunked"[..])
    );
    assert_eq!(
        http_find_header(hdr, "Content-Type"),
        Some(&b"gnss/data"[..])
    );
    assert_eq!(
        http_find_header(hdr, "Ntrip-Version"),
        Some(&b"Ntrip/2.0"[..])
    );
    // case-insensitive — fidelity: strncasecmp
    assert_eq!(
        http_find_header(hdr, "transfer-encoding"),
        Some(&b"chunked"[..])
    );
}
