//! postpos — fidelity: src/pos/mrtk_postpos.c.
//!
//! Implemented scope: forward processing for single-point, relative-positioning,
//! precise-product PPP, and the MADOCA SSR PPP path, plus tu-unit period
//! splitting, %-keyword expansion, RTK backward/combined smoothing, static
//! solution aggregation, per-unit output-file splitting, and upstream-style
//! failure semantics for missing inputs. Not yet aligned: moving-base combined
//! correction, most per-epoch correction-file update paths, and full
//! postprocessing PPP-RTK/VRS dispatch.

use crate::sol::{outsolheads, outsols_rb, postheader, Sol};
use mrtk_core::time::Gtime;
use mrtk_io::rinex_nav::read_rinex_nav;
use mrtk_io::sig::satno2sysprn;
use mrtk_io::sigplan::{
    code2freq, code2obs, obs2code, SYS_CMP, SYS_GAL, SYS_GLO, SYS_GPS, SYS_IRN, SYS_QZS, SYS_SBS,
};
use mrtk_io::NavSys;
use mrtk_opt::types::{FilOpt, PrcOpt, SolOpt};
use mrtk_spp::{pntpos_with_init, SppObs, SppOptions};
use std::collections::BTreeMap;
use std::path::Path;

const MAXPRCDAYS: f64 = 30.0;
const INPUT_DTTOL: f64 = 0.025; // default non-OBS_100HZ DTTOL

pub(crate) fn unpack_obscode(packed: u16) -> u8 {
    if packed == 0 {
        return 0;
    }
    let bytes = [(packed >> 8) as u8, packed as u8];
    std::str::from_utf8(&bytes).map(obs2code).unwrap_or(0)
}

fn navsys_bits(sys: NavSys, sat: i32) -> u32 {
    match sys {
        NavSys::Gps => SYS_GPS,
        NavSys::Glo => SYS_GLO,
        NavSys::Gal => SYS_GAL,
        NavSys::Qzs => SYS_QZS,
        NavSys::Cmp => {
            let (_, prn) = satno2sysprn(sat).unwrap_or((NavSys::Cmp, 0));
            if mrtk_nav::bds::is_bds2prn(prn) {
                mrtk_io::sigplan::SYS_BD2
            } else {
                SYS_CMP
            }
        }
        NavSys::Irn => SYS_IRN,
        NavSys::Sbs => SYS_SBS,
    }
}

/// fidelity: iflc_freq2_idx — CLAS reserves slot 2 for Galileo/SBAS; IGS
/// products fall back to the first computable higher-frequency pseudorange
/// when conventional slot 1 is absent. Rust postprocessing observations carry
/// semantic slots, so the upstream sigplan resolution is already applied.
pub(crate) fn post_spp_second_slot(
    o: &mrtk_io::rinex_obs::Obs,
    sys: NavSys,
    use_iflc: bool,
    correction: i32,
    nav: &mrtk_nav::eph::Nav,
) -> usize {
    if !use_iflc {
        return 1;
    }
    // upstream scans the primary slots below build-time NFREQ=5. Extended
    // spill slots retain colliding codes but are not fallback candidates.
    let nfreq = mrtk_io::sig::NFREQ;
    if correction == 6 && matches!(sys, NavSys::Gal | NavSys::Sbs) && nfreq >= 3 {
        return 2;
    }
    if correction == 1 && o.p.get(1).copied().unwrap_or(0.0) == 0.0 {
        for j in 2..nfreq {
            if o.p[j] == 0.0 {
                continue;
            }
            let code = unpack_obscode(o.code[j]);
            if code == 0 {
                continue;
            }
            let fcn = if sys == NavSys::Glo {
                let Some(geph) = nav.geph_for(o.sat, o.time) else {
                    continue;
                };
                geph.frq
            } else {
                0
            };
            if code2freq(navsys_bits(sys, o.sat), code, fcn, None) != 0.0 {
                return j;
            }
        }
    }
    1
}

fn repstr(path: &mut String, key: &str, value: &str) -> bool {
    if !path.contains(key) {
        return false;
    }
    *path = path.replace(key, value);
    true
}

/// reppath %-keyword expansion — fidelity: mrtk_sys.c reppath. Returns the
/// expanded path and upstream status (1: any replacement, 0: no keyword,
/// -1: time keyword without valid time).
pub(crate) fn reppath_time(path: &str, time: Gtime, rov: &str, base: &str) -> (String, i32) {
    use mrtk_core::time::{epoch2time, time2epoch};
    let mut out = path.to_string();
    if !out.contains('%') {
        return (out, 0);
    }
    let mut stat = false;
    if !rov.is_empty() {
        stat |= repstr(&mut out, "%r", rov);
    }
    if !base.is_empty() {
        stat |= repstr(&mut out, "%b", base);
    }
    if time.sec != 0 {
        let ep = time2epoch(time);
        let ep0 = [ep[0], 1.0, 1.0, 0.0, 0.0, 0.0];
        let (week, sow) = time.time2gpst();
        let dow = (sow / 86400.0).floor() as i32;
        let doy = (time.timediff(&epoch2time(&ep0)) / 86400.0).floor() as i32 + 1;
        let reps: [(&str, String); 15] = [
            ("%ha", format!("{:02}", (ep[3] as i32 / 3) * 3)),
            ("%hb", format!("{:02}", (ep[3] as i32 / 6) * 6)),
            ("%hc", format!("{:02}", (ep[3] as i32 / 12) * 12)),
            ("%Y", format!("{:04}", ep[0] as i32)),
            ("%y", format!("{:02}", ep[0] as i32 % 100)),
            ("%m", format!("{:02}", ep[1] as i32)),
            ("%d", format!("{:02}", ep[2] as i32)),
            ("%h", format!("{:02}", ep[3] as i32)),
            ("%M", format!("{:02}", ep[4] as i32)),
            ("%S", format!("{:02}", ep[5].floor() as i32)),
            ("%n", format!("{:03}", doy)),
            ("%W", format!("{:04}", week)),
            ("%D", dow.to_string()),
            (
                "%H",
                char::from_u32('a' as u32 + ep[3] as u32)
                    .unwrap()
                    .to_string(),
            ),
            ("%t", format!("{:02}", (ep[4] as i32 / 15) * 15)),
        ];
        for (key, value) in reps {
            stat |= repstr(&mut out, key, &value);
        }
    } else {
        const TIME_KEYS: [&str; 15] = [
            "%ha", "%hb", "%hc", "%Y", "%y", "%m", "%d", "%h", "%M", "%S", "%n", "%W", "%D", "%H",
            "%t",
        ];
        if TIME_KEYS.iter().any(|key| out.contains(key)) {
            return (out, -1);
        }
    }
    (out, i32::from(stat))
}

/// fidelity: mrtk_sys.c reppaths — enumerate distinct keyword-expanded paths
/// across a session. The time step is 15 minutes for minute/second keys, one
/// hour for hour keys, and one day otherwise.
fn reppaths_time(path: &str, ts: Gtime, te: Gtime, rov: &str, base: &str) -> Vec<String> {
    if ts.sec == 0 || te.sec == 0 || ts.timediff(&te) > 0.0 {
        return Vec::new();
    }
    let tint = if path.contains("%S") || path.contains("%M") || path.contains("%t") {
        900.0
    } else if path.contains("%h") || path.contains("%H") {
        3600.0
    } else {
        86400.0
    };
    let (week, tow) = ts.time2gpst();
    let mut time = Gtime::gpst(week, (tow / tint).floor() * tint);
    let mut out: Vec<String> = Vec::new();
    while time.timediff(&te) <= 0.0 {
        let path = reppath_time(path, time, rov, base).0;
        if out.last() != Some(&path) {
            out.push(path);
        }
        time = time.timeadd(tint);
    }
    out
}

fn reppath(path: &str, rov: &str, base: &str) -> String {
    reppath_time(path, Gtime::default(), rov, base).0
}

fn apply_dcb_file(nav: &mut mrtk_nav::eph::Nav, pattern: &str) {
    let Ok(dcb) = mrtk_io::dcb::readdcb(pattern, None) else {
        return;
    };
    nav.cbias = dcb.cbias;
    /* fidelity boundary: upstream readdcb also fills station rbias through
    sta_t receiver names. Rust postpos has no sta_t input object yet, so only
    the satellite cbias lane is transferred here. */
}

fn apply_bias_file_option(inp: &mut Inputs, fopt: &FilOpt, rov: &str, base: &str) {
    // fidelity: setbiapath — an input .bia path takes precedence over
    // file-biafile. Rust currently resolves the selected static product eagerly;
    // upstream re-expands time keywords and rereads it in udbiass per epoch.
    if inp.bia_input || fopt.bia.is_empty() {
        return;
    }
    let path = reppath(&fopt.bia, rov, base);
    let strict = mrtk_io::bias_sinex::readbsnx(Path::new(&path));
    if strict.n > 0 {
        inp.biass.append_store(&strict.store);
    }
    if let Ok(mut rows) = mrtk_io::bias_sinex::read_bias_sinex(Path::new(&path)) {
        inp.bia.append(&mut rows);
    }
}

fn rinex_version(path: &Path) -> f64 {
    let Ok(bytes) = mrtk_io::read_file_maybe_gz(path) else {
        return 0.0;
    };
    let text = String::from_utf8_lossy(&bytes).into_owned();
    for line in text.lines().take(5) {
        if line.contains("RINEX VERSION / TYPE") {
            return line[0..9.min(line.len())].trim().parse().unwrap_or(0.0);
        }
    }
    0.0
}

/// scan a rinex obs file header for APPROX POSITION XYZ — fidelity: upstream seeds
/// the first-epoch solver state from the header position
fn read_approx_pos(path: &Path) -> Option<[f64; 3]> {
    let text = String::from_utf8_lossy(&mrtk_io::read_file_maybe_gz(path).ok()?).into_owned();
    for line in text.lines().take(60) {
        if line.contains("APPROX POSITION XYZ") {
            let mut v = [0.0f64; 3];
            for (i, item) in v.iter_mut().enumerate() {
                let lo = i * 14;
                if line.len() >= lo + 14 {
                    *item = line[lo..lo + 14].trim().parse().ok()?;
                }
            }
            if v[0].abs() > 1.0 {
                return Some(v);
            }
        }
        if line.contains("END OF HEADER") {
            break;
        }
    }
    None
}

#[derive(Clone, Default)]
struct RinexStationHeader {
    antdes: Option<String>,
    del: Option<[f64; 3]>,
}

/// RINEX rover station header fields consumed by upstream setpcv/antpos.
/// fidelity: decode_obsh setstr fixed-width fields; DELTA H/E/N maps to
/// sta.del as E/N/U, while RINEX DELTA X/Y/Z is intentionally ignored.
fn read_rinex_station_header(path: &Path) -> RinexStationHeader {
    let mut out = RinexStationHeader::default();
    let Ok(bytes) = mrtk_io::read_file_maybe_gz(path) else {
        return out;
    };
    let text = String::from_utf8_lossy(&bytes).into_owned();
    for line in text.lines().take(80) {
        let label = line.get(60..).unwrap_or("");
        if label.contains("ANT # / TYPE") {
            let value = line.get(20..40).unwrap_or("").trim_end();
            if !value.is_empty() {
                out.antdes = Some(value.to_string());
            }
        } else if label.contains("ANTENNA: DELTA H/E/N") {
            let mut hen = [0.0f64; 3];
            let mut ok = true;
            for (i, item) in hen.iter_mut().enumerate() {
                let lo = i * 14;
                match line
                    .get(lo..lo + 14)
                    .and_then(|v| v.trim().parse::<f64>().ok())
                {
                    Some(v) => *item = v,
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                out.del = Some([hen[1], hen[2], hen[0]]);
            }
        }
        if line.contains("END OF HEADER") {
            break;
        }
    }
    out
}

fn read_antenna_delta_enu(path: &Path) -> Option<[f64; 3]> {
    read_rinex_station_header(path).del
}

fn rinex_antenna_position(path: &Path, pos: [f64; 3]) -> [f64; 3] {
    let Some(del) = read_antenna_delta_enu(path) else {
        return pos;
    };
    let llh = mrtk_core::coord::ecef2pos(&pos);
    let dr = mrtk_core::coord::enu2ecef(&llh, &del);
    [pos[0] + dr[0], pos[1] + dr[1], pos[2] + dr[2]]
}

/// RINEX MARKER NAME — fidelity: decode_obsh setstr(sta->name, buff, 60)
fn read_marker_name(path: &Path) -> Option<String> {
    let text = String::from_utf8_lossy(&mrtk_io::read_file_maybe_gz(path).ok()?).into_owned();
    for line in text.lines().take(80) {
        if line
            .get(60..)
            .is_some_and(|label| label.contains("MARKER NAME"))
        {
            let name = line[..60.min(line.len())].trim();
            return (!name.is_empty()).then(|| name.to_string());
        }
        if line.contains("END OF HEADER") {
            break;
        }
    }
    None
}

/// station position file lookup — fidelity: getstapos. Latitude/longitude are
/// degrees, the file station name is a case-insensitive prefix of the RINEX
/// marker name, and `%` starts a comment.
fn getstapos(path: &Path, name: &str) -> Option<[f64; 3]> {
    let text = std::fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let line = line.split('%').next().unwrap_or("");
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 4 {
            continue;
        }
        let (Ok(lat), Ok(lon), Ok(hgt)) = (
            cols[0].parse::<f64>(),
            cols[1].parse::<f64>(),
            cols[2].parse::<f64>(),
        ) else {
            continue;
        };
        let file_name = cols[3];
        if file_name.len() <= name.len()
            && file_name
                .chars()
                .zip(name.chars())
                .all(|(a, b)| a.eq_ignore_ascii_case(&b))
        {
            return Some(mrtk_core::coord::pos2ecef(&[
                lat.to_radians(),
                lon.to_radians(),
                hgt,
            ]));
        }
    }
    None
}

/// rinex file kind detected from the header — fidelity: readrnx type dispatch
enum RnxKind {
    Obs,
    Nav,
    Unknown,
}

fn detect_rinex(path: &Path) -> RnxKind {
    let Ok(bytes) = mrtk_io::read_file_maybe_gz(path) else {
        return RnxKind::Unknown;
    };
    let text = String::from_utf8_lossy(&bytes).into_owned();
    for line in text.lines().take(60) {
        if line.contains("RINEX VERSION / TYPE") && line.len() > 20 {
            let t = line.as_bytes()[20];
            return match t {
                b'O' => RnxKind::Obs,
                /* fidelity: readrnxfp accepts N/G/H/J/L navigation types only.
                In particular type C is a RINEX clock file, not BDS nav. */
                b'N' | b'G' | b'H' | b'J' | b'L' => RnxKind::Nav,
                _ => RnxKind::Unknown,
            };
        }
    }
    RnxKind::Unknown
}

/// upstream set_clas_files result. In sequence mode `files[ch]` is only the
/// nonempty channel marker upstream keeps in clas_file[ch]; bytes are owned by
/// the per-channel L6Seq. In legacy mode files are reppath-opened directly.
#[derive(Clone)]
pub struct ClasInputPlan {
    pub seq_on: bool,
    pub files: [String; 2],
    pub seqs: Vec<mrtk_clas::l6seq::L6Seq>,
}

impl Default for ClasInputPlan {
    fn default() -> Self {
        Self {
            seq_on: false,
            files: [String::new(), String::new()],
            seqs: vec![
                mrtk_clas::l6seq::L6Seq::default(),
                mrtk_clas::l6seq::L6Seq::default(),
            ],
        }
    }
}

/// read all input files, splitting obs/nav — fidelity: readobsnav input dispatch
/// input bundle — fidelity: readobsnav outputs (obs+nav) plus precise products
pub struct Inputs {
    pub obs: Vec<mrtk_io::rinex_obs::Obs>,
    pub nav: mrtk_nav::eph::Nav,
    pub sp3: Vec<mrtk_nav::peph::Peph>,
    pub clk: Vec<mrtk_io::clk::Pclk>,
    pub bia: Vec<mrtk_io::bias_sinex::BiasOsb>,
    /// strict Bias-SINEX store — fidelity: upstream biass read by readbsnx and
    /// filtered per epoch in udbiass. The legacy row vector remains for older
    /// realtime call paths.
    pub biass: mrtk_io::bias_sinex::Biass,
    /// first rover RINEX marker name, auto-selected as upstream prcopt.staname.
    pub rover_sta_name: Option<String>,
    /// an input-path .bia/.BIA product was present. fidelity: setbiapath input
    /// precedence over file-biafile even when that product has no usable rows
    pub bia_input: bool,
    /// first MADOCA-PPP L6E correction input — fidelity: qzssl6e_file. Legacy
    /// .l6 also lands here outside CLAS mode; CLAS-mode .l6e/CMA is rejected.
    pub l6e_file: Option<String>,
    /// first .rtcm3 correction input — fidelity: rtcm_file. Time-keyword
    /// reopen/swap and local iono/trop correction transfer are still gaps.
    pub rtcm_file: Option<String>,
    /// first Galileo HAS correction input — fidelity: gal_has_file.
    pub has_file: Option<String>,
    /// SBAS/PVS message log rows read from .sbs/.ems inputs — fidelity: sbss.
    pub sbs_msgs: Vec<mrtk_nav::sbas::SbsMsg>,
    /// CLAS L6/L6D correction inputs in input order. fidelity: clas_in passed
    /// to set_clas_files; mode9 scheduling/engine consumption is implemented,
    /// while mode12 uses pre-generated VRS observations rather than L6 input.
    pub clas_files: Vec<String>,
    /// MADOCA-PPP L6D ionospheric correction inputs in input order.
    /// fidelity: qzssl6d_file slots; decoder consumption is still open.
    pub l6d_files: Vec<String>,
    /// upstream set_clas_files channel assignment for clas_files.
    pub clas_plan: ClasInputPlan,
    /// ERP table from file-eopfile — fidelity: navs.erp loaded before readobsnav
    pub erp: Option<mrtk_io::erp::Erp>,
    /// satellite antenna PCVs selected from file-satantfile at the processing epoch
    pub satpcv: Vec<Option<mrtk_models::antenna::Pcv>>,
    /// rover receiver antenna PCV selected from file-rcvantp at the processing epoch
    pub rcv_pcv: Option<mrtk_models::antenna::Pcv>,
    /// rover RINEX antenna type/delta merged across input files and used to
    /// resolve ant1-anttype="*" in upstream setpcv. Full multi-receiver/raw
    /// sta_t retention is still a gap.
    pub rover_sta_antdes: Option<String>,
    pub rover_sta_del: Option<[f64; 3]>,
    /// effective receiver antenna delta after wildcard station substitution (ENU)
    pub rcv_antdel: [f64; 3],
    /// time-keyword-expanded input patterns for this processing unit. fidelity:
    /// upstream postpos passes these reppaths results as `ifile` to outheader;
    /// shell wildcards remain unexpanded here exactly as upstream.
    pub input_files: Vec<String>,
}

fn pack_obscode(code: u8) -> u16 {
    if code == 0 {
        return 0;
    }
    let label = code2obs(code).as_bytes();
    if label.len() < 2 {
        return 0;
    }
    ((label[0] as u16) << 8) | label[1] as u16
}

fn add_bnx_nav(raw: &mrtk_rcv::sbf::Raw, nav: &mut mrtk_nav::eph::Nav) {
    let sat = raw.ephsat;
    let Some((sys, prn)) = satno2sysprn(sat) else {
        return;
    };
    match sys {
        NavSys::Glo => {
            let idx = (prn - 1).max(0) as usize;
            if idx < raw.nav_geph.len() && raw.nav_geph[idx].sat != 0 {
                nav.geph.push(raw.nav_geph[idx]);
            }
        }
        NavSys::Sbs => {
            /* structural gap shared with the rest of postpos: Nav has no
            upstream seph[] container, so BINEX SBAS ephemeris is decoded but
            cannot yet be retained. */
        }
        _ => {
            let idx = (sat - 1).max(0) as usize + 231 * raw.ephset.max(0) as usize;
            if idx < raw.nav_eph.len() && raw.nav_eph[idx].sat != 0 {
                nav.eph.push(raw.nav_eph[idx]);
            }
        }
    }
}

/// read one BINEX input through the receiver frame machine. fidelity subset of
/// readbnxfp: observation epochs, broadcast ephemeris collection, receiver-index
/// tagging, signal-code/snr conversion, and the saveslips/restslips one-epoch
/// pending-slip propagation. Time/navsys screening remains in the post grouping
/// layer because Rust currently reads each input once rather than per unit.
fn read_bnx_input(
    path: &Path,
    rcv: u8,
    opt: &str,
    nav: &mut mrtk_nav::eph::Nav,
    plan: &mrtk_io::sigplan::SigPlan,
) -> Option<Vec<mrtk_io::rinex_obs::Obs>> {
    let bytes = mrtk_io::read_file_maybe_gz(path).ok()?;
    let mut raw = mrtk_rcv::sbf::Raw::default();
    raw.opt = opt.to_string();
    // fidelity: readbnxfp copies nav->sigplan into raw->nav.sigplan before
    // decoding, so BINEX cells are placed in the solver's obsdef slots. In
    // CLAS/VRS this moves QZSS L2 to slot1/L5 to slot2 and leaves Galileo
    // slot1 empty with E5a at slot2.
    raw.sigplan.freq_num = plan.freq_num;
    raw.sigplan.set = plan.set;
    raw.sigplan.qzs_l1_claslib = plan.qzs_l1_claslib;
    raw.sigplan_qzs_l1_claslib = plan.qzs_l1_claslib;
    let mut out = Vec::new();
    let mut slips = vec![[0u8; mrtk_io::rinex_obs::NOBSSLOT]; 256];
    for &byte in bytes.iter() {
        match mrtk_rcv::binex::input_bnx(&mut raw, byte) {
            1 => {
                let n = raw.obs.n;
                for row in raw.obs.data.iter().take(n) {
                    let si = (row.sat - 1).max(0) as usize;
                    if si >= slips.len() {
                        continue;
                    }
                    for f in 0..mrtk_io::rinex_obs::NOBSSLOT {
                        if row.lli[f] & 1 != 0 {
                            slips[si][f] |= 1;
                        }
                    }
                }
                for row in raw.obs.data.iter().take(n) {
                    let si = (row.sat - 1).max(0) as usize;
                    if si >= slips.len() {
                        continue;
                    }
                    let mut obs = mrtk_io::rinex_obs::Obs {
                        time: row.time,
                        sat: row.sat,
                        rcv,
                        ..Default::default()
                    };
                    for f in 0..mrtk_io::rinex_obs::NOBSSLOT {
                        if slips[si][f] & 1 != 0 {
                            obs.lli[f] = row.lli[f] | 1;
                        } else {
                            obs.lli[f] = row.lli[f];
                        }
                        slips[si][f] = 0;
                        obs.p[f] = row.p[f];
                        obs.l[f] = row.l[f];
                        obs.d[f] = row.d[f];
                        // upstream obsd SNR is integer SNR_UNIT=0.001 dB-Hz;
                        // the RINEX-facing row stores dB-Hz as f64.
                        obs.snr[f] = row.snr[f] as f64 * 0.001;
                        obs.code[f] = pack_obscode(row.code[f]);
                    }
                    out.push(obs);
                }
            }
            2 => add_bnx_nav(&raw, nav),
            _ => {}
        }
    }
    if raw.ion_gps.iter().any(|&v| v != 0.0) {
        nav.ion_gps = raw.ion_gps;
    }
    if raw.ion_gal.iter().any(|&v| v != 0.0) {
        nav.ion_gal = raw.ion_gal;
    }
    if raw.utc_gps.iter().any(|&v| v != 0.0) {
        nav.utc_gps = raw.utc_gps;
    }
    Some(out)
}

fn resolve_receiver_antenna(
    popt: &PrcOpt,
    rover_sta_antdes: Option<&str>,
    rover_sta_del: Option<[f64; 3]>,
) -> (String, [f64; 3]) {
    // fidelity: setpcv — anttype="*" is replaced from the rover station
    // header and the RINEX ENU antenna delta becomes opt.antdel[0].
    if popt.anttype[0] == "*" {
        (
            rover_sta_antdes.unwrap_or("").to_string(),
            rover_sta_del.unwrap_or([0.0; 3]),
        )
    } else {
        (popt.anttype[0].clone(), popt.antdel[0])
    }
}

/// fidelity: set_clas_files — legacy file-per-channel assignment unless the
/// multi-file conditions require content-scanned channel sequences. Keyword
/// paths never enter the content-scan lane.
fn set_clas_files(paths: &[String], l6mrg: bool) -> ClasInputPlan {
    let mut plan = ClasInputPlan::default();
    let n = paths.len().min(mrtk_clas::l6seq::CLAS_L6SEQ_MAXFILE);
    if n == 0 {
        return plan;
    }
    let templated = paths.iter().take(n).any(|p| p.contains('%'));
    let mut group = false;
    let mut scanned: Vec<mrtk_clas::l6seq::L6File> = Vec::new();
    if n > 1 && !templated {
        scanned = paths[..n]
            .iter()
            .map(|p| {
                mrtk_clas::l6seq::clas_l6_scan_file(p).unwrap_or_else(|| mrtk_clas::l6seq::L6File {
                    path: p.clone(),
                    prn: -1,
                    ptn: -1,
                    ..Default::default()
                })
            })
            .collect();
        group = n > 2 || !l6mrg;
        if scanned.len() == n {
            for i in 0..n {
                for j in i + 1..n {
                    if scanned[i].ptn >= 0 && scanned[i].ptn == scanned[j].ptn {
                        group = true;
                    }
                }
            }
        }
    }
    if group && scanned.len() == n {
        plan.seq_on = true;
        let mut chof = vec![-1; n];
        let _nch =
            mrtk_clas::l6seq::clas_l6seq_build(&scanned, l6mrg, &mut plan.seqs, Some(&mut chof));
        for (i, path) in paths.iter().enumerate().take(n) {
            let ch = chof[i];
            if ch < 0 {
                let reason = if scanned[i].ptn < 0 {
                    "no CLAS frame"
                } else if scanned[i].blk.is_empty() {
                    "no ST1 mask"
                } else {
                    "third pattern"
                };
                eprintln!("warning: CLAS L6 file not used ({reason}): {path}");
            } else if plan.files[ch as usize].is_empty() {
                plan.files[ch as usize] = path.clone();
            }
        }
        return plan;
    }
    for (i, path) in paths.iter().enumerate() {
        if i < 2 {
            plan.files[i] = path.clone();
        } else {
            eprintln!("warning: CLAS L6 file not used (more than 2 keyword paths): {path}");
        }
    }
    plan
}

fn prepare_inputs(
    mut inp: Inputs,
    time: Gtime,
    rov: &str,
    base: &str,
    popt: &PrcOpt,
    fopt: &FilOpt,
) -> Inputs {
    // fidelity: postpos reads file-dcbfile after readobsnav and before setpcv.
    if !fopt.dcb.is_empty() {
        let path = reppath_time(&fopt.dcb, time, rov, base).0;
        apply_dcb_file(&mut inp.nav, &path);
    }
    apply_bias_file_option(&mut inp, fopt, rov, base);
    inp.erp = read_erp_file(fopt, rov, base);
    /* fidelity: execses calls setpcv at the first observation epoch,
    not the user-supplied session start time. */
    let pcv_time = inp.obs.first().map(|o| o.time).unwrap_or_default();
    if !fopt.satantp.is_empty() {
        let path = reppath_time(&fopt.satantp, time, rov, base).0;
        if let Ok(pcvs) = mrtk_models::antenna::readsap(Path::new(&path), pcv_time) {
            inp.satpcv = pcvs;
        }
    }
    if !fopt.rcvantp.is_empty() {
        let path = reppath_time(&fopt.rcvantp, time, rov, base).0;
        if let Ok(pcvs) = mrtk_models::antenna::read_antex(Path::new(&path)) {
            let (anttype, antdel) =
                resolve_receiver_antenna(popt, inp.rover_sta_antdes.as_deref(), inp.rover_sta_del);
            inp.rcv_antdel = antdel;
            inp.rcv_pcv = mrtk_models::antenna::searchpcv(0, &anttype, pcv_time, &pcvs).cloned();
        }
    } else {
        inp.rcv_antdel = popt.antdel[0];
    }
    inp.clas_plan = set_clas_files(&inp.clas_files, popt.l6mrg != 0);
    /* fidelity: readpreceph correction-specific input/ephemeris selection —
    .has is scanned only for correction=gal-has; PPP-B2b selects B-CNAV1 and
    SouthPAN PVS selects Galileo F/NAV. Rust Nav indexes the system slots as
    in rtksvrstart (BDS=4, GAL=2). */
    if popt.correction != mrtk_ppp::ssr_meas::CORR_GAL_HAS {
        inp.has_file = None;
    }
    inp.nav.setseleph(
        4,
        i32::from(popt.correction == mrtk_ppp::ssr_meas::CORR_BDS_B2B),
    );
    inp.nav.setseleph(
        2,
        i32::from(popt.correction == mrtk_ppp::ssr_meas::CORR_SOUTHPAN_PVS),
    );
    inp
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum L6FileType {
    None,
    L6,
    L6d,
    L6e,
}

/// fidelity: l6_file_type — exact final-extension match, case-insensitive.
fn l6_file_type(path: &str) -> L6FileType {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".l6") {
        L6FileType::L6
    } else if lower.ends_with(".l6d") {
        L6FileType::L6d
    } else if lower.ends_with(".l6e") {
        L6FileType::L6e
    } else {
        L6FileType::None
    }
}

/// fidelity: l6_file_service — scan 64KiB chunks while carrying 249 trailing
/// bytes so a frame split across chunks is still classified. Null/reserved
/// frames do not determine the service.
fn l6_file_service(path: &Path) -> i32 {
    use std::io::Read;
    const SCAN_BYTES: usize = 65536;
    const FRAME_LEN: usize = mrtk_rcv::l6route::L6_FRAME_LEN;
    let Ok(mut file) = std::fs::File::open(path) else {
        return mrtk_rcv::l6route::L6_SVC_UNKNOWN;
    };
    let mut carry = Vec::new();
    let mut buf = vec![0u8; SCAN_BYTES];
    loop {
        let n = match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => return mrtk_rcv::l6route::L6_SVC_UNKNOWN,
        };
        let mut data = std::mem::take(&mut carry);
        data.extend_from_slice(&buf[..n]);
        let mut i = 0usize;
        while i + FRAME_LEN <= data.len() {
            let (ok, hdr) = mrtk_rcv::l6route::l6_parse_header(&data[i..i + FRAME_LEN]);
            if ok {
                if hdr.svc != mrtk_rcv::l6route::L6_SVC_NULL
                    && hdr.svc != mrtk_rcv::l6route::L6_SVC_UNKNOWN
                {
                    return hdr.svc;
                }
                i += FRAME_LEN;
                continue;
            }
            i += 1;
        }
        let keep = FRAME_LEN - 1;
        carry = if data.len() > keep {
            data[data.len() - keep..].to_vec()
        } else {
            data
        };
    }
    mrtk_rcv::l6route::L6_SVC_UNKNOWN
}

fn l6_name_is_madoca_iono(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".200.l6")
        || lower.ends_with(".201.l6")
        || lower.ends_with(".200.l6d")
        || lower.ends_with(".201.l6d")
}

fn read_inputs_span(
    infile: &[&str],
    ts: Gtime,
    te: Gtime,
    rov: &str,
    base: &str,
    rnxopt: &[String; 2],
    plan: &mrtk_io::sigplan::SigPlan,
    clas_mode: bool,
) -> Option<Inputs> {
    let mut obs = Vec::new();
    let mut nav = mrtk_nav::eph::Nav::default();
    let mut sp3: Vec<mrtk_nav::peph::Peph> = Vec::new();
    let mut clk: Vec<mrtk_io::clk::Pclk> = Vec::new();
    let mut bia = Vec::new();
    let mut biass = mrtk_io::bias_sinex::Biass::new();
    let mut bia_input = false;
    let mut nobs_files = 0;
    let mut rcv = 1u8;
    let mut l6e_file: Option<String> = None;
    let mut rtcm_file: Option<String> = None;
    let mut has_file: Option<String> = None;
    let mut sbs_msgs = Vec::new();
    let mut clas_files = Vec::new();
    let mut l6d_files = Vec::new();
    let mut input_files = Vec::new();
    let mut rover_sta_antdes = None;
    let mut rover_sta_del = None;
    let mut rover_sta_name = None;
    let erp = None;
    for f in infile {
        let lower_pattern = f.to_ascii_lowercase();
        let mut path_end = te;
        if lower_pattern.ends_with(".sp3") || lower_pattern.ends_with(".eph") {
            path_end = path_end.timeadd(3600.0);
        } else if f.contains("brdc") {
            path_end = path_end.timeadd(7200.0);
        }
        let paths = if ts.sec != 0 && path_end.sec != 0 && ts.timediff(&path_end) <= 0.0 {
            reppaths_time(f, ts, path_end, rov, base)
        } else {
            vec![reppath_time(f, ts, rov, base).0]
        };
        input_files.extend(paths.iter().cloned());
        let mut expanded = Vec::new();
        for path in &paths {
            expanded.extend(mrtk_io::ionex::expand_path(path));
        }
        expanded.sort();
        expanded.dedup();
        if lower_pattern.ends_with(".rtcm3") && rtcm_file.is_none() {
            rtcm_file = paths.first().cloned();
        }
        /* fidelity: readpreceph scans the raw input pattern for the first
        Galileo HAS .has file and keeps it as a per-epoch reppath template. */
        if lower_pattern.ends_with(".has") && has_file.is_none() {
            has_file = Some((*f).to_string());
        }
        /* fidelity: readpreceph passes every input pattern through readsp3 and
        readrnxc, including correction streams. Those readers expand wildcards
        themselves; SP3 keeps its upstream .sp3/.eph extension filter, while
        RINEX CLK is content-driven, so an RTCM stream normally contributes no
        precise-product rows. */
        for path in &paths {
            sp3.extend(mrtk_io::sp3::read_sp3_pattern(path, 0));
            // fidelity: upstream readpreceph skips every QZSS L6 frame file in
            // the readrnxc scan, independent of service classification.
            if l6_file_type(path) == L6FileType::None {
                clk.extend(mrtk_io::clk::read_clk_pattern(path));
            }
        }

        /* fidelity: readrnxt expands each input wildcard and reads every concrete
        file with the same receiver index. rcv advances only between input
        patterns, not between files expanded from one pattern. */
        let obs_before_pattern = obs.len();
        for p in expanded {
            let pstr = p.to_string_lossy().into_owned();
            let lower = pstr.to_lowercase();
            // fidelity: readobsnav dispatches exact lowercase .bnx inputs to
            // readbnxt rather than the RINEX reader.
            if pstr.ends_with(".bnx") {
                let prev_len = obs.len();
                let opt = &rnxopt[usize::from(rcv > 1)];
                if let Some(mut rows) = read_bnx_input(&p, rcv, opt, &mut nav, plan) {
                    for row in rows.iter_mut() {
                        row.rcv = rcv;
                    }
                    obs.append(&mut rows);
                }
                if obs.len() > prev_len {
                    nobs_files += 1;
                }
                continue;
            }
            /* fidelity: postpos input scan — QZSS L6 frame files are correction
            streams, never observation/nav inputs. Legacy .l6 is CLAS only in
            CLAS mode and MADOCA L6E otherwise; .l6d service is probed when the
            PRN-200/201 filename does not already identify MADOCA iono. */
            let l6type = l6_file_type(&pstr);
            if l6type != L6FileType::None {
                let iono = l6type != L6FileType::L6e
                    && (l6_name_is_madoca_iono(&pstr)
                        || (l6type == L6FileType::L6d
                            && l6_file_service(&p) == mrtk_rcv::l6route::L6_SVC_MADOCA_IONO));
                if iono {
                    // fidelity: qzssl6d_file has MIONO_MAX_PRN=3 slots; later
                    // iono inputs are silently outside upstream's storage.
                    if l6d_files.len() < 3 {
                        l6d_files.push(pstr.clone());
                    }
                } else if l6type == L6FileType::L6e && clas_mode {
                    eprintln!("warning: CLAS CMA input not supported yet, ignored: {pstr}");
                } else if clas_mode && l6type != L6FileType::L6e {
                    if clas_files.len() < 16 {
                        clas_files.push(pstr.clone());
                    } else {
                        eprintln!("warning: CLAS L6 file not used (more than 16 files): {pstr}");
                    }
                } else if l6type == L6FileType::L6d {
                    eprintln!("warning: L6D file ignored outside CLAS mode: {pstr}");
                } else if l6e_file.is_none() {
                    l6e_file = Some(pstr.clone());
                }
                continue;
            }
            if lower.ends_with(".sbs") || lower.ends_with(".ems") {
                /* fidelity: readpreceph calls sbsreadmsg for every SBAS/EMS
                input before positioning; PVS later walks the sorted list with
                the per-epoch ipvs cursor. */
                let mut sbs = mrtk_nav::sbas::Sbs::default();
                mrtk_nav::sbas::sbsreadmsg(&pstr, 0, &mut sbs);
                sbs_msgs.extend(sbs.msgs);
                continue;
            }
            if lower.ends_with(".bia") {
                bia_input = true;
                /* fidelity: damaged-input diagnostics — the strict lane emits the
                upstream "warning : bias sinex" skip/reject summary on stderr
                while processing continues with the accepted records */
                let strict = mrtk_io::bias_sinex::readbsnx(&p);
                for &(k, c, l) in &strict.skips {
                    eprintln!(
                        "warning : bias sinex {}: {} record{} skipped ({}), first at line {}",
                        p.display(),
                        c,
                        if c == 1 { "" } else { "s" },
                        mrtk_io::bias_sinex::SKIP_WHY[k],
                        l
                    );
                }
                if strict.n == -1 {
                    eprintln!(
                        "warning : bias sinex {}: {}",
                        p.display(),
                        strict.reject_why
                    );
                }
                if strict.n > 0 {
                    biass.append_store(&strict.store);
                }
                if let Ok(mut v) = mrtk_io::bias_sinex::read_bias_sinex(&p) {
                    bia.append(&mut v);
                }
                continue;
            }
            match detect_rinex(&p) {
                RnxKind::Obs => {
                    if rcv == 1 {
                        // fidelity: readrnx uses one sta_t per receiver across input
                        // files; later headers overwrite fields they carry.
                        let sta = read_rinex_station_header(&p);
                        if sta.antdes.is_some() {
                            rover_sta_antdes = sta.antdes;
                        }
                        if sta.del.is_some() {
                            rover_sta_del = sta.del;
                        }
                        if let Some(name) = read_marker_name(&p) {
                            rover_sta_name = Some(name);
                        }
                    }
                    // fidelity: readrnx version dispatch — v2 files parse through the
                    // rinex2 reader into the same Obs stream
                    let prev_len = obs.len();
                    let ver = rinex_version(&p);
                    let opt = &rnxopt[usize::from(rcv > 1)];
                    if ver < 3.0 {
                        let mut o =
                            mrtk_io::rinex2_obs::read_rinex2_obs_file_opt_plan(&p, opt, Some(plan))
                                .ok()?;
                        obs.append(&mut o);
                    } else {
                        let mut o =
                            mrtk_io::rinex_obs::read_rinex_obs_file_opt_plan(&p, opt, Some(plan))
                                .ok()?;
                        obs.append(&mut o);
                    }
                    // fidelity: readobsnav — expanded files from one input pattern share
                    // the current receiver index; readers default rcv=1 so retag explicitly
                    let total = obs.len();
                    for o in obs[prev_len..total].iter_mut() {
                        o.rcv = rcv;
                    }
                    if total > prev_len {
                        nobs_files += 1;
                    }
                }
                RnxKind::Nav => {
                    if rinex_version(&p) < 3.0 {
                        if let Ok(n) = mrtk_io::rinex2_nav::read_rinex2_nav(&p) {
                            nav.eph.extend(n.eph);
                            if n.ion_gps.iter().any(|&v| v != 0.0) {
                                nav.ion_gps = n.ion_gps;
                            }
                            nav.geph.extend(n.geph);
                        }
                    } else if let Ok(n) = read_rinex_nav(&p) {
                        nav.eph.extend(n.eph);
                        if n.ion_gps.iter().any(|&v| v != 0.0) {
                            nav.ion_gps = n.ion_gps;
                        }
                        nav.geph.extend(n.geph);
                    }
                }
                RnxKind::Unknown => {}
            }
        }
        if obs.len() > obs_before_pattern {
            rcv += 1;
        }
    }
    if nobs_files == 0 {
        return None;
    }
    // fidelity: readobsnav rejects inputs without any broadcast ephemeris even
    // when observations are present (SBAS seph is still a missing Rust container).
    if nav.eph.is_empty() && nav.geph.is_empty() {
        return None;
    }
    // fidelity: readobsnav sortobs before uniqnav — exact duplicate
    // observations from multi-file or wildcard inputs are removed first.
    mrtk_io::rinex_obs::sortobs(&mut obs);
    // fidelity: readobsnav uniqnav — duplicate ephemerides from multi-file or
    // wildcard inputs are removed before positioning.
    mrtk_nav::eph::uniqnav(&mut nav);
    sbs_msgs.sort_by_key(|m| (m.week, m.tow, m.prn));
    // fidelity: precise products are combined across all inputs before use,
    // not merely appended; later same-time satellite rows override earlier ones.
    let sp3 = mrtk_io::sp3::combine_sp3_rows(&sp3, 0);
    let clk = mrtk_io::clk::combine_clk_rows(&clk);
    Some(Inputs {
        obs,
        nav,
        sp3,
        clk,
        bia,
        biass,
        rover_sta_name,
        bia_input,
        l6e_file,
        rtcm_file,
        has_file,
        sbs_msgs,
        clas_files,
        l6d_files,
        clas_plan: ClasInputPlan::default(),
        erp,
        satpcv: vec![None; mrtk_io::bias_sinex::MAXSAT],
        rcv_pcv: None,
        rover_sta_antdes,
        rover_sta_del,
        rcv_antdel: [0.0; 3],
        input_files,
    })
}

#[cfg(test)]
fn read_inputs_at(
    infile: &[&str],
    time: Gtime,
    rov: &str,
    base: &str,
    rnxopt: &[String; 2],
) -> Option<Inputs> {
    read_inputs_span(
        infile,
        time,
        time,
        rov,
        base,
        rnxopt,
        &mrtk_io::sigplan::SigPlan::default_layout(),
        false,
    )
}

pub(crate) fn screent_input(time: Gtime, ts: Gtime, te: Gtime, tint: f64) -> bool {
    // fidelity: screent with the default (non-OBS_100HZ) DTTOL=0.025 s.
    const DTTOL: f64 = INPUT_DTTOL;
    let (_, tow) = time.time2gpst();
    (tint <= 0.0 || (tow + DTTOL) % tint <= DTTOL * 2.0)
        && (ts.sec == 0 || time.timediff(&ts) >= -DTTOL)
        && (te.sec == 0 || time.timediff(&te) < DTTOL)
}

pub(crate) fn input_navsys_allows(sys: NavSys, sat: i32, navsys: u32) -> bool {
    // fidelity: upstream input filtering is exactly `(satsys(sat) & navsys)`.
    // MRTKLIB's dynamic satsys reports BDS-2 as SYS_BD2 rather than SYS_CMP.
    navsys_bits(sys, sat) & navsys != 0
}

/// one processing pass over the span — fidelity: procpos for PMODE_SINGLE forward
#[allow(clippy::too_many_arguments)]
fn procpos_single(
    obs: &[mrtk_io::rinex_obs::Obs],
    nav: &mrtk_nav::eph::Nav,
    ts: Gtime,
    te: Gtime,
    navsys: u32,
    seed: Option<[f64; 3]>,
    pop: &PrcOpt,
    tint: f64,
    warm_start: bool,
    mut statout: Option<&mut PostStatWriter>,
) -> Vec<Sol> {
    // group epochs in-window — fidelity: inputobs sorting + exsats/navsys filter
    let mut epochs: BTreeMap<(i64, i64), Vec<SppObs>> = BTreeMap::new();
    for o in obs {
        // fidelity: input-side screent; upstream readrnxt applies independent
        // ts/te bounds and the absolute-GPS processing interval while reading.
        if !screent_input(o.time, ts, te, tint) {
            continue;
        }
        let Some((sys, _)) = satno2sysprn(o.sat) else {
            continue;
        };
        // navsys mask filter — fidelity: procpos satellite exclusion
        if !input_navsys_allows(sys, o.sat, navsys) {
            continue;
        }
        let key = (o.time.sec, (o.time.frac * 1e9) as i64);
        let second = post_spp_second_slot(o, sys, pop.ionoopt == 3, pop.correction, nav);
        epochs.entry(key).or_default().push(SppObs {
            time: o.time,
            sat: o.sat,
            sys,
            p: o.p[0],
            snr: o.snr[0],
            snr2: o.snr[second],
            freq2_idx: second,
            code: unpack_obscode(o.code[0]),
            code2: unpack_obscode(o.code[second]),
            // Physical secondary pseudorange. The solver consumes it only for ionoopt=IFLC;
            // satposs may independently use it as geometry fallback exactly like upstream.
            p2: o.p[second],
            l: o.l[0],
            d: o.d[0],
            lli: o.lli[0],
        });
    }
    let opt = SppOptions {
        elmin: pop.elmin,
        // fidelity: upstream pntpos leaves PMODE_SINGLE on the user's iono/trop
        // options; unlike precise modes it does not force IFLC+Saastamoinen.
        iono_brdc: pop.ionoopt == 1,
        trop_saas: pop.tropopt == 1,
        use_iflc: pop.ionoopt == 3,
        // fidelity: ionocorr/tropcorr still add fixed a-priori variance when
        // the deterministic correction is OFF (IONOOPT_OFF/TROPOPT_OFF).
        iono_off_error: pop.ionoopt == 0,
        trop_off_error: pop.tropopt == 0,
        err: pop.err,
        ign_chierr: pop.ign_chierr != 0,
        tdcp: pop.tdcp == 1,
        tdcpjump: pop.tdcpjump,
        thresdop: pop.thresdop,
        rejethres: pop.rejethres,
        rejeminsat: pop.rejeminsat.max(0) as usize,
        raim_fde: pop.posopt[4] != 0,
        maxgdop: pop.maxgdop,
        robust: pop.robust,
        robustk: pop.robustk,
        snrmask: mrtk_core::misc::SnrMask {
            ena: [pop.snrmask.ena[0] != 0, pop.snrmask.ena[1] != 0],
            mask: pop.snrmask.mask,
        },
        ..SppOptions::default()
    };
    let mut x0 = [0.0f64; 10];
    if let Some(pos) = seed {
        x0[0] = pos[0];
        x0[1] = pos[1];
        x0[2] = pos[2];
    }
    let mut out = Vec::new();
    let mut tdcp_state = mrtk_spp::spp::SppTdcpState::default();
    let mut prev = mrtk_spp::spp::SppPrevSolution::default();
    for epobs in epochs.values() {
        if !warm_start {
            x0 = [0.0; 10];
        }
        // fidelity: upstream postpos runs PMODE_SINGLE through rtkpos, whose
        // mandatory pntpos seed receives persistent ssat. Therefore tdcp=1 is
        // live in post-processing too; avepos is the separate ssat=NULL lane.
        let solved = if opt.tdcp {
            mrtk_spp::spp::pntpos_with_init_tdcp(
                epobs,
                nav,
                &opt,
                &nav.ion_gps,
                &mut x0,
                &mut tdcp_state,
                &prev,
            )
        } else {
            pntpos_with_init(epobs, nav, &opt, &nav.ion_gps, &mut x0)
        };
        if let Some(sol) = solved {
            prev = mrtk_spp::spp::SppPrevSolution {
                time: sol.time,
                rr: sol.rr,
                valid: true,
            };
            if sol.rejected {
                continue;
            }
            if let Some(statout) = statout.as_mut() {
                statout.write_spp(&sol, epobs);
            }
            out.push(Sol {
                time: sol.time,
                rr: [
                    sol.rr[0], sol.rr[1], sol.rr[2], sol.vel[0], sol.vel[1], sol.vel[2],
                ],
                qr: sol.qr,
                qv: sol.qv,
                stat: 5, // SOLQ_SINGLE
                ns: sol.ns as i32,
                age: 0.0,
                ratio: 0.0,
                refid: 0,
            });
        }
    }
    out
}

fn ave_receiver_pos(
    inputs: &Inputs,
    rcv: u8,
    ts: Gtime,
    te: Gtime,
    tint: f64,
    popt: &PrcOpt,
) -> Option<[f64; 3]> {
    let base_obs: Vec<mrtk_io::rinex_obs::Obs> = inputs
        .obs
        .iter()
        .filter(|o| o.rcv == rcv)
        .copied()
        .collect();
    if base_obs.is_empty() {
        return None;
    }
    let zero = Gtime::default();
    let mut avopt = popt.clone();
    // fidelity: avepos calls pntpos with ssat=NULL, disabling TDCP even when
    // prcopt.tdcp is set. The shared procpos_single helper otherwise represents
    // the main rtkpos persistent-ssat lane.
    avopt.tdcp = 0;
    if avopt.mode != 0 {
        // fidelity: pntpos non-single override — PPP-family modes (>FIXED)
        // force IFLC when dual-frequency; DGPS/RTK relative modes force the
        // broadcast ionosphere model instead. Both force Saastamoinen trop.
        avopt.ionoopt = if avopt.nf > 1 && avopt.mode > 5 { 3 } else { 1 };
        avopt.tropopt = 1;
    }
    let sols = procpos_single(
        &base_obs,
        &inputs.nav,
        ts,
        te,
        avopt.navsys as u32,
        None,
        &avopt,
        tint,
        false,
        None,
    );
    let mut sum = [0.0; 3];
    let mut n = 0usize;
    for sol in &sols {
        if !screent_input(sol.time, zero, zero, 1.0) {
            continue;
        }
        for k in 0..3 {
            sum[k] += sol.rr[k];
        }
        n += 1;
    }
    if n == 0 {
        return None;
    }
    Some([sum[0] / n as f64, sum[1] / n as f64, sum[2] / n as f64])
}

fn select_base_pos(
    inputs: &Inputs,
    infile: &[&str],
    input_time: Gtime,
    input_end: Gtime,
    tint: f64,
    rov: &str,
    base: &str,
    rover_seed: Option<[f64; 3]>,
    popt: &PrcOpt,
    fopt: &FilOpt,
) -> Result<[f64; 3], String> {
    if popt.refpos == 0 {
        return Ok(popt.rb);
    }
    if popt.refpos == 1 {
        return ave_receiver_pos(inputs, 2, input_time, input_end, tint, popt)
            .ok_or_else(|| "error : station pos computation".to_string());
    }
    if popt.refpos != 2 && popt.refpos != 3 {
        return Ok([0.0; 3]);
    }
    /* POSOPT_RINEX: use the base receiver RINEX header. The rover is identified
    by a different APPROX POSITION than the rover seed, preserving the existing
    Rust receiver-order heuristic. RINEX ANTENNA: DELTA H/E/N is applied as
    upstream E/N/U antenna offset. */
    let mut bpos = [0.0f64; 3];
    let mut station_name = String::new();
    for f in infile {
        let p = reppath_time(f, input_time, rov, base).0;
        for pp in mrtk_io::ionex::expand_path(&p) {
            if !matches!(detect_rinex(&pp), RnxKind::Obs) {
                continue;
            }
            if let Some(bp_raw) = read_approx_pos(&pp) {
                if Some(bp_raw) != rover_seed {
                    bpos = rinex_antenna_position(&pp, bp_raw);
                    station_name = read_marker_name(&pp).unwrap_or_default();
                }
            }
        }
    }
    if popt.refpos == 2 {
        if fopt.stapos.is_empty() || station_name.is_empty() {
            return Err(format!(
                "error : no position of {} in {}",
                station_name, fopt.stapos
            ));
        }
        return getstapos(Path::new(&fopt.stapos), &station_name)
            .ok_or_else(|| format!("error : no position of {} in {}", station_name, fopt.stapos));
    }
    if bpos.iter().all(|v| *v == 0.0) {
        return Err("error : no position in rinex header".to_string());
    }
    Ok(bpos)
}

fn select_rover_pos(
    inputs: &Inputs,
    infile: &[&str],
    input_time: Gtime,
    input_end: Gtime,
    tint: f64,
    rov: &str,
    base: &str,
    popt: &PrcOpt,
    fopt: &FilOpt,
) -> [f64; 3] {
    if popt.rovpos == 0 {
        return popt.ru;
    }
    if popt.rovpos == 1 {
        return ave_receiver_pos(inputs, 1, input_time, input_end, tint, popt).unwrap_or([0.0; 3]);
    }
    if popt.rovpos != 2 && popt.rovpos != 3 {
        return [0.0; 3];
    }
    /* POSOPT_RINEX/FILE: the rover station is the first observation input
    (rcv1 in upstream stas). RINEX ANTENNA: DELTA H/E/N is applied as upstream
    E/N/U antenna offset. */
    let mut rpos = [0.0f64; 3];
    let mut station_name = String::new();
    'outer: for f in infile {
        let p = reppath_time(f, input_time, rov, base).0;
        for pp in mrtk_io::ionex::expand_path(&p) {
            if !matches!(detect_rinex(&pp), RnxKind::Obs) {
                continue;
            }
            if let Some(rp) = read_approx_pos(&pp) {
                rpos = rinex_antenna_position(&pp, rp);
                station_name = read_marker_name(&pp).unwrap_or_default();
                break 'outer;
            }
        }
    }
    if popt.rovpos == 2 {
        if fopt.stapos.is_empty() || station_name.is_empty() {
            return [0.0; 3];
        }
        return getstapos(Path::new(&fopt.stapos), &station_name).unwrap_or([0.0; 3]);
    }
    rpos
}

/// relative positioning pass — fidelity: procpos for PMODE_DGPS/KINEMA-family;
/// pairs rover(rcv1)/base(rcv2) epochs by sequence (receiver clock drift crosses
/// integer-second boundaries), per-epoch spp seed, continuous rtk filter
#[allow(clippy::too_many_arguments)]
fn combine_forward_backward(forward: &[Sol], backward: &[Sol], mode: i32) -> Vec<Sol> {
    const DTTOL: f64 = INPUT_DTTOL;
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut j = backward.len() as isize - 1;
    while i < forward.len() && j >= 0 {
        let b = &backward[j as usize];
        let tt = forward[i].time.timediff(&b.time);
        if tt < -DTTOL {
            out.push(forward[i]);
            i += 1;
            continue;
        }
        if tt > DTTOL {
            out.push(*b);
            j -= 1;
            continue;
        }
        let f = &forward[i];
        let mut sols = if f.stat < b.stat {
            *f
        } else if f.stat > b.stat {
            *b
        } else {
            let mut s = *f;
            s.time = s.time.timeadd(-tt / 2.0);
            if (mode == 2 || mode == 4) && s.stat == 1 {
                let mut degrade = false;
                for k in 0..3 {
                    let dr = f.rr[k] - b.rr[k];
                    let var = f.qr[k] + b.qr[k];
                    if dr * dr > 16.0 * var {
                        degrade = true;
                        break;
                    }
                }
                if degrade {
                    s.stat = 2;
                }
            }
            let mut qf = [0.0; 9];
            let mut qb = [0.0; 9];
            for k in 0..3 {
                qf[k + k * 3] = f.qr[k];
                qb[k + k * 3] = b.qr[k];
            }
            qf[1] = f.qr[3];
            qf[3] = f.qr[3];
            qf[5] = f.qr[4];
            qf[7] = f.qr[4];
            qf[2] = f.qr[5];
            qf[6] = f.qr[5];
            qb[1] = b.qr[3];
            qb[3] = b.qr[3];
            qb[5] = b.qr[4];
            qb[7] = b.qr[4];
            qb[2] = b.qr[5];
            qb[6] = b.qr[5];
            let mut qs = [0.0; 9];
            if mrtk_core::linalg::smoother(
                &f.rr[..3],
                &qf,
                &b.rr[..3],
                &qb,
                3,
                &mut s.rr[..3],
                &mut qs,
            )
            .is_err()
            {
                i += 1;
                j -= 1;
                continue;
            }
            s.qr = [
                qs[0] as f32 as f64,
                qs[4] as f32 as f64,
                qs[8] as f32 as f64,
                qs[1] as f32 as f64,
                qs[5] as f32 as f64,
                qs[2] as f32 as f64,
            ];
            s
        };
        // static-base lanes carry no receiver-dependent baseline adjustment in
        // this port; moving-base rbs subtraction is still unimplemented.
        sols.refid = f.refid;
        out.push(sols);
        i += 1;
        j -= 1;
    }
    out
}

pub(crate) fn rtk_spp_obs(
    rows: &[&mrtk_io::rinex_obs::Obs],
    nav: &mrtk_nav::eph::Nav,
    use_iflc: bool,
    correction: i32,
) -> Vec<SppObs> {
    rows.iter()
        .filter_map(|o| {
            satno2sysprn(o.sat).map(|(sys, _)| {
                let second = post_spp_second_slot(o, sys, use_iflc, correction, nav);
                SppObs {
                    time: o.time,
                    sat: o.sat,
                    sys,
                    p: o.p[0],
                    code: unpack_obscode(o.code[0]),
                    code2: unpack_obscode(o.code[second]),
                    // Physical secondary pseudorange. Measurement use remains solver-mode
                    // gated; satposs may use it only for geometry, like upstream satposs.
                    p2: o.p[second],
                    snr: o.snr[0],
                    snr2: o.snr[second],
                    freq2_idx: second,
                    l: o.l[0],
                    d: o.d[0],
                    lli: o.lli[0],
                }
            })
        })
        .collect()
}

/// Effective options of the mandatory SPP seed inside upstream rtkpos.
/// fidelity: pntpos overrides ionosphere/troposphere for every non-single
/// mode: dual-frequency precise seeds use IFLC, conventional relative seeds
/// use broadcast ionosphere, and both use Saastamoinen troposphere. The
/// PPP-RTK/VRS rover seed additionally receives upstream's private enhanced
/// seed copy; moving-base pntpos does not.
fn rtk_seed_spp_options(pop: &PrcOpt, private_rover_seed: bool) -> SppOptions {
    let use_iflc = pop.nf > 1 && pop.mode > 5; // PMODE_FIXED
    let mut opt = SppOptions {
        elmin: pop.elmin,
        iono_brdc: !use_iflc,
        trop_saas: true,
        use_iflc,
        iono_off_error: false,
        trop_off_error: false,
        err: pop.err,
        ign_chierr: pop.ign_chierr != 0,
        tdcp: pop.tdcp == 1,
        tdcpjump: pop.tdcpjump,
        thresdop: pop.thresdop,
        rejethres: pop.rejethres,
        rejeminsat: pop.rejeminsat.max(0) as usize,
        raim_fde: pop.posopt[4] != 0,
        maxgdop: pop.maxgdop,
        robust: pop.robust,
        robustk: pop.robustk,
        snrmask: mrtk_core::misc::SnrMask {
            ena: [pop.snrmask.ena[0] != 0, pop.snrmask.ena[1] != 0],
            mask: pop.snrmask.mask,
        },
        ..SppOptions::default()
    };
    if private_rover_seed && (pop.mode == 9 || pop.mode == 12) {
        if opt.rejethres == 0.0 {
            opt.rejethres = 20.0;
        }
        if opt.rejeminsat == 0 {
            opt.rejeminsat = 7;
        }
        if pop.enhanced_spp_seed >= 1 {
            opt.err[5] = 50.0;
            opt.err[6] = 0.5;
            opt.tdcp = true;
            opt.tdcpjump = 5.0;
            opt.thresdop = 1.0;
            if pop.enhanced_spp_seed == 2 {
                opt.robust = 1;
                opt.robustk = [1.5, 4.0];
            }
        }
    }
    opt
}

#[allow(clippy::too_many_arguments)] // fidelity-shaped rover/base processing driver
fn procpos_rtk(
    obs: &[mrtk_io::rinex_obs::Obs],
    nav: &mrtk_nav::eph::Nav,
    ts: Gtime,
    te: Gtime,
    navsys: u32,
    base_pos: [f64; 3],
    pop: &PrcOpt,
    tint: f64,
    mut statout: Option<&mut PostStatWriter>,
    rcv_pcv: Option<&mrtk_models::antenna::Pcv>,
) -> Vec<Sol> {
    use mrtk_rtk::rtk::{process_epoch, Rtk, RtkOptions, RtkSppSeed, RtkSppSeedSat};
    use std::collections::BTreeMap;
    let inwin = |t: &Gtime| screent_input(*t, ts, te, tint);
    let mut re: BTreeMap<(i64, i64), Vec<&mrtk_io::rinex_obs::Obs>> = BTreeMap::new();
    let mut be: BTreeMap<(i64, i64), Vec<&mrtk_io::rinex_obs::Obs>> = BTreeMap::new();
    for o in obs {
        if !inwin(&o.time) {
            continue;
        }
        // fidelity: upstream procpos applies the processing navsys mask to the
        // collected inputobs epoch. Rust applies the same predicate before
        // time-keyed grouping; this is equivalent because grouping uses only
        // observation time and receiver index. The mandatory SPP seed must not
        // see out-of-mask systems.
        let Some((sys, _)) = satno2sysprn(o.sat) else {
            continue;
        };
        if !input_navsys_allows(sys, o.sat, navsys) {
            continue;
        }
        let key = (o.time.sec, (o.time.frac * 1e6) as i64);
        match o.rcv {
            1 => re.entry(key).or_default().push(o),
            2 => be.entry(key).or_default().push(o),
            _ => {}
        }
    }
    // fidelity: engine parameters flow from the processing options (sysopts chain)
    let ropt = RtkOptions {
        maxinno: pop.maxinno,
        maxinno_code: -1.0,
        elmin: pop.elmin,
        eratio: [pop.eratio[0], pop.eratio[1], pop.eratio[2]],
        err: pop.err,
        std: pop.std,
        prn: [pop.prn[0], pop.prn[1], pop.prn[2], pop.prn[3], pop.prn[4]],
        arthres: pop.thresar[0],
        thresar1: pop.thresar[1],
        maxout: pop.maxout as u32,
        thresslip: pop.thresslip,
        thresdop: pop.thresdop,
        minlock: pop.minlock,
        sclkstab: pop.sclkstab,
        ionoopt: pop.ionoopt,
        iono_est: pop.ionoopt >= 4,
        iono_adaptive: pop.ionoopt == 9,
        prnionomax: pop.prnionomax,
        beta: pop.beta,
        elmaskar: pop.elmaskar,
        glomodear: pop.glomodear,
        bdsmodear: pop.bdsmodear,
        modear: pop.modear,
        minfixsats: pop.minfixsats,
        mode: pop.mode,
        ru: pop.ru,
        alphaar: pop.alphaar.max(0) as usize,
        dynamics: pop.dynamics != 0,
        armaxdelsat: pop.armaxdelsat.max(0) as usize,
        fixchi: pop.maxinno_ext[4],
        maxinno_ext: pop.maxinno_ext,
        forgetion: pop.forgetion,
        afgainion: pop.afgainion,
        prnadpt: pop.prnadpt != 0,
        forgetpva: pop.forgetpva,
        afgainpva: pop.afgainpva,
        fixhold: pop.modear == 3,
        elmaskhold: pop.elmaskhold,
        varholdamb: pop.varholdamb,
        minfix: pop.minfix,
        nf: pop.nf.max(1) as usize,
        posopt: pop.posopt,
        intpref: pop.intpref != 0,
        maxtdiff: pop.maxtdiff,
        snrmask: mrtk_core::misc::SnrMask {
            ena: [pop.snrmask.ena[0] != 0, pop.snrmask.ena[1] != 0],
            mask: pop.snrmask.mask,
        },
    };
    let mut rtk = Rtk::new(base_pos, ropt);
    rtk.pcv_rover = rcv_pcv.cloned();
    let opt = rtk_seed_spp_options(pop, true);
    let base_opt = rtk_seed_spp_options(pop, false);
    let mut out = Vec::new();
    let mut seed_x = [0.0f64; mrtk_spp::spp::NX];
    let mut seed_tdcp = mrtk_spp::spp::SppTdcpState::default();
    let mut seed_time = Gtime::default();
    let mut seed_rr = [0.0f64; 3];
    /* fidelity: upstream inputobs synchronizes the two receiver streams by
     * observation time, not by index. Forward intpref uses the first base epoch
     * not earlier than rover-DTTOL. Backward passes select the preceding base
     * epoch, matching the reverse input scan that lets intpres interpolate
     * against the already processed later reference epoch. */
    let repochs: Vec<_> = re.into_values().collect();
    let bepochs: Vec<_> = be.into_values().collect();
    let timesec =
        |epoch: &[&mrtk_io::rinex_obs::Obs]| epoch[0].time.sec as f64 + epoch[0].time.frac;
    let mut pairs = Vec::new();
    let mut bi = 0usize;
    for reph in &repochs {
        let rt = timesec(reph);
        if pop.intpref != 0 && pop.soltype != 1 {
            while bi < bepochs.len() && timesec(&bepochs[bi]) < rt - 0.025 {
                bi += 1;
            }
            if bi < bepochs.len() {
                pairs.push((reph, &bepochs[bi]));
            }
        } else {
            while bi + 1 < bepochs.len() && timesec(&bepochs[bi + 1]) <= rt + 0.025 {
                bi += 1;
            }
            if bi < bepochs.len() && timesec(&bepochs[bi]) <= rt + 0.025 {
                pairs.push((reph, &bepochs[bi]));
            }
        }
    }
    // fidelity: execses soltype=backward starts inputobs at the final rover/base
    // observation and walks backward; the output rows retain that reverse order.
    if pop.soltype == 1 {
        pairs.reverse();
    }
    for (robs, bobs) in pairs {
        let spobs = rtk_spp_obs(robs, nav, opt.use_iflc, pop.correction);
        // fidelity: rtkpos passes the persistent rtk->sol/ssat state into every
        // mandatory pntpos seed. The next epoch therefore warm-starts from the
        // previous final relative/single solution, not from a fresh zero state.
        seed_x[..3].copy_from_slice(&seed_rr);
        seed_x[3..].fill(0.0);
        let seed_prev = mrtk_spp::spp::SppPrevSolution {
            time: seed_time,
            rr: seed_rr,
            valid: seed_time.sec != 0 && seed_rr.iter().map(|v| v * v).sum::<f64>().sqrt() > 0.0,
        };
        let solved = if opt.tdcp {
            mrtk_spp::spp::pntpos_with_init_tdcp(
                &spobs,
                nav,
                &opt,
                &nav.ion_gps,
                &mut seed_x,
                &mut seed_tdcp,
                &seed_prev,
            )
        } else {
            mrtk_spp::spp::pntpos_with_init(&spobs, nav, &opt, &nav.ion_gps, &mut seed_x)
        };
        let Some(spp) = solved else {
            continue;
        };
        if spp.rejected && !rtk.opt.dynamics {
            // upstream rtkpos aborts non-dynamics epochs when the mandatory seed
            // fails; the rejected solution nevertheless remains the next warm start.
            seed_time = spp.time;
            seed_rr = spp.rr;
            continue;
        }
        let mut moveb_age = None;
        if pop.mode == 4 {
            // fidelity: PMODE_MOVEB — rtkpos estimates the base station by an
            // independent pntpos each epoch, rejects |age| > 0.05 s, and uses the
            // Doppler-estimated base velocity to time-synchronize rb to the rover.
            let bspobs = rtk_spp_obs(bobs, nav, base_opt.use_iflc, pop.correction);
            let mut bx = [0.0; mrtk_spp::spp::NX];
            let mut bstate = mrtk_spp::spp::SppTdcpState::default();
            let bprev = mrtk_spp::spp::SppPrevSolution::default();
            let Some(bsol) = mrtk_spp::spp::pntpos_with_init_tdcp(
                &bspobs,
                nav,
                &base_opt,
                &nav.ion_gps,
                &mut bx,
                &mut bstate,
                &bprev,
            ) else {
                continue;
            };
            let age = spp.time.timediff(&bsol.time);
            if age.abs() > 0.05 {
                continue;
            }
            rtk.rb = [
                bsol.rr[0] + bsol.vel[0] * age,
                bsol.rr[1] + bsol.vel[1] * age,
                bsol.rr[2] + bsol.vel[2] * age,
            ];
            moveb_age = Some(age);
        }
        let rv: Vec<&mrtk_io::rinex_obs::Obs> = robs.clone();
        let bv: Vec<&mrtk_io::rinex_obs::Obs> = bobs.clone();
        let time = robs[0].time;
        let spp_seed = RtkSppSeed {
            time: spp.time,
            rr: spp.rr,
            vel: spp.vel,
            dtr: spp.dtr,
            sats: spobs
                .iter()
                .zip(spp.azels.iter().copied())
                .zip(spp.vsat.iter().copied())
                .map(|((o, azel), valid)| RtkSppSeedSat::new(o.sat, azel, valid, o.snr))
                .collect(),
        };
        let epoch = process_epoch(&mut rtk, time, &rv, &bv, nav, &spp_seed);
        if let Some(age) = moveb_age {
            rtk.sol_age = age;
        }
        if let Some((rr, fixed)) = epoch {
            // fidelity: conventional relpos copies filter velocity into sol_t
            // when dynamics is on; mrtk_vrs.c copies only the three position
            // components, so the SPP-seeded TDCP velocity survives there too.
            let mut sol_rr = [rr[0], rr[1], rr[2], spp.vel[0], spp.vel[1], spp.vel[2]];
            if rtk.opt.dynamics && rtk.opt.mode != 12 {
                let state = if fixed { &rtk.xa } else { &rtk.x };
                sol_rr[3] = state[3];
                sol_rr[4] = state[4];
                sol_rr[5] = state[5];
            }
            if let Some(statout) = statout.as_mut() {
                statout.write_rtk(&rtk, spp_seed.time, rtk.sol_stat, sol_rr, spp_seed.dtr);
            }
            out.push(Sol {
                // fidelity: rtkpos preserves the receiver-clock-corrected sol.time
                // written by the SPP seed rather than replacing it with raw obs time.
                time: spp.time,
                rr: sol_rr,
                qr: rtk.sol_qr,
                // velocity covariance is not yet exposed by the Rust RTK engine;
                // upstream dynamics/qv propagation remains documented debt.
                qv: [0.0; 6],
                stat: rtk.sol_stat,
                ns: rtk.sol_ns as i32,
                // fidelity: sol_t::age/ratio are float in upstream rtkpos.
                age: rtk.sol_age as f32 as f64,
                ratio: rtk.ratio as f32 as f64,
                refid: 0,
            });
            seed_time = spp.time;
            seed_rr = [sol_rr[0], sol_rr[1], sol_rr[2]];
        } else {
            // fidelity: relative-mode failures still make rtkpos return a processed
            // epoch with SOLQ_NONE after outsingle suppression. outsols writes no row,
            // but the session itself is successful; this matters for upstream's
            // postpos POSOPT_RTCM no-op lane with a zero base position.
            out.push(Sol {
                time: spp.time,
                rr: [
                    spp.rr[0], spp.rr[1], spp.rr[2], spp.vel[0], spp.vel[1], spp.vel[2],
                ],
                qr: spp.qr,
                qv: spp.qv,
                stat: 0,
                ns: spp.ns as i32,
                age: rtk.sol_age as f32 as f64,
                ratio: 0.0,
                refid: 0,
            });
            seed_time = spp.time;
            seed_rr = [spp.rr[0], spp.rr[1], spp.rr[2]];
        }
    }
    out
}

pub(crate) struct PostStatWriter {
    level: i32,
    writer: std::io::BufWriter<std::fs::File>,
}

impl PostStatWriter {
    fn open(outfile: &str, level: i32) -> Option<Self> {
        if level <= 0 {
            return None;
        }
        let file = std::fs::File::create(format!("{outfile}.stat")).ok()?;
        Some(Self {
            level,
            writer: std::io::BufWriter::new(file),
        })
    }

    /// fidelity: conventional-RTK outsolstat. `$SAT` rows are emitted only at
    /// statlevel>1; their trailing code field is empty because conventional RTK
    /// does not record ssat_t.code upstream either.
    fn write_rtk(
        &mut self,
        rtk: &mrtk_rtk::rtk::Rtk,
        time: Gtime,
        stat: i32,
        rr: [f64; 6],
        dtr: [f64; 7],
    ) {
        let mut text = mrtk_rtk::outstat::rtk_outstat(rtk, time, stat, rr, dtr);
        if stat > 0 && self.level > 1 {
            let nfreq = if rtk.opt.mode >= 1 {
                mrtk_rtk::rtk::active_nf(&rtk.opt)
            } else {
                1
            };
            text.push_str(&mrtk_rtk::outstat::rtk_satstat(rtk, time, nfreq));
        }
        use std::io::Write;
        let _ = self.writer.write_all(text.as_bytes());
    }

    /// fidelity: PMODE_SINGLE outsolstat. pntpos writes azimuth/elevation and
    /// primary SNR for every input row, but vs/resp only for rows accepted by
    /// estpos. The adapter reuses the upstream-shaped conventional writer;
    /// non-estimated mode reads only sol_rr/dtr plus ssat satellite rows.
    fn write_spp(&mut self, sol: &mrtk_spp::spp::SppSolution, epobs: &[mrtk_spp::spp::SppObs]) {
        use mrtk_rtk::rtk::{Rtk, RtkOptions};
        let mut ropt = RtkOptions::default();
        ropt.mode = 0;
        let mut adapter = Rtk::new([0.0; 3], ropt);
        for (i, obs) in epobs.iter().enumerate() {
            if obs.sat <= 0 || obs.sat as usize > adapter.ssat.len() {
                continue;
            }
            let ssat = &mut adapter.ssat[obs.sat as usize - 1];
            ssat.azel = sol.azels.get(i).copied().unwrap_or([0.0; 2]);
            ssat.snr[0] = if obs.snr > 0.0 {
                (obs.snr * 1000.0).round() as u16
            } else {
                0
            };
            if sol.vsat.get(i).copied().unwrap_or(false) {
                ssat.vs = true;
                ssat.resp[0] = sol.resp.get(i).copied().unwrap_or(0.0);
            }
        }
        let rr = [
            sol.rr[0], sol.rr[1], sol.rr[2], sol.vel[0], sol.vel[1], sol.vel[2],
        ];
        let mut text = mrtk_rtk::outstat::rtk_outstat(&adapter, sol.time, 5, rr, sol.dtr);
        if self.level > 1 {
            text.push_str(&mrtk_rtk::outstat::rtk_satstat(&adapter, sol.time, 1));
        }
        use std::io::Write;
        let _ = self.writer.write_all(text.as_bytes());
    }

    /// fidelity: PMODE_PPP_RTK outsolstat. State records are written whenever
    /// the internal solution status is nonzero; level > 1 additionally emits
    /// upstream-shaped per-satellite `$SAT` rows.
    pub(crate) fn write_ppprtk(
        &mut self,
        engine: &mrtk_ppprtk::engine::PppRtkEngine,
        time: Gtime,
        stat: i32,
        rr: [f64; 6],
        nfreq: usize,
    ) {
        let mut text = mrtk_ppprtk::outstat::ppprtk_outstat(engine, time, stat, rr);
        if stat > 0 && self.level > 1 {
            text.push_str(&mrtk_ppprtk::outstat::ppprtk_satstat(engine, time, nfreq));
        }
        use std::io::Write;
        let _ = self.writer.write_all(text.as_bytes());
    }

    /// fidelity: SSR2OSR-mode outsolstat. This output is a mixture of two
    /// upstream states: az/el, vs and resp come from the mandatory pntpos seed,
    /// while clas_ssr2osr clears vsat/SNR and then writes the elevation-model
    /// SNR of the generated VRS pseudo-observations. Code fields stay empty in
    /// this lane because the y==NULL zdres path never records ssat.code.
    pub(crate) fn write_ssr2osr(
        &mut self,
        time: Gtime,
        stat: i32,
        rr: [f64; 6],
        pop: &PrcOpt,
        seed_solution: Option<&mrtk_spp::spp::SppSolution>,
        epobs: &[&mrtk_io::rinex_obs::Obs],
        vrs: Option<&mrtk_ppprtk::meas::VrsEpoch>,
    ) {
        use mrtk_rtk::rtk::{Rtk, RtkOptions, NFREQ};
        let mut ropt = RtkOptions::default();
        ropt.mode = pop.mode;
        ropt.dynamics = pop.dynamics != 0;
        ropt.ionoopt = pop.ionoopt;
        ropt.nf = pop.nf.max(1) as usize;
        ropt.posopt = pop.posopt;
        let mut adapter = Rtk::new([0.0; 3], ropt);
        adapter.x[..3].copy_from_slice(&rr[..3]);

        if let Some(solution) = seed_solution {
            for (ix, obs) in epobs.iter().enumerate() {
                if obs.sat <= 0 || obs.sat as usize > adapter.ssat.len() {
                    continue;
                }
                let ssat = &mut adapter.ssat[obs.sat as usize - 1];
                ssat.azel = solution.azels.get(ix).copied().unwrap_or([0.0; 2]);
                if solution.vsat.get(ix).copied().unwrap_or(false) {
                    ssat.vs = true;
                    ssat.resp[0] = solution.resp.get(ix).copied().unwrap_or(0.0);
                }
            }
        }
        if let Some(vrs) = vrs {
            for satmeas in &vrs.sats {
                if satmeas.sat <= 0 || satmeas.sat as usize > adapter.ssat.len() {
                    continue;
                }
                let ssat = &mut adapter.ssat[satmeas.sat as usize - 1];
                for j in 0..satmeas.ns.min(NFREQ) {
                    if satmeas.code[j] == 0 || (satmeas.p[j] == 0.0 && satmeas.c[j] == 0.0) {
                        continue;
                    }
                    let snr_db = if pop.posopt[11] > 0 {
                        pop.posopt[11] as f64
                    } else {
                        25.0 + 20.0 * satmeas.azel[1].sin()
                    };
                    // fidelity: upstream stores (uint16_t)(snr_db/SNR_UNIT);
                    // conversion is truncation, not nearest-integer rounding.
                    ssat.snr[j] = (snr_db / 0.001) as u16;
                }
            }
        }

        let mut text = mrtk_rtk::outstat::rtk_outstat(&adapter, time, stat, rr, [0.0; 7]);
        if stat > 0 && self.level > 1 {
            let nfreq = if pop.ionoopt == 3 {
                1
            } else {
                (pop.nf.max(1) as usize).min(NFREQ)
            };
            text.push_str(&mrtk_rtk::outstat::rtk_satstat(&adapter, time, nfreq));
        }
        use std::io::Write;
        let _ = self.writer.write_all(text.as_bytes());
    }

    /// fidelity: rtkpos outsolstat for the supported PPP engines. State rows
    /// are emitted for forward and backward passes independently; combined
    /// processing therefore repeats epochs, exactly as upstream.
    fn write_ppp(&mut self, ppp: &mrtk_ppp::ppp::Ppp, stat: i32, rr: [f64; 6], pop: &PrcOpt) {
        let mut text = mrtk_ppp::outstat::ppp_outstat(
            ppp,
            ppp.sol_time,
            stat,
            rr,
            pop.dynamics != 0,
            pop.tropopt,
            pop.ionoopt,
        );
        if self.level > 1 {
            let iflc = pop.ionoopt == mrtk_ppp::outstat::IONOOPT_IFLC;
            let nfreq = if iflc {
                1
            } else {
                pop.nf.clamp(1, mrtk_ppp::ppp::NFREQ as i32) as usize
            };
            text.push_str(&mrtk_ppp::outstat::ppp_satstat(
                ppp,
                ppp.sol_time,
                nfreq,
                iflc,
            ));
        }
        use std::io::Write;
        let _ = self.writer.write_all(text.as_bytes());
    }
}

fn ppp_output_meta(
    ppp: &mrtk_ppp::ppp::Ppp,
    obs: &[&mrtk_io::rinex_obs::Obs],
    quality: u8,
) -> ([f64; 6], i32, i32, f64, f64) {
    // fidelity: ppp update_stat counts one row per observation satellite when
    // the first-frequency residual lane survived the final ppp_res pass, maps
    // ns<MIN_NSAT_SOL to SOLQ_NONE, and writes float qr/age/ratio metadata.
    let mut ns = 0;
    for o in obs {
        let si = (o.sat - 1) as usize;
        if si < ppp.ssat.len() && ppp.ssat[si].vsat[0] != 0 {
            ns += 1;
        }
    }
    (
        ppp.prev_qr,
        if ns < 4 { 0 } else { quality as i32 },
        ns,
        ppp.age as f64,
        ppp.ratio as f64,
    )
}

fn ppp_options_from_prcopt(pop: &PrcOpt) -> mrtk_ppp::ppp::PppOptions {
    // fidelity: rtksvrstart's prcopt->rtk.opt PPP subset. postpos passes the
    // same processing options to rtkpos; copying only a subset silently drops
    // process noise, outlier/slip gates, signal plans and antenna correction
    // switches that upstream consumes.
    let mut opt = mrtk_ppp::ppp::PppOptions {
        elmin: pop.elmin,
        armaxiter: pop.armaxiter.max(0) as usize,
        elmaskar: pop.elmaskar,
        ar: pop.modear >= 1,
        arsys: pop.arsys,
        ionocorr: pop.ionocorr != 0,
        pppopt: pop.pppopt.clone(),
        correction: pop.correction,
        ionoopt: pop.ionoopt,
        unbias: pop.unbias != 0,
        maxbiasdt: pop.maxbiasdt as f64,
        sigplan: pop.sigplan,
        maxinno: pop.maxinno,
        thresslip: pop.thresslip,
        maxout: pop.maxout.max(0) as u32,
        thresdop: pop.thresdop,
        sateph: pop.sateph,
        tidecorr: pop.tidecorr != 0,
        tidecorr_mode: pop.tidecorr,
        tropopt: pop.tropopt,
        mode: pop.mode,
        dynamics: pop.dynamics != 0,
        ru: pop.ru,
        phase_windup: pop.posopt[2] != 0,
        exclude_eclipse: pop.posopt[3] != 0,
        satellite_pcv: pop.posopt[0] != 0,
        receiver_pcv: pop.posopt[1] != 0,
        snrmask: mrtk_core::misc::SnrMask {
            ena: [pop.snrmask.ena[0] != 0, pop.snrmask.ena[1] != 0],
            mask: pop.snrmask.mask,
        },
        semicodeless_fact: pop.semicodeless_fact,
        ..mrtk_ppp::ppp::PppOptions::default()
    };
    opt.err = pop.err;
    opt.eratio = pop.eratio;
    opt.uraratio = pop.uraratio;
    opt.prn.copy_from_slice(&pop.prn[..6]);
    opt.thresar = [pop.thresar[0], pop.thresar[1]];
    opt
}

/// ppp pass — fidelity: procpos for PMODE_PPP-family; precise orbits/clocks per
/// epoch (pephpos/pephclk on sp3+clk), precise-spp seed (pntpos_ext), continuous
/// ppp filter. driver pattern ported from crates/mrtk-ppp/examples/pppseries.rs
fn procpos_ppp(
    inputs: &Inputs,
    ts: Gtime,
    te: Gtime,
    tint: f64,
    pop: &PrcOpt,
    mut statout: Option<&mut PostStatWriter>,
) -> Vec<Sol> {
    use mrtk_core::coord::CLIGHT;
    use mrtk_nav::peph::Peph;
    use mrtk_ppp::ppp::{ppp_epoch, Ppp};
    use mrtk_spp::{pntpos_ext, SatData};
    use std::collections::BTreeMap;
    let obs = &inputs.obs;
    let nav = &inputs.nav;
    let mut peps: BTreeMap<i32, Vec<Peph>> = BTreeMap::new();
    for p in &inputs.sp3 {
        peps.entry(p.sat).or_default().push(*p);
    }
    let mut clk_epochs: Vec<Gtime> = inputs.clk.iter().map(|c| c.time).collect();
    clk_epochs.sort_by(|a, b| a.sec.cmp(&b.sec).then_with(|| a.frac.total_cmp(&b.frac)));
    clk_epochs.dedup();
    let mut pclks: BTreeMap<i32, Vec<Peph>> = BTreeMap::new();
    for c in &inputs.clk {
        pclks.entry(c.sat).or_default().push(Peph {
            time: c.time,
            sat: c.sat,
            pos: [0.0; 3],
            clock: Some(c.clock),
            std: [0.0, 0.0, 0.0, c.std as f32],
            vel: [0.0; 4],
            vst: [0.0; 4],
        });
    }
    for rows in pclks.values_mut() {
        mrtk_nav::peph::complete_clk_grid(rows, &clk_epochs);
    }
    let mut epochs: BTreeMap<(i64, i64), Vec<&mrtk_io::rinex_obs::Obs>> = BTreeMap::new();
    for o in obs {
        if o.rcv != 1 && o.rcv != 0 {
            continue; // rover only — fidelity: ppp has no base
        }
        if !screent_input(o.time, ts, te, tint) {
            continue;
        }
        // fidelity: navsys mask — upstream procpos excludes systems outside the mask;
        // omitting this admitted the full multi-GNSS set into a GPS-only reference lane
        if let Some((sys, _)) = satno2sysprn(o.sat) {
            if !input_navsys_allows(sys, o.sat, pop.navsys as u32) {
                continue;
            }
        }
        epochs
            .entry((o.time.sec, (o.time.frac * 1e6) as i64))
            .or_default()
            .push(o);
    }
    let mut ppp = Ppp::new(ppp_options_from_prcopt(pop));
    ppp.erp = inputs.erp.clone();
    ppp.satpcv = inputs.satpcv.clone();
    ppp.rcv_pcv = inputs.rcv_pcv.clone();
    ppp.rcv_antdel = inputs.rcv_antdel;
    ppp.bias_store = Some(inputs.biass.clone());
    ppp.staname = if pop.staname.is_empty() {
        inputs.rover_sta_name.clone().unwrap_or_default()
    } else {
        pop.staname.clone()
    };
    // fidelity: udsatcb/udsatpb — OSB values negated at load, converted ns->m
    for b in &inputs.bia {
        let bm = -b.bias * CLIGHT / 1e9;
        if b.code1[0] == b'C' {
            ppp.osb_code.push((b.sat, b.code1, bm));
        } else if b.code1[0] == b'L' {
            ppp.osb_phase.push((b.sat, b.code1, bm));
        }
    }
    /* fidelity: pntpos precise-mode override — PPP seeds use IFLC ionosphere
    (nf>1) plus Saastamoinen troposphere regardless of engine options, with the
    engine error model and elevation mask. */
    let opt = SppOptions {
        elmin: pop.elmin,
        iono_brdc: !(pop.nf > 1),
        use_iflc: pop.nf > 1,
        trop_saas: true,
        err: pop.err,
        ign_chierr: pop.ign_chierr != 0,
        snrmask: mrtk_core::misc::SnrMask {
            ena: [pop.snrmask.ena[0] != 0, pop.snrmask.ena[1] != 0],
            mask: pop.snrmask.mask,
        },
        ..SppOptions::default()
    };
    let mut last_time: Option<Gtime> = None;
    /* fidelity: rtkinit zeroes sol.rr/sol.dtr. The precise PPP seed shares
    rtk->sol with the PPP result, so the next epoch starts estpos from that
    warm position while clock states are reset inside the solver. */
    let mut warm_rr = [0.0; 3];
    let mut warm_xclk = [0.0; mrtk_ppp::ppp::NC];
    let mut out = Vec::new();
    let seed_override: Option<Vec<[f64; 4]>> = std::env::var("PPP_SEEDFILE").ok().and_then(|p| {
        std::fs::read_to_string(p).ok().map(|txt| {
            txt.lines()
                .filter_map(|l| {
                    let f: Vec<&str> = l.split_whitespace().collect();
                    if f.len() >= 5 {
                        Some([
                            f[2].parse().ok()?,
                            f[3].parse().ok()?,
                            f[4].parse().ok()?,
                            if f.len() >= 6 {
                                f[5].parse().unwrap_or(0.0)
                            } else {
                                0.0
                            },
                        ])
                    } else {
                        None
                    }
                })
                .collect()
        })
    });
    // fidelity: upstream pppos caches per-frequency satellite PCO residuals only
    // for uncombined IGS PPP. In IFLC the reference-pair residuals cancel, but a
    // higher-slot fallback pair must not reintroduce them.
    let use_sat_pco = pop.posopt[0] != 0
        && pop.sateph == 1
        && ppp.opt.correction == mrtk_ppp::ssr_meas::CORR_IGS
        && pop.ionoopt == 4;
    let mut epoch_idx = 0usize;
    let mut epoch_order: Vec<_> = epochs.values().collect();
    // fidelity: execses backward inputobs walks epochs in reverse order while
    // retaining chronological satellite order inside each epoch.
    if pop.soltype == 1 {
        epoch_order.reverse();
    }
    for ep in epoch_order {
        let cands: Vec<_> = ep
            .iter()
            .filter(|o| o.sat >= 1 && (o.sat as usize) <= mrtk_ppp::ppp::MAXSAT)
            .copied()
            .collect();
        if cands.len() < 4 {
            continue;
        }
        let mut rs = Vec::new();
        let mut vels: Vec<[f64; 3]> = Vec::new();
        let mut dts = Vec::new();
        let mut var_rs = Vec::new();
        let mut used: Vec<&mrtk_io::rinex_obs::Obs> = Vec::new();
        let mut sat_pco_rows = Vec::new();
        for o in &cands {
            /* fidelity: pppos passes every input observation through udstate;
            a satellite whose position/clock evaluation fails is excluded in
            ppp_res by invalid geometry/svh, not removed from the observation
            array. Keeping the row here preserves upstream LLI/GF/MW slip and
            outage memory for satellites that become usable later. */
            let computed = if pop.sateph == 0 {
                // fidelity: satposs EPHOPT_BRDC — no precise product is required
                // for PPP when the ephemeris option explicitly selects broadcast.
                let pos = mrtk_models::ssrpos::satposs_brdc(o.time, o.time, o.sat, &o.p, nav);
                if pos.ok {
                    Some((
                        [pos.rs[0], pos.rs[1], pos.rs[2]],
                        pos.dts[0],
                        pos.var,
                        [pos.rs[3], pos.rs[4], pos.rs[5]],
                        [[0.0; 3]; mrtk_io::sigplan::NFREQPCV],
                    ))
                } else {
                    None
                }
            } else {
                (|| {
                    let pe = peps.get(&o.sat)?;
                    let pr = if o.p[0] != 0.0 { o.p[0] } else { o.p[1] };
                    if pr == 0.0 {
                        return None;
                    }
                    let mut t_tx = o.time.timeadd(-pr / CLIGHT);
                    // broadcast clock as the first correction iteration — fidelity: pppseries
                    // fidelity: upstream ephclk/selgeph select by teph (the OBSERVATION epoch),
                    // not t_tx — the 0.1s difference decides boundary cases at the MAXDTOE gate
                    let bdt = if let Some(eph) = nav.eph_for(o.sat, o.time) {
                        mrtk_nav::ephclk::ephclk_with(t_tx, eph)?
                    } else {
                        let g = nav.geph_for(o.sat, o.time)?;
                        let mut t = t_tx.timediff(&g.toe);
                        for _ in 0..2 {
                            t = t_tx.timediff(&g.toe) - (-g.taun + g.gamn * t);
                        }
                        -g.taun + g.gamn * t
                    };
                    t_tx = t_tx.timeadd(-bdt);
                    let empty_clk: Vec<Peph> = Vec::new();
                    let pc = if inputs.clk.is_empty() {
                        None
                    } else {
                        Some(
                            pclks
                                .get(&o.sat)
                                .map_or(empty_clk.as_slice(), std::vec::Vec::as_slice),
                        )
                    };
                    let (sys, _) = satno2sysprn(o.sat).unwrap_or((NavSys::Gps, 0));
                    let default_pcv;
                    let pcv = if let Some(found) = inputs
                        .satpcv
                        .get(o.sat as usize - 1)
                        .and_then(|v| v.as_ref())
                    {
                        found
                    } else {
                        default_pcv = mrtk_models::antenna::Pcv::default();
                        &default_pcv
                    };
                    let (rs6, dts2, var) = mrtk_models::satant::peph2pos_apc(
                        t_tx,
                        pe,
                        pc,
                        navsys_bits(sys, o.sat),
                        pcv,
                        Some(&pop.sigplan),
                    )?;
                    let mut pco = [[0.0; 3]; mrtk_io::sigplan::NFREQPCV];
                    if use_sat_pco {
                        if let Some((com6, ..)) = mrtk_nav::peph::peph2pos(t_tx, pe, pc) {
                            let rs_apc = [rs6[0], rs6[1], rs6[2]];
                            let xyz_com = [com6[0], com6[1], com6[2]];
                            let codes: Vec<u8> =
                                o.code.iter().map(|code| unpack_obscode(*code)).collect();
                            mrtk_models::satant::satantpco(
                                t_tx,
                                &rs_apc,
                                &xyz_com,
                                navsys_bits(sys, o.sat),
                                pcv,
                                pcv.sat == o.sat,
                                &codes,
                                &o.p,
                                &o.l,
                                Some(&pop.sigplan),
                                &mut pco,
                            );
                        }
                    }
                    Some((
                        [rs6[0], rs6[1], rs6[2]],
                        dts2[0],
                        var,
                        [rs6[3], rs6[4], rs6[5]],
                        pco,
                    ))
                })()
            };
            if let Some((r, dt, var, vel, pco)) = computed {
                rs.push(r);
                dts.push(dt);
                var_rs.push(var);
                vels.push(vel);
                sat_pco_rows.push(pco);
            } else {
                rs.push([0.0; 3]);
                dts.push(0.0);
                var_rs.push(0.0);
                vels.push([0.0; 3]);
                sat_pco_rows.push([[0.0; 3]; mrtk_io::sigplan::NFREQPCV]);
            }
            used.push(*o);
        }
        if used.len() < 4 {
            continue;
        }
        let mut spobs: Vec<SppObs> = Vec::new();
        let mut sd: Vec<SatData> = Vec::new();
        for (i, o) in used.iter().enumerate() {
            if o.p[0] == 0.0 {
                continue;
            }
            let Some((sys, _)) = satno2sysprn(o.sat) else {
                continue;
            };
            let second = post_spp_second_slot(o, sys, pop.ionoopt == 3, pop.correction, nav);
            if o.p[second] == 0.0 {
                continue;
            }
            spobs.push(SppObs {
                time: o.time,
                sat: o.sat,
                sys,
                p: o.p[0],
                code: unpack_obscode(o.code[0]),
                code2: unpack_obscode(o.code[second]),
                // fidelity: dual-frequency seed — matches upstream ztd-init exactly
                // (2.47838 vs upstream 2.4782); single-freq seeds were 7.5m off in height
                p2: o.p[second],
                snr: o.snr[0],
                snr2: o.snr[second],
                freq2_idx: second,
                l: o.l[0],
                d: o.d[0],
                lli: o.lli[0],
            });
            sd.push(SatData {
                rs: rs[i],
                rsv: [0.0; 3],
                dts: dts[i],
                ddts: 0.0,
                var: var_rs[i],
                ok: rs[i] != [0.0; 3],
            });
        }
        let mut xseed = [
            warm_rr[0], warm_rr[1], warm_rr[2], 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        ];
        let xseed_before = xseed;
        let pspp = pntpos_ext(&spobs, &sd, nav, &opt, &nav.ion_gps, &mut xseed);
        /* fidelity: estpos writes a converged state to sol before validation,
        so even a rejected SPP result is the next epoch's warm start. A
        non-converged solver leaves sol untouched; mutation of xseed is the
        adapter-visible evidence that the convergence write happened. */
        if xseed != xseed_before {
            warm_rr = [xseed[0], xseed[1], xseed[2]];
            warm_xclk.copy_from_slice(&xseed[3..3 + mrtk_ppp::ppp::NC]);
        }
        if std::env::var("PPP_SEEDDBG").is_ok() {
            eprintln!(
                "seeddbg sats={:?}",
                spobs.iter().map(|o| o.sat).collect::<Vec<_>>()
            );
            eprintln!(
                "seeddbg precise={} rr={:.3} {:.3} {:.3}",
                pspp.is_some(),
                pspp.as_ref().map(|s| s.rr).unwrap_or(warm_rr)[0],
                pspp.as_ref().map(|s| s.rr).unwrap_or(warm_rr)[1],
                pspp.as_ref().map(|s| s.rr).unwrap_or(warm_rr)[2]
            );
        }
        let (rr0, dtr) = match pspp {
            Some(s) => {
                /* fidelity: pntpos clears and rewrites ssat vs/azel before the
                positioning engine continues. PPP consumes vs as an input gate
                and azel for temporal ionospheric process noise. */
                for ss in &mut ppp.ssat {
                    ss.vs = false;
                    ss.azel = [0.0; 2];
                    ss.azel_el = 0.0;
                }
                for (row, o) in spobs.iter().enumerate() {
                    if !(1..=mrtk_ppp::ppp::MAXSAT as i32).contains(&o.sat) {
                        continue;
                    }
                    let ss = &mut ppp.ssat[(o.sat - 1) as usize];
                    let azel = s.azels.get(row).copied().unwrap_or([0.0; 2]);
                    ss.azel = azel;
                    ss.azel_el = azel[1];
                    ss.vs = s.vsat.get(row).copied().unwrap_or(false);
                }
                (s.rr, s.xclk)
            }
            None => {
                if pop.dynamics != 0 {
                    (warm_rr, warm_xclk)
                } else {
                    continue;
                }
            }
        };
        // experiment: PPP_SEEDFILE=<path> overrides the per-epoch seed with the upstream
        // seed series (decisive test: does the residual transient vanish with exact seeds?)
        let (rr0, dtr) = if let Some(seeds) = seed_override.as_ref() {
            if epoch_idx < seeds.len() {
                let sv = seeds[epoch_idx];
                let mut d = dtr;
                if sv[3] != 0.0 {
                    d[0] = sv[3];
                }
                ([sv[0], sv[1], sv[2]], d)
            } else {
                (rr0, dtr)
            }
        } else {
            (rr0, dtr)
        };
        let time = used[0].time;
        epoch_idx += 1;
        if let Some(lt) = last_time {
            ppp.tt = (time.sec - lt.sec) as f64 + (time.frac - lt.frac);
        }
        for o in &used {
            if let Some(g) = nav.geph_for(o.sat, o.time) {
                ppp.glo_fcn[(o.sat - 1) as usize] = g.frq + 8;
            }
        }
        ppp.sat_pco = if use_sat_pco {
            Some(sat_pco_rows)
        } else {
            None
        };
        if let Some((rr, q)) = ppp_epoch(
            &mut ppp, time, &used, &rs, &vels, &dts, &var_rs, &rr0, &dtr, None, None,
        ) {
            /* fidelity: pppos writes its filtered position and clock states back
            into the same rtk->sol object consumed by the next epoch's seed. */
            warm_rr = rr;
            warm_xclk[0] = ppp.x[mrtk_ppp::ppp::ic(0)];
            for i in 1..mrtk_ppp::ppp::NC {
                warm_xclk[i] = ppp.x[mrtk_ppp::ppp::ic(i)] - ppp.x[mrtk_ppp::ppp::ic(0)];
            }
            last_time = Some(time);
            let (qr, stat, ns, age, ratio) = ppp_output_meta(&ppp, &used, q);
            if let Some(st) = statout.as_deref_mut() {
                st.write_ppp(&ppp, stat, [rr[0], rr[1], rr[2], 0.0, 0.0, 0.0], pop);
            }
            out.push(Sol {
                // fidelity: ppppos preserves the receiver-clock-corrected sol.time
                // written by the SPP seed rather than replacing it with raw obs time.
                time: ppp.sol_time,
                rr: [rr[0], rr[1], rr[2], 0.0, 0.0, 0.0],
                qr,
                qv: [0.0; 6],
                stat,
                ns,
                age,
                ratio,
                refid: 0,
            });
        } else {
            last_time = Some(time);
        }
    }
    out
}

/// conversion fidelity: update_rtcm's rtcm->ssr copy. Both RTCM SSR storage
/// and the navigation correction table now expose the upstream ssr_t field
/// surface; the post driver does not apply realtime's broadcast-IODE gate.
fn rtcmssr_to_nav_ssr(src: &mrtk_rtcm::ssr::Ssr) -> mrtk_nav::has::Ssr {
    let mut dst = mrtk_nav::has::Ssr {
        t0: src.t0,
        udi: src.udi,
        iod: src.iod,
        iode: src.iode,
        iodcrc: src.iodcrc,
        ura: src.ura,
        refd: src.refd,
        deph: src.deph,
        ddeph: src.ddeph,
        dclk: src.dclk,
        hrclk: src.hrclk,
        yaw_ang: src.yaw_ang,
        yaw_rate: src.yaw_rate,
        update: src.update,
        vendor: src.vendor,
        ..Default::default()
    };
    for k in 0..mrtk_nav::has::MAXCODE {
        dst.cbias[k] = src.cbias[k];
        dst.pbias[k] = src.pbias[k];
        dst.vcbias[k] = src.vcbias[k];
        dst.vpbias[k] = src.vpbias[k];
        dst.discnt[k] = src.discnt[k];
        dst.stdpb[k] = src.stdpb[k];
    }
    dst
}

/// conversion fidelity: update_ssr's mcssr->nav_ssr copy (the realtime copy
/// lives in mrtk-rtksvr decode.rs; post streaming shares the semantics)
fn mcssr_to_nav_ssr(src: &mrtk_rcv::mcssr::Ssr) -> mrtk_nav::has::Ssr {
    let mut dst = mrtk_nav::has::Ssr {
        t0: src.t0,
        udi: src.udi,
        iod: src.iod,
        iode: src.iode,
        deph: src.deph,
        ddeph: src.ddeph,
        dclk: src.dclk,
        ura: src.ura,
        update: src.update as u8,
        ..Default::default()
    };
    for k in 0..mrtk_nav::has::MAXCODE {
        dst.cbias[k] = src.cbias[k];
        dst.pbias[k] = src.pbias[k] as f64;
        dst.vcbias[k] = src.vcbias[k] as i32;
        dst.vpbias[k] = src.vpbias[k] as i32;
        dst.discnt[k] = src.discnt[k];
    }
    dst
}

/// fidelity: update_qzssl6e — pump L6E frames until the frame clock reaches
/// the epoch, syncing consistent updates into the shared correction table.
/// Unlike realtime update_ssr there is no broadcast-IODE gate here, exactly
/// as upstream post.
fn update_qzssl6e(
    time: Gtime,
    inp: &mut mrtk_rcv::mcssr::L6eInput,
    reader: &mut std::io::BufReader<std::fs::File>,
    nav_ssr: &mut [mrtk_nav::has::Ssr],
) {
    while inp.mc.gt.timediff(&time) < 1e-3 {
        for i in 0..inp.ssr.len().min(nav_ssr.len()) {
            if inp.ssr[i].update == 0
                || inp.ssr[i].iod[0] != inp.ssr[i].iod[1]
                || time.timediff(&inp.ssr[i].t0[0]) < -1e-3
            {
                continue;
            }
            nav_ssr[i] = mcssr_to_nav_ssr(&inp.ssr[i]);
            inp.ssr[i].update = 0;
        }
        if mrtk_rcv::mcssr::input_qzssl6ef(inp, reader) < -1 {
            break;
        }
    }
}

struct PostRtcmInput {
    template: String,
    path: String,
    rtcm: Box<mrtk_rtcm::rtcm::Rtcm>,
    reader: Option<std::io::BufReader<std::fs::File>>,
}

/// fidelity: update_rtcm — expand time keywords against the processing epoch,
/// reopen the correction log when the expanded path changes, then pump the
/// RTCM3 stream until its decoded clock reaches the epoch and sync consistent
/// correction sets. The local iono/trop block transfer (`block2stat`) is not
/// yet represented in the Rust post navigation store.
fn update_rtcm(time: Gtime, input: &mut PostRtcmInput, nav_ssr: &mut [mrtk_nav::has::Ssr]) {
    let (path, _) = reppath_time(&input.template, time, "", "");
    if path != input.path {
        input.path = path.clone();
        input.reader = None;
        if let Ok(file) = std::fs::File::open(&path) {
            input.rtcm.time = time;
            let mut reader = std::io::BufReader::new(file);
            /* fidelity: upstream primes one decode immediately after opening or
            swapping the correction file, before the catch-up loop. */
            let _ = mrtk_rtcm::rtcm::input_rtcm3f(&mut input.rtcm, &mut reader);
            input.reader = Some(reader);
        }
    }
    let Some(reader) = input.reader.as_mut() else {
        return;
    };
    while input.rtcm.time.timediff(&time) < 1e-3 {
        if mrtk_rtcm::rtcm::input_rtcm3f(&mut input.rtcm, reader) < -1 {
            break;
        }
        for i in 0..input.rtcm.ssr.len().min(nav_ssr.len()) {
            if input.rtcm.ssr[i].update == 0
                || input.rtcm.ssr[i].iod[0] != input.rtcm.ssr[i].iod[1]
                || time.timediff(&input.rtcm.ssr[i].t0[0]) < -1e-3
            {
                continue;
            }
            nav_ssr[i] = rtcmssr_to_nav_ssr(&input.rtcm.ssr[i]);
            input.rtcm.ssr[i].update = 0;
        }
    }
}

struct PostHasInput {
    template: String,
    path: String,
    has: mrtk_nav::has::Has,
    reader: Option<std::io::BufReader<std::fs::File>>,
    pending: Option<[u8; 64]>,
}

fn has_record_parts(rec: &[u8; 64]) -> (Gtime, i32) {
    let tow_ms = u32::from_le_bytes([rec[0], rec[1], rec[2], rec[3]]);
    let week = i32::from(u16::from_le_bytes([rec[4], rec[5]]));
    (Gtime::gpst(week, tow_ms as f64 * 1e-3), i32::from(rec[6]))
}

/// fidelity: update_gal_has + has_input_file — reopen a time-keyword-expanded
/// .has log when its path changes, consume every 64-byte little-endian page
/// record up to the processing epoch, rewind the first future record, then
/// copy consistent completed correction sets into SSR channel 0.
fn update_gal_has(time: Gtime, input: &mut PostHasInput, nav_ssr: &mut [mrtk_nav::has::Ssr]) {
    let (path, _) = reppath_time(&input.template, time, "", "");
    if path != input.path {
        input.path = path.clone();
        input.reader = std::fs::File::open(&path).ok().map(std::io::BufReader::new);
        input.pending = None;
    }
    let Some(reader) = input.reader.as_mut() else {
        return;
    };
    loop {
        let rec = if let Some(rec) = input.pending.take() {
            rec
        } else {
            let mut rec = [0u8; 64];
            if std::io::Read::read_exact(reader, &mut rec).is_err() {
                break;
            }
            rec
        };
        let (rec_time, prn) = has_record_parts(&rec);
        if rec_time.timediff(&time) > 0.0 {
            input.pending = Some(rec);
            break;
        }
        mrtk_nav::has::has_input_page(&mut input.has, prn, &rec[8..], rec_time);
    }
    for i in 0..mrtk_ppp::ppp::MAXSAT.min(nav_ssr.len()) {
        if input.has.ssr[i].update == 0
            || input.has.ssr[i].iod[0] != input.has.ssr[i].iod[1]
            || time.timediff(&input.has.ssr[i].t0[0]) < -1e-3
        {
            continue;
        }
        nav_ssr[i] = input.has.ssr[i].clone();
        input.has.ssr[i].update = 0;
    }
}

/// fidelity: the broadcast+SSR branch of the postpos PPP pass — per-epoch
/// L6E correction streaming (update_qzssl6e), satposs_ssr positions and the
/// persistent ppp filter, mirroring the realtime rtkpos_ppp driver whose
/// display parity is proven on the LG290P lane. The precise-products driver
/// above remains the sp3/clk lane.
fn procpos_ppp_ssr(
    inputs: &Inputs,
    ts: Gtime,
    te: Gtime,
    tint: f64,
    pop: &PrcOpt,
    mut statout: Option<&mut PostStatWriter>,
) -> Vec<Sol> {
    use mrtk_ppp::ppp::{ppp_epoch, Ppp};
    use mrtk_spp::{pntpos_ext, SatData};
    let obs = &inputs.obs;
    let nav = &inputs.nav;
    let mut epochs: BTreeMap<(i64, i64), Vec<&mrtk_io::rinex_obs::Obs>> = BTreeMap::new();
    for o in obs {
        if o.rcv != 1 && o.rcv != 0 {
            continue;
        }
        if !screent_input(o.time, ts, te, tint) {
            continue;
        }
        if let Some((sys, _)) = satno2sysprn(o.sat) {
            if !input_navsys_allows(sys, o.sat, pop.navsys as u32) {
                continue;
            }
        }
        epochs
            .entry((o.time.sec, (o.time.frac * 1e6) as i64))
            .or_default()
            .push(o);
    }
    let has_pvs_input =
        pop.correction == mrtk_ppp::ssr_meas::CORR_SOUTHPAN_PVS && !inputs.sbs_msgs.is_empty();
    if inputs.l6e_file.is_none()
        && inputs.rtcm_file.is_none()
        && inputs.has_file.is_none()
        && !has_pvs_input
    {
        return Vec::new();
    }
    let first_time = epochs
        .iter()
        .next()
        .and_then(|(_, first)| first.first().map(|o| o.time));
    /* fidelity adaptation: upstream seeds correction-stream week references
    from cpu time inside adjweek; postprocessing of archive data seeds
    deterministically from the first observation epoch, which is within the
    same half-week rollover window for any same-week dataset */
    let mut l6e_state = inputs.l6e_file.clone().and_then(|path| {
        let file = std::fs::File::open(&path)
            .map_err(|_| eprintln!("qzssl6e file open error: {path}"))
            .ok()?;
        let mut inp = mrtk_rcv::mcssr::L6eInput::default();
        if let Some(time) = first_time {
            mrtk_rcv::mcssr::init_mcssr(&mut inp.mc, time);
        }
        Some((inp, std::io::BufReader::new(file)))
    });
    let mut rtcm_state = inputs.rtcm_file.clone().map(|path| {
        let mut rtcm = Box::new(mrtk_rtcm::rtcm::Rtcm::default());
        /* fidelity: init_rtcm caller copies the processing rtcmopt. The
        separate RTCM MSM signal-plan representation is still not mapped in
        postprocessing; this SSR correction lane never exercises MSM cells. */
        rtcm.opt = pop.rtcmopt.clone();
        if let Some(time) = first_time {
            rtcm.time = time;
        }
        PostRtcmInput {
            template: path,
            path: String::new(),
            rtcm,
            reader: None,
        }
    });
    let mut has_state = inputs.has_file.clone().map(|template| PostHasInput {
        template,
        path: String::new(),
        has: mrtk_nav::has::Has::default(),
        reader: None,
        pending: None,
    });
    if l6e_state.is_none() && rtcm_state.is_none() && has_state.is_none() && !has_pvs_input {
        return Vec::new();
    }
    let mut nav_ssr = vec![mrtk_nav::has::Ssr::default(); mrtk_ppp::ppp::MAXSAT];
    let mut ipvs = 0usize;

    let reference = if pop.sateph == 4 {
        mrtk_models::ssrpos::SsrReference::Com
    } else {
        mrtk_models::ssrpos::SsrReference::Apc
    };
    let mut ppp = Ppp::new(ppp_options_from_prcopt(pop));
    ppp.erp = inputs.erp.clone();
    ppp.satpcv = inputs.satpcv.clone();
    ppp.rcv_pcv = inputs.rcv_pcv.clone();
    ppp.rcv_antdel = inputs.rcv_antdel;
    ppp.bias_store = Some(inputs.biass.clone());
    ppp.staname = if pop.staname.is_empty() {
        inputs.rover_sta_name.clone().unwrap_or_default()
    } else {
        pop.staname.clone()
    };
    for b in &inputs.bia {
        let bm = -b.bias * mrtk_core::coord::CLIGHT / 1e9;
        if b.code1[0] == b'C' {
            ppp.osb_code.push((b.sat, b.code1, bm));
        } else if b.code1[0] == b'L' {
            ppp.osb_phase.push((b.sat, b.code1, bm));
        }
    }
    /* fidelity: pntpos precise-mode override — PPP seeds use IFLC ionosphere
    (nf>1) plus Saastamoinen tropopause regardless of engine options, with the
    engine error model and elevation mask. */
    let opt = SppOptions {
        elmin: pop.elmin,
        iono_brdc: !(pop.nf > 1),
        use_iflc: pop.nf > 1,
        trop_saas: true,
        err: pop.err,
        ign_chierr: pop.ign_chierr != 0,
        snrmask: mrtk_core::misc::SnrMask {
            ena: [pop.snrmask.ena[0] != 0, pop.snrmask.ena[1] != 0],
            mask: pop.snrmask.mask,
        },
        ..SppOptions::default()
    };
    let mut out = Vec::new();
    let mut first = true;
    let seed_override: Option<Vec<[f64; 4]>> = std::env::var("PPP_SEEDFILE").ok().and_then(|p| {
        std::fs::read_to_string(p).ok().map(|txt| {
            txt.lines()
                .filter_map(|l| {
                    let f: Vec<&str> = l.split_whitespace().collect();
                    if f.len() >= 5 {
                        Some([
                            f[2].parse().ok()?,
                            f[3].parse().ok()?,
                            f[4].parse().ok()?,
                            0.0,
                        ])
                    } else {
                        None
                    }
                })
                .collect()
        })
    });
    let mut epoch_idx = 0usize;
    /* fidelity: rtkinit zeroes sol.rr; unlike the single/RTK driver, the PPP
    seed does not preload the RINEX approximate position. */
    let mut warm_rr = [0.0; 3];
    for ep in epochs.values() {
        let time = ep[0].time;
        epoch_idx += 1;
        if let Some((inp, reader)) = l6e_state.as_mut() {
            update_qzssl6e(time, inp, reader, &mut nav_ssr);
        }
        if let Some(rtcm_input) = rtcm_state.as_mut() {
            update_rtcm(time, rtcm_input, &mut nav_ssr);
        }
        if let Some(has_input) = has_state.as_mut() {
            update_gal_has(time, has_input, &mut nav_ssr);
        }
        if has_pvs_input {
            while ipvs < inputs.sbs_msgs.len() {
                let msg = &inputs.sbs_msgs[ipvs];
                let msg_time = Gtime::gpst(msg.week, msg.tow as f64);
                if msg_time.timediff(&time) > 1e-3 {
                    break;
                }
                if msg.band == mrtk_nav::sbas::SBS_BAND_L5 {
                    mrtk_nav::sbas::sbsupdatepvs(msg, &mut nav_ssr);
                }
                ipvs += 1;
            }
        }
        let cands: Vec<_> = ep
            .iter()
            .filter(|o| o.sat >= 1 && (o.sat as usize) <= mrtk_ppp::ppp::MAXSAT)
            .copied()
            .collect();
        if cands.len() < 4 {
            continue;
        }
        let mut ppp_obs: Vec<&mrtk_io::rinex_obs::Obs> = Vec::new();
        let mut rs = Vec::new();
        let mut vels = Vec::new();
        let mut dts = Vec::new();
        let mut var_rs = Vec::new();
        for o in &cands {
            let idx = (o.sat - 1) as usize;
            let pos = mrtk_models::ssrpos::satposs_ssr(
                time,
                o.time,
                o.sat,
                &o.p,
                nav,
                &nav_ssr[idx],
                reference,
                None,
                Some(&pop.sigplan),
            );
            ppp_obs.push(*o);
            if !pos.ok {
                rs.push([0.0; 3]);
                vels.push([0.0; 3]);
                dts.push(0.0);
                var_rs.push(0.0);
            } else {
                rs.push([pos.rs[0], pos.rs[1], pos.rs[2]]);
                vels.push([pos.rs[3], pos.rs[4], pos.rs[5]]);
                dts.push(pos.dts[0]);
                var_rs.push(pos.var);
            }
        }
        /* fidelity: upstream seeds PPP through pntpos with opt.sateph
        (brdc+ssrapc) — satposs inside the seed consumes the same SSR-informed
        satellite positions/clock as the measurement chain. The private solver
        state is warm-started from the previous solution position with clock
        states reset, exactly as estpos initializes from sol->rr. */
        let mut spobs: Vec<SppObs> = Vec::new();
        let mut sd: Vec<SatData> = Vec::new();
        for (i, o) in ppp_obs.iter().enumerate() {
            if o.p[0] == 0.0 || rs[i] == [0.0; 3] {
                continue;
            }
            let Some((sys, _)) = satno2sysprn(o.sat) else {
                continue;
            };
            let second = post_spp_second_slot(o, sys, pop.ionoopt == 3, pop.correction, nav);
            spobs.push(SppObs {
                time: o.time,
                sat: o.sat,
                sys,
                p: o.p[0],
                code: unpack_obscode(o.code[0]),
                code2: unpack_obscode(o.code[second]),
                p2: o.p[second],
                snr: o.snr[0],
                snr2: o.snr[second],
                freq2_idx: second,
                l: o.l[0],
                d: o.d[0],
                lli: o.lli[0],
            });
            sd.push(SatData {
                rs: rs[i],
                rsv: [0.0; 3],
                dts: dts[i],
                ddts: 0.0,
                var: var_rs[i],
                ok: true,
            });
        }
        let dbg = std::env::var("POSTDBG").is_ok();
        let mut xseed = [
            warm_rr[0], warm_rr[1], warm_rr[2], 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        ];
        let pspp = pntpos_ext(&spobs, &sd, nav, &opt, &nav.ion_gps, &mut xseed);
        /* fidelity: estpos writes a converged state to sol before validation,
        so even a rejected SPP result is the next epoch's warm start. */
        let seed_warm = [xseed[0], xseed[1], xseed[2]];
        if dbg {
            eprintln!(
                "dbg: spp ext ok={} spobs={} ssr0upd={}",
                pspp.is_some(),
                spobs.len(),
                nav_ssr[0].update
            );
        }
        let (rr0, dtr) = match pspp {
            Some(s) => {
                /* fidelity: pntpos clears and rewrites ssat vs/azel before the
                positioning engine continues. Isolation evidence: with the
                correct IFLC seed options this handoff is conservation-neutral
                on the MADOCA twin; dropping it cost nothing either way, but
                upstream semantics include it. */
                for ss in &mut ppp.ssat {
                    ss.vs = false;
                    ss.azel = [0.0; 2];
                    ss.azel_el = 0.0;
                }
                for (row, o) in spobs.iter().enumerate() {
                    if !(1..=mrtk_ppp::ppp::MAXSAT as i32).contains(&o.sat) {
                        continue;
                    }
                    let ss = &mut ppp.ssat[(o.sat - 1) as usize];
                    let azel = s.azels.get(row).copied().unwrap_or([0.0; 2]);
                    ss.azel = azel;
                    ss.azel_el = azel[1];
                    ss.vs = s.vsat.get(row).copied().unwrap_or(false);
                }
                warm_rr = s.rr;
                (s.rr, s.xclk)
            }
            None => {
                warm_rr = seed_warm;
                continue;
            }
        };
        // experiment: PPP_SEEDFILE — see procpos_ppp for provenance
        let (rr0, dtr) = if let Some(seeds) = seed_override.as_ref() {
            if epoch_idx < seeds.len() {
                let sv = seeds[epoch_idx];
                ([sv[0], sv[1], sv[2]], dtr)
            } else {
                (rr0, dtr)
            }
        } else {
            (rr0, dtr)
        };
        for g in &nav.geph {
            if g.sat > 0 && (g.sat as usize) <= mrtk_ppp::ppp::MAXSAT {
                ppp.glo_fcn[(g.sat - 1) as usize] = g.frq + 8;
            }
        }
        if first {
            ppp.tt = 0.0;
            first = false;
        }
        if std::env::var("POSTDBG").is_ok() {
            let npos = rs.iter().filter(|r| **r != [0.0; 3]).count();
            eprintln!("dbg: epoch npos={}/{}", npos, rs.len());
        }
        if let Some((rr, q)) = ppp_epoch(
            &mut ppp,
            time,
            &ppp_obs,
            &rs,
            &vels,
            &dts,
            &var_rs,
            &[rr0[0], rr0[1], rr0[2]],
            &dtr,
            None,
            Some(&nav_ssr),
        ) {
            /* fidelity: rtk->sol is shared across the SPP seed and the PPP
            result. Once PPP succeeds, its filtered position—not the seed
            position—is the next epoch's estpos warm start. */
            warm_rr = rr;
            let (qr, stat, ns, age, ratio) = ppp_output_meta(&ppp, &ppp_obs, q);
            if let Some(st) = statout.as_deref_mut() {
                st.write_ppp(&ppp, stat, [rr[0], rr[1], rr[2], 0.0, 0.0, 0.0], pop);
            }
            out.push(Sol {
                // fidelity: ppppos preserves the receiver-clock-corrected sol.time
                // written by the SPP seed rather than replacing it with raw obs time.
                time: ppp.sol_time,
                rr: [rr[0], rr[1], rr[2], 0.0, 0.0, 0.0],
                qr,
                qv: [0.0; 6],
                stat,
                ns,
                age,
                ratio,
                refid: 0,
            });
        }
    }
    out
}

fn read_erp_file(fopt: &FilOpt, rov: &str, base: &str) -> Option<mrtk_io::erp::Erp> {
    if fopt.eop.is_empty() {
        return None;
    }
    let path = reppath(&fopt.eop, rov, base);
    mrtk_io::erp::readerp(Path::new(&path)).ok()
}

fn select_static_single(sols: &[Sol]) -> Option<Sol> {
    // fidelity: procpos solstatic selection. Equal-priority solutions replace
    // the previous best; the output timestamp is the first solution timestamp.
    if sols.is_empty() {
        return None;
    }
    let pri = [6, 1, 2, 3, 4, 5, 1, 6];
    let mut best = sols[0];
    let mut first_time = best.time;
    for sol in &sols[1..] {
        let bs = best.stat.clamp(0, 7) as usize;
        let ss = sol.stat.clamp(0, 7) as usize;
        if pri[ss] <= pri[bs] {
            best = *sol;
        }
        if sol.time.timediff(&first_time) < 0.0 {
            first_time = sol.time;
        }
    }
    best.time = first_time;
    Some(best)
}

fn warn_snrmask_no_cn0(obs: &[mrtk_io::rinex_obs::Obs], popt: &PrcOpt) {
    // fidelity: warn_snrmask_no_cn0 — once per postpos call, per receiver, when
    // the mask is enabled but the receiver's observations carry no C/N0 anywhere.
    let mut has_obs = [false; 2];
    let mut has_snr = [false; 2];
    for o in obs.iter() {
        let r = o.rcv as usize;
        if !(1..=2).contains(&r) {
            continue;
        }
        has_obs[r - 1] = true;
        if o.snr.iter().any(|&v| v > 0.0) {
            has_snr[r - 1] = true;
        }
    }
    for r in 0..2 {
        if popt.snrmask.ena[r] != 0 && has_obs[r] && !has_snr[r] {
            eprintln!(
                "warning : SNR mask is enabled for the {} but its observations have no C/N0 (S), so the mask is not applied",
                if r == 0 { "rover" } else { "base" }
            );
        }
    }
}

/// fidelity: postpos with the legacy Rust default solution options.
/// Upstream exposes solopt_t in the same call; Rust keeps the original
/// convenience signature and provides postpos_with_solopt for option-dependent
/// output semantics.
#[allow(clippy::too_many_arguments)]
pub fn postpos(
    ts: Gtime,
    te: Gtime,
    ti: f64,
    tu: f64,
    popt: &PrcOpt,
    fopt: &FilOpt,
    infile: &[&str],
    outfile: &str,
    rov: &str,
    base: &str,
) -> i32 {
    postpos_with_solopt(
        ts,
        te,
        ti,
        tu,
        popt,
        &SolOpt::default(),
        fopt,
        infile,
        outfile,
        rov,
        base,
    )
}

/// Rover/base keyword session ids. fidelity: upstream execses_r/execses_b split
/// only literal spaces, skip empty tokens, and run one plain session when the
/// corresponding keyword is absent from the input paths.
fn keyword_session_keys<'a>(infile: &[&str], keyword: &str, ids: &'a str) -> Vec<&'a str> {
    if infile.iter().any(|path| path.contains(keyword)) {
        ids.split(' ').filter(|id| !id.is_empty()).collect()
    } else {
        vec![""]
    }
}

/// fidelity: postpos — returns 0 on success, <0 on error. This is the full
/// Rust equivalent of the upstream signature, with solopt_t explicit.
#[allow(clippy::too_many_arguments)]
pub fn postpos_with_solopt(
    ts: Gtime,
    te: Gtime,
    ti: f64,
    tu: f64,
    popt: &PrcOpt,
    sopt: &SolOpt,
    fopt: &FilOpt,
    infile: &[&str],
    outfile: &str,
    rov: &str,
    base: &str,
) -> i32 {
    /* fidelity: postpos set_bdsopt — BeiDou generation, BDS-3 IGSO and GEO
    membership are configured per run. Invalid lists reset that table to
    upstream defaults as upstream warns and continues. */
    mrtk_opt::bdsopt::set_bdsopt(popt, true);
    /* fidelity: resolve_correction CORR_AUTO inference — postpos rewrites the
    correction source before any processing, exactly as upstream */
    let mut popt_owned;
    let popt = if popt.correction == -1 {
        popt_owned = popt.clone();
        popt_owned.correction = if popt_owned.mode == 9 || popt_owned.mode == 12 {
            6 // CORR_QZS_CLAS
        } else if (6..=8).contains(&popt_owned.mode) {
            if popt_owned.sateph == 1 {
                1 // CORR_IGS
            } else {
                3 // CORR_QZS_MADOCA
            }
        } else {
            0 // CORR_NONE
        };
        &popt_owned
    } else {
        popt
    };
    // validate nf — fidelity: reject outside 1..NFREQ before any processing
    // (upstream build NFREQ=5; utest_nf_reject probes 0/-1/NFREQ+1)
    if !(1..=5).contains(&popt.nf) {
        return -1;
    }
    // tu-unit period loop — fidelity: gpst-week-aligned unit splitting; a unit with
    // no overlapping data is an error for the whole call (upstream test semantics)
    let (week, sow) = ts.time2gpst();
    let mut tunit = if tu == 0.0 || tu > 86400.0 * MAXPRCDAYS {
        86400.0 * MAXPRCDAYS
    } else {
        tu
    };
    if tunit > 86400.0 {
        tunit = 86400.0;
    }
    let unbounded = ts.sec == 0 || te.sec == 0;
    let tss = tunit * (sow / tunit).floor();
    // fidelity: upstream loops unit starts while tts <= te rather than
    // precomputing ceil(span/tu). If te is exactly on a unit boundary, that
    // final start is still processed (and normally becomes an empty-unit error).
    let nunit = if tu > 0.0 && !unbounded {
        let mut n = 0i32;
        loop {
            let start = mrtk_core::time::Gtime::gpst(week, tss + n as f64 * tu);
            if start.timediff(&te) > 0.0 {
                break;
            }
            n += 1;
        }
        n.max(1)
    } else {
        1
    };
    let (first_input_time, _) = if tu > 0.0 {
        let start = mrtk_core::time::Gtime::gpst(week, tss);
        let end = start.timeadd(tu - INPUT_DTTOL);
        (
            if start.timediff(&ts) < 0.0 { ts } else { start },
            if end.timediff(&te) > 0.0 { te } else { end },
        )
    } else {
        (ts, te)
    };
    // fidelity: first-epoch solver seed from the rover rinex approx position
    let mut seed = None;
    for f in infile {
        let p = reppath_time(f, first_input_time, rov, base).0;
        let pp = Path::new(&p);
        if pp.exists() && matches!(detect_rinex(pp), RnxKind::Obs) {
            seed = read_approx_pos(pp);
            break;
        }
    }
    let mut any_err = false;
    let static_single_mode = sopt.solstatic != 0 && (popt.mode == 3 || popt.mode == 7);
    // fidelity: upstream re-expands the output path at every unit start and
    // carries outhead's one-shot flag across units. fopen("ab") semantics mean
    // later no-keyword units append epochs without rewriting the header.
    let mut output_header_flag = true;
    let mut snr_warned = false;
    let mut unit_outputs: Vec<(String, bool, String, Vec<Sol>, [f64; 3])> = Vec::new();
    for i in 0..nunit.max(1) {
        let unit_start = if tu > 0.0 {
            mrtk_core::time::Gtime::gpst(week, tss + i as f64 * tu)
        } else {
            ts
        };
        let unit_end = if tu > 0.0 {
            unit_start.timeadd(tu - INPUT_DTTOL)
        } else {
            te
        };
        // clip to requested span
        let us = if unit_start.timediff(&ts) < 0.0 {
            ts
        } else {
            unit_start
        };
        let ue = if unit_end.timediff(&te) > 0.0 {
            te
        } else {
            unit_end
        };
        if !unbounded && ue.timediff(&us) < 0.0 {
            continue;
        }
        // fidelity: postpos determines the multi-unit header flag before rover/base
        // keyword substitution; a `%r`/`%b`-only output therefore still counts as a
        // repeated output path across time units.
        let (_, unit_out_rep) = reppath_time(outfile, us, "", "");
        if unit_out_rep == 0 && i > 0 {
            output_header_flag = false;
        }
        let write_unit_header = output_header_flag;
        let rover_keys = keyword_session_keys(infile, "%r", rov);
        let base_keys = keyword_session_keys(infile, "%b", base);
        for base_key in base_keys.iter().copied() {
            for rover_key in rover_keys.iter().copied() {
                let input_time = us;
                let (unit_out_path, _) = reppath_time(outfile, us, rover_key, base_key);
                let Some(inputs) = read_inputs_span(
                    infile,
                    us,
                    ue,
                    rover_key,
                    base_key,
                    &popt.rnxopt,
                    &popt.sigplan,
                    popt.mode == 9
                        || (10..=11).contains(&popt.mode)
                        || popt.pppopt.contains("-clas"),
                )
                .map(|inp| prepare_inputs(inp, input_time, rover_key, base_key, popt, fopt)) else {
                    any_err = true;
                    continue;
                };
                // fidelity: readobsnav applies ts/te/ti while reading. A unit whose
                // files exist but contribute no in-window observations fails that unit
                // before outhead, while later units still execute and append output.
                if !inputs.obs.iter().any(|o| screent_input(o.time, us, ue, ti)) {
                    any_err = true;
                    continue;
                }
                if !snr_warned {
                    warn_snrmask_no_cn0(&inputs.obs, popt);
                    snr_warned = true;
                }
                let obs = &inputs.obs;
                let nav = &inputs.nav;
                if std::env::var("POSTDBG").is_ok() {
                    eprintln!(
                        "dbg: mode={} l6e={:?} nobs={}",
                        popt.mode,
                        inputs.l6e_file.is_some(),
                        inputs.obs.len()
                    );
                }
                let unit_base_pos = if popt.mode != 0 && !(6..=8).contains(&popt.mode) {
                    /* fidelity: antpos failure is fatal only for the upstream fixed-base
                    modes (dgps/kinematic/static and VRS). Moving-base and PMODE_FIXED do
                    not invoke base antpos upstream; they retain the legacy zero fallback
                    here until their engine-level semantics are oracle-covered. */
                    let validate_base = (1..=3).contains(&popt.mode) || popt.mode == 12;
                    match select_base_pos(
                        &inputs, infile, input_time, ue, ti, rover_key, base_key, seed, popt, fopt,
                    ) {
                        Ok(pos) => Some(pos),
                        Err(msg) if validate_base => {
                            eprintln!("{msg}");
                            any_err = true;
                            continue;
                        }
                        Err(_) => Some([0.0; 3]),
                    }
                } else {
                    None
                };
                let mut rtk_popt = popt.clone();
                if popt.mode == 5 {
                    rtk_popt.ru = select_rover_pos(
                        &inputs, infile, input_time, ue, ti, rover_key, base_key, popt, fopt,
                    );
                }
                /* fidelity: execses opens outfile.stat before processing the unit.
                PPP and conventional RTK engines write their supported state records;
                SPP status output remains a separate surface gap. */
                let mut statout = PostStatWriter::open(&unit_out_path, sopt.sstat);
                /* fidelity: PMODE_PPP_KINEMA/STATIC/FIXED are 6/7/8 — fixed(5) is an
                RTK mode and must not enter the PPP driver chain */
                let sols = if (6..=8).contains(&popt.mode) {
                    if inputs.l6e_file.is_some()
                        || inputs.rtcm_file.is_some()
                        || inputs.has_file.is_some()
                        || (popt.correction == mrtk_ppp::ssr_meas::CORR_SOUTHPAN_PVS
                            && !inputs.sbs_msgs.is_empty())
                    {
                        procpos_ppp_ssr(&inputs, us, ue, ti, popt, statout.as_mut())
                    } else if popt.soltype == 2 {
                        // fidelity: execses combined — independent forward/backward
                        // filters, then combres covariance smoothing in time order.
                        let mut fopt = popt.clone();
                        fopt.soltype = 0;
                        let mut bopt = popt.clone();
                        bopt.soltype = 1;
                        let forward = procpos_ppp(&inputs, us, ue, ti, &fopt, statout.as_mut());
                        let backward = procpos_ppp(&inputs, us, ue, ti, &bopt, statout.as_mut());
                        combine_forward_backward(&forward, &backward, popt.mode)
                    } else {
                        procpos_ppp(&inputs, us, ue, ti, popt, statout.as_mut())
                    }
                } else if (10..=11).contains(&popt.mode) {
                    crate::ppprtkpost::procpos_ssr2osr(
                        &inputs,
                        us,
                        ue,
                        ti,
                        popt,
                        fopt,
                        statout.as_mut(),
                    )
                } else if popt.mode == 9 {
                    crate::ppprtkpost::procpos_ppprtk(
                        &inputs,
                        us,
                        ue,
                        ti,
                        popt,
                        fopt,
                        statout.as_mut(),
                    )
                } else if popt.mode == 0 {
                    procpos_single(
                        obs,
                        nav,
                        us,
                        ue,
                        popt.navsys as u32,
                        seed,
                        popt,
                        ti,
                        true,
                        statout.as_mut(),
                    )
                } else {
                    let bpos = unit_base_pos.unwrap_or_default();
                    if popt.soltype == 2 {
                        let mut fopt = rtk_popt.clone();
                        fopt.soltype = 0;
                        let mut bopt = rtk_popt.clone();
                        bopt.soltype = 1;
                        let forward = procpos_rtk(
                            obs,
                            nav,
                            us,
                            ue,
                            popt.navsys as u32,
                            bpos,
                            &fopt,
                            ti,
                            statout.as_mut(),
                            inputs.rcv_pcv.as_ref(),
                        );
                        let backward = procpos_rtk(
                            obs,
                            nav,
                            us,
                            ue,
                            popt.navsys as u32,
                            bpos,
                            &bopt,
                            ti,
                            statout.as_mut(),
                            inputs.rcv_pcv.as_ref(),
                        );
                        combine_forward_backward(&forward, &backward, popt.mode)
                    } else {
                        procpos_rtk(
                            obs,
                            nav,
                            us,
                            ue,
                            popt.navsys as u32,
                            bpos,
                            &rtk_popt,
                            ti,
                            statout.as_mut(),
                            inputs.rcv_pcv.as_ref(),
                        )
                    }
                };
                // fidelity: upstream rereads/reprocesses each tu unit as its own
                // session, so solstatic aggregation is per unit rather than across the
                // merged multi-unit solution stream.
                let unit_out_sols: Vec<Sol> = if static_single_mode {
                    select_static_single(&sols).into_iter().collect()
                } else {
                    sols
                };
                let unit_ref_pos = if (1..=5).contains(&popt.mode) && popt.mode != 4 {
                    unit_base_pos
                } else {
                    None
                };
                let unit_header_obs: Vec<mrtk_io::rinex_obs::Obs> = if unbounded {
                    inputs.obs.clone()
                } else {
                    inputs
                        .obs
                        .iter()
                        .filter(|o| screent_input(o.time, us, ue, ti))
                        .copied()
                        .collect()
                };
                let mut unit_header = String::new();
                if write_unit_header {
                    let unit_infile: Vec<&str> =
                        inputs.input_files.iter().map(String::as_str).collect();
                    unit_header = postheader(&unit_infile, &unit_header_obs, unit_ref_pos, sopt);
                    unit_header.push_str(&outsolheads(sopt));
                }
                unit_outputs.push((
                    unit_out_path,
                    write_unit_header,
                    unit_header,
                    unit_out_sols,
                    unit_base_pos.unwrap_or_default(),
                ));
            }
        }
    }
    // write per-unit solution files in processing order — fidelity: outhead
    // fopen("wb") writes/overwrites a unit header, then procpos openfile
    // fopen("ab") appends that unit's epochs. Units without input data never
    // reach this stage; units with input but no epochs still create/append the
    // output file even when it remains empty.
    for (path, write_header, header, sols, rb) in unit_outputs {
        let mut body = String::new();
        for sol in &sols {
            body.push_str(&outsols_rb(sol, &rb, sopt));
        }
        if path.is_empty() {
            /* fidelity: upstream openfile returns stdout for an empty outfile.
            Since stdout cannot be truncated, the header is emitted whenever the
            upstream one-shot outhead flag is set rather than by overwriting. */
            let mut stdout = std::io::stdout().lock();
            let wrote = (!write_header
                || std::io::Write::write_all(&mut stdout, header.as_bytes()).is_ok())
                && std::io::Write::write_all(&mut stdout, body.as_bytes()).is_ok();
            if !wrote {
                return -1;
            }
            continue;
        }
        if write_header {
            // fidelity: outhead calls upstream createdir before fopen(...,"wb"),
            // recursively creating output parents; append-only openfile does not.
            if let Some(parent) = Path::new(&path).parent() {
                if !parent.as_os_str().is_empty() && std::fs::create_dir_all(parent).is_err() {
                    return -1;
                }
            }
            if std::fs::write(&path, header).is_err() {
                return -1;
            }
        }
        let appended = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut f| std::io::Write::write_all(&mut f, body.as_bytes()));
        if appended.is_err() {
            return -1;
        }
    }
    /* fidelity: sesstat — an input/read failure in any session is retained
    even when other sessions succeed. Empty positioning output by itself is not
    a failure once readobsnav accepted the session inputs. */
    if any_err {
        return -1;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ppp_output_meta_matches_update_stat_surface() {
        let mut ppp = mrtk_ppp::ppp::Ppp::new(Default::default());
        ppp.prev_qr = [0.1, 0.2, 0.3, 0.01, 0.02, 0.03];
        ppp.age = 2.0;
        ppp.ratio = 3.5;
        let time = Gtime::default();
        let owned: Vec<mrtk_io::rinex_obs::Obs> = (1..=5)
            .map(|sat| mrtk_io::rinex_obs::Obs {
                time,
                sat,
                ..Default::default()
            })
            .collect();
        for o in &owned[..4] {
            ppp.ssat[(o.sat - 1) as usize].vsat[0] = 1;
        }
        // slot-2-only validity does not count in upstream sol.ns.
        ppp.ssat[4].vsat[1] = 1;
        let obs: Vec<&mrtk_io::rinex_obs::Obs> = owned.iter().collect();
        let (qr, stat, ns, age, ratio) = ppp_output_meta(&ppp, &obs, 1);
        assert_eq!(qr, ppp.prev_qr);
        assert_eq!((stat, ns, age, ratio), (1, 4, 2.0, 3.5));
        ppp.ssat[0].vsat[0] = 0;
        let (_, stat, ns, _, _) = ppp_output_meta(&ppp, &obs, 1);
        assert_eq!((stat, ns), (0, 3), "ns<MIN_NSAT_SOL becomes SOLQ_NONE");
    }

    #[test]
    fn read_inputs_requires_navigation_like_upstream_readobsnav() {
        let obs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-io/tests/data/07590920.05o");
        assert!(read_inputs_at(
            &[obs.to_str().unwrap()],
            Gtime::default(),
            "",
            "",
            &Default::default()
        )
        .is_none());
    }

    fn write_synthetic_l6(path: &Path, msgid: u8, frame_offset: usize) {
        let mut data = vec![0u8; frame_offset + mrtk_rcv::l6route::L6_FRAME_LEN];
        let frame = &mut data[frame_offset..frame_offset + mrtk_rcv::l6route::L6_FRAME_LEN];
        frame[0..4].copy_from_slice(&mrtk_rcv::l6route::L6_PREAMBLE.to_be_bytes());
        frame[4] = 193;
        frame[5] = msgid;
        std::fs::write(path, data).unwrap();
    }

    #[test]
    fn l6_file_type_and_service_scan_match_upstream_boundaries() {
        assert_eq!(l6_file_type("A.L6"), L6FileType::L6);
        assert_eq!(l6_file_type("a.l6d"), L6FileType::L6d);
        assert_eq!(l6_file_type("a.l6e"), L6FileType::L6e);
        assert_eq!(l6_file_type("a.l6x"), L6FileType::None);

        let dir = std::env::temp_dir().join(format!("mrtk_post_l6scan_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("split.l6d");
        // CLAS vid=5. The frame starts six bytes before the first 64KiB chunk
        // boundary, exercising the upstream 249-byte carry semantics.
        write_synthetic_l6(&path, 5 << 5, 65536 - 6);
        assert_eq!(l6_file_service(&path), mrtk_rcv::l6route::L6_SVC_CLAS);
        let iono = dir.join("iono.l6d");
        // MADOCA vid=2 plus csid=1 is the ionospheric service.
        write_synthetic_l6(&iono, (2 << 5) | 4, 0);
        assert_eq!(
            l6_file_service(&iono),
            mrtk_rcv::l6route::L6_SVC_MADOCA_IONO
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn l6_input_classification_follows_upstream_clas_mode_dispatch() {
        let dir = std::env::temp_dir().join(format!("mrtk_post_l6inputs_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let clas_l6 = dir.join("2025157U_ch1.l6");
        let clas_l6d = dir.join("clas.l6d");
        let iono_l6d = dir.join("iono.l6d");
        let named_iono = dir.join("x.200.l6");
        write_synthetic_l6(&clas_l6, 5 << 5, 0);
        write_synthetic_l6(&clas_l6d, 5 << 5, 0);
        write_synthetic_l6(&iono_l6d, (2 << 5) | 4, 0);
        write_synthetic_l6(&named_iono, 5 << 5, 0);
        let srcdir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-io/tests/data");
        let obs = srcdir.join("07590920.05o");
        let nav = srcdir.join("07590920.05n");
        let files = [
            obs.to_str().unwrap(),
            nav.to_str().unwrap(),
            clas_l6.to_str().unwrap(),
            clas_l6d.to_str().unwrap(),
            iono_l6d.to_str().unwrap(),
            named_iono.to_str().unwrap(),
        ];
        let inputs = read_inputs_span(
            &files,
            Gtime::default(),
            Gtime::default(),
            "",
            "",
            &Default::default(),
            &mrtk_io::sigplan::SigPlan::default_layout(),
            true,
        )
        .unwrap();
        assert_eq!(
            inputs.clas_files,
            vec![
                clas_l6.to_string_lossy().into_owned(),
                clas_l6d.to_string_lossy().into_owned()
            ]
        );
        assert_eq!(
            inputs.l6d_files,
            vec![
                iono_l6d.to_string_lossy().into_owned(),
                named_iono.to_string_lossy().into_owned()
            ]
        );
        assert!(inputs.l6e_file.is_none());

        let inputs = read_inputs_span(
            &files,
            Gtime::default(),
            Gtime::default(),
            "",
            "",
            &Default::default(),
            &mrtk_io::sigplan::SigPlan::default_layout(),
            false,
        )
        .unwrap();
        assert_eq!(
            inputs.l6e_file,
            Some(clas_l6.to_string_lossy().into_owned())
        );
        assert!(inputs.clas_files.is_empty());
        assert_eq!(inputs.l6d_files.len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn write_l6seq_frame_file(path: &Path, ptn: u8, tows: &[u64]) {
        fn setbitu(buff: &mut [u8], pos: usize, len: usize, data: u64) {
            for i in pos..pos + len {
                let bit = (data >> (pos + len - 1 - i)) & 1;
                let byte = i / 8;
                let bpos = 7 - (i % 8);
                buff[byte] = (buff[byte] & !(1u8 << bpos)) | ((bit as u8) << bpos);
            }
        }
        let mut out = Vec::new();
        for &tow in tows {
            for k in 0..5 {
                let mut f = [0u8; mrtk_rcv::l6route::L6_FRAME_LEN];
                f[0..4].copy_from_slice(&mrtk_rcv::l6route::L6_PREAMBLE.to_be_bytes());
                f[4] = 199;
                f[5] = (5 << 5) | ((ptn + 2) << 3) | (ptn << 1) | u8::from(k == 0);
                if k == 0 {
                    setbitu(&mut f, 49, 12, 4073);
                    setbitu(&mut f, 61, 4, 1);
                    setbitu(&mut f, 65, 20, tow);
                }
                out.extend_from_slice(&f);
            }
        }
        std::fs::write(path, out).unwrap();
    }

    #[test]
    fn clas_file_assignment_follows_upstream_legacy_and_sequence_rules() {
        let dir = std::env::temp_dir().join(format!("mrtk_post_l6seqplan_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.l6");
        let b = dir.join("b.l6");
        let c = dir.join("c.l6");
        write_l6seq_frame_file(&a, 0, &[0, 30]);
        write_l6seq_frame_file(&b, 0, &[60, 90]);
        write_l6seq_frame_file(&c, 1, &[0, 30]);
        let a = a.to_string_lossy().into_owned();
        let b = b.to_string_lossy().into_owned();
        let c = c.to_string_lossy().into_owned();

        // Same transmit pattern forces sequence mode even with l6mrg on.
        let plan = set_clas_files(&[a.clone(), b.clone()], true);
        assert!(plan.seq_on);
        assert_eq!(plan.files[0], a);
        assert!(plan.files[1].is_empty());
        assert_eq!(plan.seqs[0].seg.len(), 2);
        assert!(plan.seqs[1].seg.is_empty());

        // Two distinct patterns with l6mrg on remain upstream's legacy
        // file-per-channel lane.
        let plan = set_clas_files(&[a.clone(), c.clone()], true);
        assert!(!plan.seq_on);
        assert_eq!(plan.files, [a.clone(), c.clone()]);

        // l6mrg off groups every file into one sequence channel.
        let plan = set_clas_files(&[a.clone(), c], false);
        assert!(plan.seq_on);
        assert!(!plan.files[0].is_empty());
        assert!(plan.files[1].is_empty());

        // Any time-keyword path disables content scanning upstream.
        let plan = set_clas_files(&[a, "%hha.l6".to_string()], false);
        assert!(!plan.seq_on);
        assert_eq!(plan.files[1], "%hha.l6");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn screent_input_matches_upstream_independent_bounds_tolerance_and_interval() {
        let ts = Gtime::gpst(2000, 1000.0);
        let te = Gtime::gpst(2000, 2000.0);
        let zero = Gtime::default();
        assert!(
            !screent_input(Gtime::gpst(2000, 999.0), ts, zero, 0.0),
            "ts-only lower bound"
        );
        assert!(screent_input(Gtime::gpst(2000, 1500.0), ts, zero, 0.0));
        assert!(
            screent_input(Gtime::gpst(2000, 2000.0), zero, te, 0.0),
            "upstream DTTOL admits exact te"
        );
        assert!(screent_input(Gtime::gpst(2000, 1999.0), zero, te, 0.0));
        assert!(screent_input(Gtime::gpst(2000, 2000.024), zero, te, 0.0));
        assert!(!screent_input(Gtime::gpst(2000, 2000.026), zero, te, 0.0));
        assert!(
            screent_input(Gtime::gpst(2000, 999.976), ts, te, 0.0),
            "DTTOL lower edge"
        );
        assert!(!screent_input(Gtime::gpst(2000, 999.974), ts, te, 0.0));
        assert!(
            screent_input(Gtime::gpst(2000, 1999.996), ts, te, 0.0),
            "DTTOL upper edge"
        );
        assert!(
            screent_input(Gtime::gpst(2000, 1020.0), zero, zero, 30.0),
            "absolute GPS interval grid"
        );
        assert!(
            screent_input(Gtime::gpst(2000, 1050.0), zero, zero, 30.0),
            "interval grid multiple"
        );
        assert!(
            !screent_input(Gtime::gpst(2000, 1015.0), zero, zero, 30.0),
            "off-grid interval"
        );
    }

    #[test]
    fn screent_input_selects_upstream_epoch_count_for_real_rinex() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/rinex3/07590920.05o");
        let obs = mrtk_io::rinex2_obs::read_rinex2_obs(&path).unwrap();
        let mut epochs: Vec<Gtime> = Vec::new();
        for o in &obs {
            if epochs
                .last()
                .is_none_or(|last| last.timediff(&o.time).abs() > 0.001)
            {
                epochs.push(o.time);
            }
        }
        let zero = Gtime::default();
        let all = epochs
            .iter()
            .filter(|t| screent_input(**t, zero, zero, 0.0))
            .count();
        let minute = epochs
            .iter()
            .filter(|t| screent_input(**t, zero, zero, 60.0))
            .count();
        assert_eq!(all, 120);
        assert_eq!(
            minute, 60,
            "upstream C postpos oracle: ti=60 reads 60 of 120 epochs"
        );
    }

    #[test]
    fn input_navsys_filter_uses_upstream_canonical_system_bits() {
        use mrtk_io::sigplan::{SYS_CMP, SYS_GLO, SYS_IRN};
        assert!(
            input_navsys_allows(NavSys::Glo, 33, SYS_GLO),
            "GLONASS is 0x04"
        );
        assert!(
            input_navsys_allows(NavSys::Irn, 169, SYS_IRN),
            "NavIC is 0x40"
        );
        assert!(
            input_navsys_allows(NavSys::Sbs, 183, mrtk_io::sigplan::SYS_SBS),
            "upstream filtering admits SBAS; missing seph support is a later ephemeris gap"
        );
        assert!(
            input_navsys_allows(NavSys::Cmp, 106, SYS_CMP),
            "upstream default BDS generation table treats C01-C18 as BDS-3"
        );
        assert!(
            input_navsys_allows(NavSys::Cmp, 125, SYS_CMP),
            "BDS-3 remains SYS_CMP"
        );
    }

    #[test]
    fn rinex_obs_input_wildcard_shares_receiver_like_b9bf() {
        // upstream oracle: readrnxt wildcard over two copies first returns
        // n=1896, all rcv=1; readobsnav sortobs then removes exact duplicates.
        let dir = std::env::temp_dir().join(format!("mrtk_post_rnxwild_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-io/tests/data/07590920.05o");
        std::fs::copy(&src, dir.join("a.obs")).unwrap();
        std::fs::copy(&src, dir.join("b.obs")).unwrap();
        let navdir = dir.join("nav");
        std::fs::create_dir_all(&navdir).unwrap();
        let navsrc =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-io/tests/data/07590920.05n");
        std::fs::copy(&navsrc, navdir.join("a.nav")).unwrap();
        std::fs::copy(&navsrc, navdir.join("b.nav")).unwrap();
        let pattern = format!("{}/*.obs", dir.display());
        let nav_pattern = format!("{}/*.nav", navdir.display());
        let inputs = read_inputs_at(
            &[&pattern, &nav_pattern],
            Gtime::default(),
            "",
            "",
            &Default::default(),
        )
        .unwrap();
        assert_eq!(
            inputs.obs.len(),
            948,
            "sortobs after two expanded obs copies upstream"
        );
        assert!(inputs.obs.iter().all(|o| o.rcv == 1));
        assert_eq!(
            inputs.nav.eph.len(),
            162,
            "uniqnav after two expanded nav copies upstream"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rinex_station_header_reads_fixed_width_antenna_type_and_enu_delta() {
        let dir = std::env::temp_dir().join(format!("mrtk_post_sta_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rover.obs");
        let type_line = format!(
            "{:<20}{:<20}{:<20}{}",
            "", "TRM159900.00    GSI6", "", "ANT # / TYPE"
        );
        let delta_line = format!(
            "{:14.4}{:14.4}{:14.4}{:<18}{}",
            0.0100, 0.0200, 0.0300, "", "ANTENNA: DELTA H/E/N"
        );
        std::fs::write(
            &path,
            format!(
                "{}\n{}\n{}\n",
                type_line,
                delta_line,
                " ".repeat(60) + "END OF HEADER"
            ),
        )
        .unwrap();
        let sta = read_rinex_station_header(&path);
        assert_eq!(sta.antdes.as_deref(), Some("TRM159900.00    GSI6"));
        assert_eq!(sta.del, Some([0.02, 0.03, 0.01]));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn wildcard_receiver_antenna_uses_rinex_station_header_like_b9bf() {
        let mut popt = PrcOpt::default();
        popt.anttype[0] = "*".to_string();
        popt.antdel[0] = [9.0, 9.0, 9.0];
        let (anttype, antdel) = resolve_receiver_antenna(
            &popt,
            Some("TRM159900.00    GSI6"),
            Some([0.001, 0.002, 0.003]),
        );
        assert_eq!(anttype, "TRM159900.00    GSI6");
        assert_eq!(antdel, [0.001, 0.002, 0.003]);
    }

    #[test]
    fn explicit_receiver_antenna_ignores_rinex_station_header_like_b9bf() {
        let mut popt = PrcOpt::default();
        popt.anttype[0] = "EXPLICIT".to_string();
        popt.antdel[0] = [0.1, 0.2, 0.3];
        let (anttype, antdel) = resolve_receiver_antenna(
            &popt,
            Some("TRM159900.00    GSI6"),
            Some([0.001, 0.002, 0.003]),
        );
        assert_eq!(anttype, "EXPLICIT");
        assert_eq!(antdel, [0.1, 0.2, 0.3]);
    }

    fn empty_inputs() -> Inputs {
        Inputs {
            obs: Vec::new(),
            nav: mrtk_nav::eph::Nav::default(),
            sp3: Vec::new(),
            clk: Vec::new(),
            bia: Vec::new(),
            biass: mrtk_io::bias_sinex::Biass::new(),
            rover_sta_name: None,
            bia_input: false,
            l6e_file: None,
            rtcm_file: None,
            has_file: None,
            sbs_msgs: Vec::new(),
            clas_files: Vec::new(),
            l6d_files: Vec::new(),
            clas_plan: ClasInputPlan::default(),
            erp: None,
            satpcv: Vec::new(),
            rcv_pcv: None,
            rover_sta_antdes: None,
            rover_sta_del: None,
            rcv_antdel: [0.0; 3],
            input_files: Vec::new(),
        }
    }

    #[test]
    fn file_biafile_loads_when_no_input_bia_like_b9bf() {
        let dir = std::env::temp_dir().join(format!("mrtk_post_biaopt_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.bia");
        std::fs::write(
            &path,
            " OSB  G080 G01           C1C       2026:121:00000 2026:122:00000 ns                 -6.1626      0.0
",
        )
        .unwrap();
        let mut inp = empty_inputs();
        let fopt = FilOpt {
            bia: path.to_string_lossy().into_owned(),
            ..Default::default()
        };
        apply_bias_file_option(&mut inp, &fopt, "", "");
        assert_eq!(inp.bia.len(), 1);
        assert!((inp.bia[0].bias - -6.1626).abs() < 1e-12);

        let mut inp = empty_inputs();
        inp.bia_input = true;
        apply_bias_file_option(&mut inp, &fopt, "", "");
        assert!(inp.bia.is_empty(), "input .bia takes precedence upstream");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rnxopt_signal_priority_reaches_rinex_obs_reader_like_b9bf() {
        // upstream oracle for the same synthetic bytes: default slot0 is
        // code 1C/P=21000000/L=110000000; -GL1W makes slot0 code 1W/P=22000000/L=120000000.
        fn hdr(body: &str, label: &str) -> String {
            format!(
                "{body:<60}{label:<20}
"
            )
        }
        fn fld(v: f64) -> String {
            format!("{v:14.3}  ")
        }
        let dir = std::env::temp_dir().join(format!("mrtk_post_rnxopt_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let obs_path = dir.join("test.obs");
        let mut text = hdr(
            "     3.04           OBSERVATION DATA    M",
            "RINEX VERSION / TYPE",
        );
        text.push_str(&hdr("G    4 C1C L1C C1W L1W", "SYS / # / OBS TYPES"));
        text.push_str(&hdr("", "END OF HEADER"));
        text.push_str("> 2026 11 08 10 18  0.0000000  0  1\n");
        text.push_str("G01");
        for v in [21_000_000.0, 110_000_000.0, 22_000_000.0, 120_000_000.0] {
            text.push_str(&fld(v));
        }
        text.push('\n');
        std::fs::write(&obs_path, text).unwrap();
        let rnxopt = ["-GL1W".to_string(), String::new()];
        let nav = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-io/tests/data/07590920.05n");
        let inputs = read_inputs_at(
            &[obs_path.to_str().unwrap(), nav.to_str().unwrap()],
            Gtime::default(),
            "",
            "",
            &rnxopt,
        )
        .unwrap();
        let o = &inputs.obs[0];
        assert_eq!(o.p[0], 22_000_000.0);
        assert_eq!(o.l[0], 120_000_000.0);
        assert_eq!(o.code[0] >> 8, u16::from(b'1'));
        assert_eq!(o.code[0] & 0xff, u16::from(b'W'));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn input_bia_marks_precedence_even_without_rows() {
        let dir = std::env::temp_dir().join(format!("mrtk_post_biainp_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let obs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-io/tests/data/07590920.05o");
        let bia = dir.join("empty.bia");
        std::fs::write(
            &bia,
            "%=BIA 1.00
%=ENDBIA
",
        )
        .unwrap();
        let nav = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-io/tests/data/07590920.05n");
        let inputs = read_inputs_at(
            &[
                obs.to_str().unwrap(),
                nav.to_str().unwrap(),
                bia.to_str().unwrap(),
            ],
            Gtime::default(),
            "",
            "",
            &Default::default(),
        )
        .unwrap();
        assert!(inputs.bia_input);
        assert!(inputs.bia.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn dcb_file_option_populates_satellite_cbias_like_b9bf() {
        let mut nav = mrtk_nav::eph::Nav::default();
        apply_dcb_file(
            &mut nav,
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../mrtk-io/tests/data/test1.dcb"
            ),
        );
        assert_eq!(nav.cbias[0][0], 1.25e-9 * mrtk_core::coord::CLIGHT);
        assert_eq!(nav.cbias[0][1], 0.5e-9 * mrtk_core::coord::CLIGHT);
        assert!(nav
            .rbias
            .iter()
            .all(|sys| sys.iter().all(|v| *v == [0.0; 3])));
    }

    #[test]
    fn precise_product_inputs_follow_upstream_wildcards_and_extensions() {
        /* upstream readpreceph passes every input pattern to readsp3/readrnxc;
        readsp3 itself expands wildcards and accepts .sp3/.SP3/.eph/.EPH. */
        let dir =
            std::env::temp_dir().join(format!("mrtk_post_prec_inputs_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let srcdir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mrtk-io/tests/data");
        let orbdir = dir.join("orb");
        let clkdir = dir.join("clk");
        std::fs::create_dir_all(&orbdir).unwrap();
        std::fs::create_dir_all(&clkdir).unwrap();
        std::fs::copy(srcdir.join("igs15904.sp3"), orbdir.join("orbit.eph")).unwrap();
        std::fs::copy(srcdir.join("igs15904.clk"), clkdir.join("clock.product")).unwrap();
        let obs = srcdir.join("07590920.05o");
        let orb_pattern = format!("{}/*", orbdir.display());
        let clk_pattern = format!("{}/*", clkdir.display());
        let nav = srcdir.join("07590920.05n");
        let inputs = read_inputs_at(
            &[
                obs.to_str().unwrap(),
                nav.to_str().unwrap(),
                &orb_pattern,
                &clk_pattern,
            ],
            Gtime::default(),
            "",
            "",
            &Default::default(),
        )
        .unwrap();
        assert_eq!(inputs.sp3.len(), 3072);
        assert!(!inputs.clk.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod tests_reppath {
    use super::*;

    #[test]
    fn reppath_time_keywords_match_upstream() {
        let time = Gtime::gpst(2395, 4.0 * 86400.0 + 16.0 * 3600.0 + 47.0 * 60.0 + 52.4);
        let (out, stat) = reppath_time(
            "%Y/%y/%m/%d/%h/%M/%S/%n/%W/%D/%H/%ha/%hb/%hc/%t/%r/%b",
            time,
            "rover",
            "base",
        );
        assert_eq!(stat, 1);
        assert_eq!(
            out,
            "2025/25/12/04/16/47/52/338/2395/4/q/15/12/12/45/rover/base"
        );
    }

    #[test]
    fn reppath_time_keyword_without_time_is_error() {
        let (out, stat) = reppath_time("file_%Y.pos", Gtime::default(), "rov", "");
        assert_eq!(stat, -1);
        assert_eq!(out, "file_%Y.pos");
        assert_eq!(reppath_time("plain.pos", Gtime::default(), "", "").1, 0);
    }
}

#[cfg(test)]
mod rtk_spp_obs_adapter_tests {
    use super::{rtk_seed_spp_options, rtk_spp_obs};
    use mrtk_io::rinex_obs::Obs;
    use mrtk_nav::Nav;
    use mrtk_opt::types::PrcOpt;

    #[test]
    fn primary_missing_secondary_present_row_is_retained_for_geometry() {
        let mut o = Obs::default();
        o.sat = 1;
        o.p[0] = 0.0;
        o.p[1] = 22_000_000.0;
        let rows = [&o];
        let nav = Nav::default();
        let out = rtk_spp_obs(&rows, &nav, false, 0);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].p, 0.0);
        assert_eq!(out[0].p2, 22_000_000.0);
    }

    #[test]
    fn vrs_seed_uses_upstream_iflc_and_clas_galileo_third_slot() {
        let mut o = Obs::default();
        o.sat = 66; // E07 in upstream satellite numbering
        o.p[0] = 24_000_000.0;
        o.p[1] = 24_001_000.0;
        o.p[2] = 24_002_000.0;
        let rows = [&o];
        let nav = Nav::default();
        let out = rtk_spp_obs(&rows, &nav, true, 6);
        assert_eq!(out[0].freq2_idx, 2);
        assert_eq!(out[0].p2, 24_002_000.0);

        let mut pop = PrcOpt::default();
        pop.mode = 12;
        pop.nf = 2;
        pop.ionoopt = 9;
        pop.tropopt = 0;
        let opt = rtk_seed_spp_options(&pop, true);
        assert!(opt.use_iflc, "non-single precise seed forces IFLC");
        assert!(!opt.iono_brdc);
        assert!(opt.trop_saas);
        assert_eq!(opt.rejethres, 20.0);
        assert_eq!(opt.err[5], 50.0);
        assert_eq!(opt.err[6], 0.5);
        assert!(opt.tdcp);
    }
}
