//! fidelity: tests/utest/utest_clas_l6seq.c — CLAS L6 channels from several L6
//! frame files (#373). 12 scenarios verbatim.

use mrtk_clas::dispatch::{feed_byte, ChannelState};
use mrtk_clas::l6seq::{clas_l6_scan_file, clas_l6seq_build, L6Seq};
use std::io::Write;

const FRM: usize = 250;
const NFB: usize = 5;
const CLAS_CH_NUM: usize = 2;

fn setbitu(buff: &mut [u8], pos: usize, len: usize, data: u64) {
    for i in pos..pos + len {
        let bit = (data >> (pos + len - 1 - i)) & 1;
        let byte = i / 8;
        let bpos = 7 - (i % 8);
        buff[byte] = (buff[byte] & !(1u8 << bpos)) | ((bit as u8) << bpos);
    }
}

fn put_frame(fp: &mut impl Write, prn: u8, vid: u8, ptn: u8, sf: bool, st1: bool, tow: u64) {
    let mut f = [0u8; FRM];
    f[0] = 0x1A;
    f[1] = 0xCF;
    f[2] = 0xFC;
    f[3] = 0x1D;
    f[4] = prn;
    f[5] = (vid << 5) | ((ptn + 2) << 3) | (ptn << 1) | sf as u8;
    if st1 {
        setbitu(&mut f, 49, 12, 4073);
        setbitu(&mut f, 61, 4, 1);
        setbitu(&mut f, 65, 20, tow);
    } else if sf {
        setbitu(&mut f, 49, 12, 4073);
        setbitu(&mut f, 61, 4, 2);
    }
    fp.write_all(&f).unwrap();
}

fn dir() -> std::path::PathBuf {
    // parallel tests in one binary run on distinct named threads — key the temp
    // dir on the thread name so scenarios within a test share files but tests
    // never race each other
    let d = std::env::temp_dir().join(format!(
        "l6seq_{}_{}",
        std::process::id(),
        std::thread::current()
            .name()
            .unwrap_or("t")
            .replace(':', "_")
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn write_file_n(
    name: &str,
    prn: u8,
    ptn: u8,
    lead: usize,
    tow: &[u64],
    nfb: Option<&[usize]>,
) -> String {
    let path = dir().join(name);
    let mut fp = std::fs::File::create(&path).unwrap();
    for i in 0..lead {
        put_frame(&mut fp, prn, 5, ptn, i == 0, false, 0);
    }
    for (i, &t) in tow.iter().enumerate() {
        put_frame(&mut fp, prn, 5, ptn, true, true, t);
        let n = nfb.map(|v| v[i]).unwrap_or(NFB);
        for k in 1..n {
            put_frame(&mut fp, prn, 5, ptn, k % 5 == 0, false, 0);
        }
    }
    path.to_str().unwrap().to_string()
}

fn boff(lead: usize, k: usize) -> i64 {
    if k == 0 {
        0
    } else {
        (lead + NFB * k) as i64 * FRM as i64
    }
}

/// build channels; returns (nch, seqs, chof)
fn build(paths: &[String], l6mrg: bool) -> (usize, Vec<L6Seq>, Vec<i32>) {
    let files: Vec<_> = paths
        .iter()
        .map(|p| clas_l6_scan_file(p).unwrap_or_default())
        .collect();
    let mut seqs: Vec<L6Seq> = (0..CLAS_CH_NUM).map(|_| L6Seq::default()).collect();
    let mut chof = vec![-1i32; paths.len()];
    let nch = clas_l6seq_build(&files, l6mrg, &mut seqs, Some(&mut chof));
    (nch, seqs, chof)
}

fn seg_eq(seq: &L6Seq, paths: &[String], expect: &[(usize, i64, i64)]) -> bool {
    if seq.seg.len() != expect.len() {
        eprintln!("nseg {} expected {}", seq.seg.len(), expect.len());
        return false;
    }
    for (i, &(file, start, end)) in expect.iter().enumerate() {
        let s = seq.seg[i];
        if seq.path[s.file] != paths[file] || s.start != start || s.end != end {
            eprintln!(
                "seg{}: {} {}..{} expected {} {}..{}",
                i, seq.path[s.file], s.start, s.end, paths[file], start, end
            );
            return false;
        }
    }
    true
}

#[test]
fn golden_l6seq_scan_and_merge() {
    let d = dir();
    // (1) scan
    let scan = write_file_n(
        "l6seq_scan.l6d",
        199,
        0,
        3,
        &[100, 130, 130, 120, 160],
        None,
    );
    let f = clas_l6_scan_file(&scan).expect("(1) scan reads the file");
    assert_eq!((f.prn, f.ptn), (199, 0), "(1) PRN and pattern");
    assert_eq!(f.size, (3 + 5 * NFB) as i64 * FRM as i64, "(1) file size");
    assert_eq!(f.blk.len(), 3, "(1) advancing ST1 epochs only");
    assert_eq!([f.blk[0].t, f.blk[1].t, f.blk[2].t], [100.0, 130.0, 160.0]);
    assert_eq!(
        [f.blk[0].off, f.blk[1].off, f.blk[2].off],
        [0, boff(3, 1), boff(3, 4)]
    );
    assert!(
        clas_l6_scan_file(&d.join("missing").to_string_lossy()).is_none(),
        "(1) missing file"
    );

    // (2) handover within one pattern, reverse input order
    let a = write_file_n("l6seq_a.l6d", 199, 0, 0, &[0, 30, 60], None);
    let b = write_file_n("l6seq_b.l6d", 195, 0, 1, &[90, 120], None);
    let paths = vec![b.clone(), a.clone()];
    let (nch, seqs, chof) = build(&paths, false);
    assert_eq!((nch, chof[0], chof[1]), (1, 0, 0), "(2) one channel");
    let expect = [
        (1, 0, 3 * NFB as i64 * FRM as i64),
        (0, 0, (1 + 2 * NFB) as i64 * FRM as i64),
    ];
    assert!(
        seg_eq(&seqs[0], &paths, &expect),
        "(2) time order back to back"
    );
    let (nch, seqs, _) = build(&paths, true);
    assert_eq!(nch, 1);
    assert!(seg_eq(&seqs[0], &paths, &expect), "(2) same with l6mrg on");

    // (3) PRN coming back A, B, A
    let a = write_file_n("l6seq_a.l6d", 199, 0, 0, &[0, 30, 60, 180, 210], None);
    let b = write_file_n("l6seq_b.l6d", 195, 0, 0, &[90, 120, 150], None);
    let paths = vec![a.clone(), b.clone()];
    let (_, seqs, _) = build(&paths, false);
    let expect = [
        (0, 0, boff(0, 3)),
        (1, 0, 3 * NFB as i64 * FRM as i64),
        (0, boff(0, 3), 5 * NFB as i64 * FRM as i64),
    ];
    assert!(seg_eq(&seqs[0], &paths, &expect), "(3) A, B, A");

    // (4) overlap: stay on A, B from A's gap, stay on B
    let a = write_file_n("l6seq_a.l6d", 199, 0, 0, &[0, 30, 60, 90, 180, 210], None);
    let b = write_file_n(
        "l6seq_b.l6d",
        195,
        0,
        0,
        &[0, 30, 60, 90, 120, 150, 180, 210, 240],
        None,
    );
    let paths = vec![a.clone(), b.clone()];
    let (_, seqs, _) = build(&paths, false);
    let expect = [
        (0, 0, boff(0, 4)),
        (1, boff(0, 4), 9 * NFB as i64 * FRM as i64),
    ];
    assert!(
        seg_eq(&seqs[0], &paths, &expect),
        "(4) stay on A, fill gap from B, stay on B"
    );
}

#[test]
fn golden_l6seq_channels_and_edge() {
    // (5) l6mrg on: one channel per pattern in order of first appearance
    let f194 = write_file_n("l6seq_194.l6d", 194, 1, 0, &[30, 60], None);
    let f196 = write_file_n("l6seq_196.l6d", 196, 1, 0, &[90], None);
    let f199 = write_file_n("l6seq_199.l6d", 199, 0, 0, &[0, 30, 60, 90], None);
    let paths = vec![f196.clone(), f194.clone(), f199.clone()];
    let (nch, seqs, chof) = build(&paths, true);
    assert_eq!(
        (nch, chof[0], chof[1], chof[2]),
        (2, 1, 1, 0),
        "(5) earliest pattern on ch0"
    );
    assert!(
        seg_eq(&seqs[0], &paths, &[(2, 0, 4 * NFB as i64 * FRM as i64)]),
        "(5) ch0 content"
    );
    let expect1 = [
        (1, 0, 2 * NFB as i64 * FRM as i64),
        (0, 0, NFB as i64 * FRM as i64),
    ];
    assert!(seg_eq(&seqs[1], &paths, &expect1), "(5) ch1 content");
    // tie on first ST1: earlier file's pattern on ch0
    let f194b = write_file_n("l6seq_194.l6d", 194, 1, 0, &[0, 30, 60, 90], None);
    let paths = vec![f196.clone(), f194b.clone(), f199.clone()];
    let (nch, _, chof) = build(&paths, true);
    assert_eq!(
        (nch, chof[1], chof[2]),
        (2, 0, 1),
        "(5) tie: earlier file first"
    );

    // (6) l6mrg off: every file in channel 0 across patterns in time order
    let f194 = write_file_n("l6seq_194.l6d", 194, 1, 0, &[90, 120], None);
    let f199 = write_file_n("l6seq_199.l6d", 199, 0, 0, &[0, 30, 60], None);
    let paths = vec![f194.clone(), f199.clone()];
    let (nch, seqs, chof) = build(&paths, false);
    assert_eq!((nch, chof[0], chof[1]), (1, 0, 0), "(6) all on ch0");
    assert!(seqs[1].seg.is_empty(), "(6) ch1 empty");
    let expect = [
        (1, 0, 3 * NFB as i64 * FRM as i64),
        (0, 0, 2 * NFB as i64 * FRM as i64),
    ];
    assert!(
        seg_eq(&seqs[0], &paths, &expect),
        "(6) time order across patterns"
    );

    // (7) unusable files not used
    let mdc = {
        let path = dir().join("l6seq_mdc.l6d");
        let mut fp = std::fs::File::create(&path).unwrap();
        for _ in 0..5 {
            put_frame(&mut fp, 200, 2, 0, true, true, 0); // MADOCA vendor id
        }
        path.to_str().unwrap().to_string()
    };
    let nost1 = write_file_n("l6seq_nost1.l6d", 195, 0, 7, &[], None);
    let a = write_file_n("l6seq_a.l6d", 199, 0, 0, &[0, 30], None);
    let paths = vec![mdc, nost1, a];
    let (nch, _, chof) = build(&paths, false);
    assert_eq!(
        (nch, chof[0], chof[1], chof[2]),
        (1, -1, -1, 0),
        "(7) unusable files skipped"
    );

    // (8) week rollover inside a file and between files
    let a = write_file_n("l6seq_a.l6d", 199, 0, 0, &[604740, 604770, 0], None);
    let b = write_file_n("l6seq_b.l6d", 195, 0, 0, &[30, 60], None);
    let f = clas_l6_scan_file(&a).unwrap();
    assert_eq!(f.blk[2].t, 604800.0, "(8) rollover inside a file");
    let paths = vec![b.clone(), a.clone()];
    let (_, seqs, _) = build(&paths, false);
    let expect = [
        (1, 0, 3 * NFB as i64 * FRM as i64),
        (0, 0, 2 * NFB as i64 * FRM as i64),
    ];
    assert!(
        seg_eq(&seqs[0], &paths, &expect),
        "(8) next week's file after old"
    );

    // (9) one-file channel reads the whole file
    let f194 = write_file_n("l6seq_194.l6d", 194, 1, 0, &[90, 120], None); // scenario-(6) state
    let a = write_file_n("l6seq_a.l6d", 199, 0, 2, &[0, 30, 20], None);
    let paths = vec![f194, a.clone()];
    let (nch, seqs, chof) = build(&paths, true);
    assert_eq!((nch, chof[1]), (2, 0), "(9) channel of one file");
    assert!(
        seg_eq(
            &seqs[0],
            &paths,
            &[(1, 0, (2 + 3 * NFB) as i64 * FRM as i64)]
        ),
        "(9) whole file"
    );
}

#[test]
fn golden_l6seq_input_and_gaps() {
    // (10) input feeds decoder the segment bytes in order — A, B, A
    let a = write_file_n("l6seq_a.l6d", 199, 0, 0, &[0, 30, 60, 270, 300], None);
    let b = write_file_n(
        "l6seq_b.l6d",
        195,
        0,
        0,
        &[90, 120, 150, 180, 210, 240],
        None,
    );
    let paths = vec![a.clone(), b.clone()];
    let (_, mut seqs, _) = build(&paths, false);
    let mut ch = ChannelState::default();
    let mut prns: Vec<u8> = Vec::new();
    while let Some(byte) = seqs[0].getc() {
        feed_byte(&mut ch, byte, 2441);
        if ch.delivery != 0 && prns.last() != Some(&ch.delivery) {
            prns.push(ch.delivery);
        }
    }
    assert_eq!(prns, vec![199, 195, 199], "(10) decoder sees A, B, A");
    assert!(seqs[0].getc().is_none(), "(10) end stays end");

    // (11) lost ST1: A block 30 runs 60 frames — B's block inside skipped
    let a = write_file_n("l6seq_a.l6d", 199, 0, 0, &[0, 30, 90], Some(&[30, 60, 30]));
    let b = write_file_n(
        "l6seq_b.l6d",
        195,
        0,
        0,
        &[0, 30, 60, 90, 120],
        Some(&[30, 30, 30, 30, 30]),
    );
    let f = clas_l6_scan_file(&a).unwrap();
    assert_eq!(
        [f.blk[0].nfrm, f.blk[1].nfrm, f.blk[2].nfrm],
        [30, 60, 30],
        "(11) frames per block"
    );
    let paths = vec![a.clone(), b.clone()];
    let (_, seqs, _) = build(&paths, false);
    let fr = FRM as i64;
    let expect = [(0, 0, 120 * fr), (1, 120 * fr, 150 * fr)];
    assert!(
        seg_eq(&seqs[0], &paths, &expect),
        "(11) B 60 skipped, A kept at 90, B after A ends"
    );
    // 2-frame shortfall does not hide B's block 60
    let a = write_file_n("l6seq_a.l6d", 199, 0, 0, &[0, 30, 90], Some(&[30, 28, 30]));
    let paths = vec![a, b.clone()];
    let (_, seqs, _) = build(&paths, false);
    let expect2 = [(0, 0, 58 * fr), (1, 60 * fr, 150 * fr)];
    assert!(
        seg_eq(&seqs[0], &paths, &expect2),
        "(11) shortfall does not hide B 60"
    );

    // (12) leading frames dropped when overlapping, kept when not
    let a = write_file_n("l6seq_a.l6d", 199, 0, 0, &[0, 30], Some(&[30, 30]));
    let b = write_file_n("l6seq_b.l6d", 195, 0, 15, &[60, 90], Some(&[30, 30]));
    let f = clas_l6_scan_file(&b).unwrap();
    assert_eq!(
        (f.nlead, f.st1off, f.blk[0].off),
        (15, 15 * fr, 0),
        "(12) lead scan"
    );
    let paths = vec![a.clone(), b.clone()];
    let (_, seqs, _) = build(&paths, false);
    let expect = [(0, 0, 60 * fr), (1, 15 * fr, 75 * fr)];
    assert!(
        seg_eq(&seqs[0], &paths, &expect),
        "(12) overlapping leads dropped"
    );
    let b2 = write_file_n("l6seq_b.l6d", 195, 0, 5, &[70, 100], Some(&[30, 30]));
    let paths = vec![a.clone(), b2];
    let (_, seqs, _) = build(&paths, false);
    let expect2 = [(0, 0, 60 * fr), (1, 0, 65 * fr)];
    assert!(
        seg_eq(&seqs[0], &paths, &expect2),
        "(12) non-overlapping leads kept"
    );
}
