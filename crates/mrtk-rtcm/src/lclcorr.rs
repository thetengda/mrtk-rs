//! fidelity: mrtk_rtcm3_local_corr.c — local tropospheric/ionospheric correction
//! grid messages (types 2001-2016). The tropospheric grid path is implemented;
//! ionospheric correction consumption is currently a null-guarded no-op.

use crate::frame::{getbitu, setbitu};
use crate::rtcm::{rtcm_lclblk, Rtcm};
use mrtk_core::coord::pos2ecef;
use mrtk_core::time::Gtime;

pub const MAXBLK: usize = 32;
pub const MAXTRPSTA: usize = 512;
const TOW_LSB: f64 = 30.0;
const BTYPE_GRID: i32 = 0;
const TRP_BLKSIZE: f64 = 4.0;
const TRP_BAS_LSB: f64 = 0.1;
const TRP_DET_LSB: f64 = 0.002;
const TRP_STD_LSB: f64 = 0.002;
const TRP_STD_MAX: f64 = 0.256;
const D2R: f64 = std::f64::consts::PI / 180.0;

fn gn(gp: i32) -> i32 {
    if gp == 1 {
        64
    } else {
        16
    }
}

#[derive(Clone)]
pub struct Trp {
    pub time: Gtime,
    pub trp: [f64; 3],
    pub std: [f64; 3],
}

impl Default for Trp {
    fn default() -> Self {
        Trp {
            time: Gtime::default(),
            trp: [0.0; 3],
            std: [0.0; 3],
        }
    }
}

#[derive(Clone, Default)]
pub struct SiteTrp {
    pub ecef: [f64; 3],
    pub trpd: Trp,
}

#[derive(Clone)]
pub struct BlkInf {
    pub btype: i32,
    pub bn: i32,
    pub bs: f64,
    pub gpitch: i32,
    pub mask: [u32; 2],
    pub n: usize,
    pub bpos: [f64; 3],
    pub grid: Vec<[f64; 3]>,
    pub gp: Vec<i32>,
}

impl Default for BlkInf {
    fn default() -> Self {
        BlkInf {
            btype: 0,
            bn: 0,
            bs: 0.0,
            gpitch: 0,
            mask: [0; 2],
            n: 0,
            bpos: [0.0; 3],
            grid: vec![[0.0; 3]; MAXTRPSTA],
            gp: vec![0; MAXTRPSTA],
        }
    }
}

/// fidelity: initblkinf — grid positions of the mask-selected points
pub fn initblkinf(b: &mut BlkInf) {
    let gr = (gn(b.gpitch) as f64).sqrt() as usize;
    let br = (360.0 / b.bs) as i32;
    b.bpos[0] = 90.0 - (b.bn / br) as f64 * b.bs;
    b.bpos[1] = (b.bn % br) as f64 * b.bs;
    if b.bpos[1] >= 180.0 {
        b.bpos[1] -= 360.0;
    }
    b.bpos[0] *= D2R;
    b.bpos[1] *= D2R;
    b.n = 0;
    if b.btype == BTYPE_GRID {
        let gridsize = b.bs / gr as f64;
        for i in 0..gr * gr {
            let inmask = if i < 32 {
                (b.mask[0] >> i) & 1 != 0
            } else {
                (b.mask[1] >> (i - 32)) & 1 != 0
            };
            if !inmask {
                continue;
            }
            b.grid[b.n][0] = b.bpos[0] - ((i / gr) as f64 * gridsize) * D2R;
            b.grid[b.n][1] = b.bpos[1] + ((i % gr) as f64 * gridsize) * D2R;
            b.grid[b.n][2] = 0.0;
            b.gp[b.n] = i as i32;
            b.n += 1;
        }
    }
}

pub struct LclBlock {
    pub outtn: usize,
    pub outin: usize,
    pub tnum: usize,
    pub inum: usize,
    pub tblkinf: Vec<BlkInf>,
    pub tstat: Vec<Vec<SiteTrp>>,
}

impl Default for LclBlock {
    fn default() -> Self {
        Self::new()
    }
}

impl LclBlock {
    pub fn new() -> Self {
        LclBlock {
            outtn: 0,
            outin: 0,
            tnum: 0,
            inum: 0,
            tblkinf: vec![BlkInf::default(); MAXBLK],
            tstat: vec![vec![SiteTrp::default(); MAXTRPSTA]; MAXBLK],
        }
    }
}

/// fidelity: decode_lclhead — message number skipped (partially decoded), GPS
/// epoch time in TOW_LSB units resolved against rtcm.time's week
fn decode_lclhead(rtcm: &mut Rtcm, type_: i32, blkinf: &mut BlkInf) -> usize {
    let mut p = 24usize;
    p += 12; // message no
    let tow = getbitu(&rtcm.buff, p, 15) as f64 * TOW_LSB;
    p += 15;
    let (mut wn, _) = rtcm.time.time2gpst();
    let mut ntime = Gtime::gpst(wn, tow);
    // week-rollover guard against the previous message time is upstream-static;
    // current simplification: use the stream time only
    let _ = &mut wn;
    let _ = &mut ntime;
    rtcm.time = Gtime::gpst(wn, tow);

    if type_ == 2001 || type_ == 2011 {
        blkinf.bn = getbitu(&rtcm.buff, p, 12) as i32;
        p += 12;
        blkinf.bs = TRP_BLKSIZE;
    } else if (2002..=2006).contains(&type_) || (2012..=2016).contains(&type_) {
        blkinf.bn = getbitu(&rtcm.buff, p, 14) as i32;
        p += 14;
        blkinf.bs = 2.0; // ION_BLKSIZE
    }
    if (2001..=2006).contains(&type_) {
        blkinf.gpitch = getbitu(&rtcm.buff, p, 1) as i32;
        p += 1;
        if blkinf.gpitch != 0 {
            blkinf.mask[0] = getbitu(&rtcm.buff, p, 32) as u32;
            p += 32;
            blkinf.mask[1] = getbitu(&rtcm.buff, p, 32) as u32;
            p += 32;
        } else {
            blkinf.mask[0] = getbitu(&rtcm.buff, p, 16) as u32;
            p += 16;
        }
        blkinf.btype = BTYPE_GRID;
        initblkinf(blkinf);
    }
    if type_ == 2011 {
        blkinf.btype = 1;
        initblkinf(blkinf);
        blkinf.n = getbitu(&rtcm.buff, p, 9) as usize;
        p += 9;
    } else if (2012..=2016).contains(&type_) {
        blkinf.btype = 1;
        initblkinf(blkinf);
        blkinf.n = getbitu(&rtcm.buff, p, 8) as usize;
        p += 8;
    }
    p
}

/// fidelity: decode_lcltrop — returns 12 on success
pub fn decode_lcltrop(rtcm: &mut Rtcm, type_: i32) -> i32 {
    rtcm_lclblk(rtcm);
    let mut tmp = BlkInf::default();
    let p0 = decode_lclhead(rtcm, type_, &mut tmp);
    let mut p = p0;
    let tnum = rtcm.lclblk.as_ref().unwrap().tnum;
    let mut ctnum = tnum;
    for i in 0..tnum {
        if rtcm.lclblk.as_ref().unwrap().tblkinf[i].bn == tmp.bn {
            ctnum = i;
            break;
        }
    }
    // station list and corrections must fit the message
    if p + 6 + tmp.n * if type_ == 2011 { 36 } else { 12 } > rtcm.len * 8 {
        return -1;
    }
    if ctnum >= MAXBLK && ctnum == tnum && tnum >= MAXBLK {
        return -1;
    }
    let newblk = ctnum == rtcm.lclblk.as_ref().unwrap().tnum;
    if newblk {
        rtcm.lclblk.as_mut().unwrap().tnum += 1;
    }
    rtcm.lclblk.as_mut().unwrap().tblkinf[ctnum] = tmp.clone();

    let base = getbitu(&rtcm.buff, p, 6) as f64 * TRP_BAS_LSB;
    p += 6;
    for i in 0..tmp.n {
        let tp = if type_ == 2001 { tmp.gp[i] as usize } else { i };
        let trp = getbitu(&rtcm.buff, p, 9) as f64 * TRP_DET_LSB;
        p += 9;
        let ind = getbitu(&rtcm.buff, p, 3);
        p += 3;
        if ind == 7 {
            continue;
        }
        // zenith hydrostatic delay
        let zazel = [0.0, std::f64::consts::PI / 2.0];
        let zhd = mrtk_models::atmos::tropmodel(&tmp.grid[i], &zazel, 0.0);
        let ecef = pos2ecef(&tmp.grid[i]);
        let lb = rtcm.lclblk.as_mut().unwrap();
        lb.tstat[ctnum][tp].trpd.time = rtcm.time;
        lb.tstat[ctnum][tp].trpd.trp[0] = trp + base + zhd;
        lb.tstat[ctnum][tp].trpd.std[0] = TRP_STD_LSB * 2f64.powi(ind as i32);
        lb.tstat[ctnum][tp].ecef = ecef;
    }
    12
}

/// fidelity: encode_lclhead
fn encode_lclhead(rtcm: &mut Rtcm, type_: i32, blkinf: &BlkInf) -> usize {
    let mut p = 24usize;
    setbitu(&mut rtcm.buff, p, 12, type_ as u64);
    p += 12;
    let (_, tow) = rtcm.time.time2gpst();
    let epoch = (tow / TOW_LSB + 0.5).floor() as u64;
    setbitu(&mut rtcm.buff, p, 15, epoch);
    p += 15;
    if type_ == 2001 || type_ == 2011 {
        setbitu(&mut rtcm.buff, p, 12, blkinf.bn as u64);
        p += 12;
    } else if (2002..=2006).contains(&type_) || (2012..=2016).contains(&type_) {
        setbitu(&mut rtcm.buff, p, 14, blkinf.bn as u64);
        p += 14;
    }
    if (2001..=2006).contains(&type_) {
        setbitu(&mut rtcm.buff, p, 1, blkinf.gpitch as u64);
        p += 1;
        if blkinf.gpitch != 0 {
            setbitu(&mut rtcm.buff, p, 32, blkinf.mask[0] as u64);
            p += 32;
            setbitu(&mut rtcm.buff, p, 32, blkinf.mask[1] as u64);
            p += 32;
        } else {
            setbitu(&mut rtcm.buff, p, 16, blkinf.mask[0] as u64);
            p += 16;
        }
    }
    if type_ == 2011 {
        setbitu(&mut rtcm.buff, p, 9, blkinf.n as u64);
        p += 9;
    } else if (2012..=2016).contains(&type_) {
        setbitu(&mut rtcm.buff, p, 8, blkinf.n as u64);
        p += 8;
    }
    p
}

/// fidelity: encode_lcltrop — returns 1 on success; rtcm.len set to payload+3
pub fn encode_lcltrop(rtcm: &mut Rtcm, type_: i32) -> i32 {
    if rtcm.lclblk.is_none() {
        return 0;
    }
    let outtn = rtcm.lclblk.as_ref().unwrap().outtn;
    let blkinf = rtcm.lclblk.as_ref().unwrap().tblkinf[outtn].clone();
    let mut base: i64 = -1;
    let mut n = 0usize;
    let mut zwd = [0.0f64; MAXTRPSTA];
    let zazel = [0.0, std::f64::consts::PI / 2.0];
    for i in 0..blkinf.n {
        let tp = if type_ == 2001 {
            blkinf.gp[i] as usize
        } else {
            i
        };
        let trpp = &rtcm.lclblk.as_ref().unwrap().tstat[outtn][tp].trpd;
        if rtcm.time.timediff(&trpp.time) > 0.0 || trpp.time.sec == 0 {
            continue;
        }
        rtcm.time = trpp.time;
        let zhd = mrtk_models::atmos::tropmodel(&blkinf.grid[tp], &zazel, 0.0);
        zwd[i] = trpp.trp[0] - zhd;
        if base < 0 || base > (zwd[i] / TRP_BAS_LSB) as i64 {
            base = (zwd[i] / TRP_BAS_LSB) as i64;
        }
        n += 1;
    }
    if n == 0 {
        return 0;
    }
    let mut p = encode_lclhead(rtcm, type_, &blkinf);
    setbitu(&mut rtcm.buff, p, 6, base as u64);
    p += 6;
    for i in 0..blkinf.n {
        let tp = if type_ == 2001 {
            blkinf.gp[i] as usize
        } else {
            i
        };
        let trpp = rtcm.lclblk.as_ref().unwrap().tstat[outtn][tp].trpd.clone();
        if trpp.std[0] == 0.0 {
            continue;
        }
        let mut detail = ((zwd[i] - base as f64 * TRP_BAS_LSB) / TRP_DET_LSB) as u64;
        let mut stdev = ((trpp.std[0] / TRP_STD_LSB).ln() / std::f64::consts::LN_2) as u64;
        if zwd[i] < base as f64 * TRP_BAS_LSB {
            detail = 0;
            stdev = 7;
        } else if TRP_STD_MAX <= trpp.std[0] {
            stdev = 7;
        }
        setbitu(&mut rtcm.buff, p, 9, detail);
        p += 9;
        setbitu(&mut rtcm.buff, p, 3, stdev);
        p += 3;
    }
    rtcm.nbit = p;
    1
}

/// ionospheric correction path — currently a null-guarded no-op
pub fn decode_lcliono(_rtcm: &mut Rtcm, _type: i32) -> i32 {
    0
}
pub fn encode_lcliono(rtcm: &mut Rtcm, _type: i32) -> i32 {
    if rtcm.lclblk.is_none() {
        return 0;
    }
    0
}

/// distance between two ecef positions (m) — fidelity: posdist
fn posdist(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

pub struct StatT {
    pub time: Vec<Gtime>,
    pub nst: usize,
    pub strp: Vec<SiteTrp>,
}

impl Default for StatT {
    fn default() -> Self {
        StatT {
            time: vec![Gtime::default(); 256],
            nst: 0,
            strp: vec![SiteTrp::default(); 256],
        }
    }
}

/// fidelity: block2stat trop path — same-position sites merge (<0.1 m)
pub fn block2stat(rtcm: &Rtcm, stat: &mut StatT) -> i32 {
    let lb = match &rtcm.lclblk {
        Some(lb) => lb,
        None => return 0,
    };
    if lb.tnum == 0 && lb.inum == 0 {
        return 0;
    }
    for i in 0..lb.tnum {
        for j in 0..lb.tblkinf[i].n {
            let gp = if lb.tblkinf[i].btype == BTYPE_GRID {
                lb.tblkinf[i].gp[j] as usize
            } else {
                j
            };
            let mut k = stat.nst;
            for (kk, exist) in stat.strp.iter().enumerate().take(stat.nst) {
                if posdist(&lb.tstat[i][gp].ecef, &exist.ecef) < 0.1 {
                    k = kk;
                    break;
                }
            }
            if k >= stat.nst {
                stat.nst += 1;
            }
            stat.time[k] = rtcm.time;
            stat.strp[k] = lb.tstat[i][gp].clone();
        }
    }
    1
}
