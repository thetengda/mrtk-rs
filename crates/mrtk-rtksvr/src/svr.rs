//! fidelity: rtksvr_t composition + rtksvrinit/rtksvrnew/rtksvrfree

use mrtk_core::time::Gtime;
use mrtk_nav::eph::{Eph, Geph, Nav};
use mrtk_opt::types::{PrcOpt, SolOpt};
use mrtk_post::sol::Sol;
use mrtk_rcv::sbf::Raw;
use mrtk_rtcm::msm::Obs;
use mrtk_rtcm::rtcm::Rtcm;
use mrtk_rtk::rtk::Rtk;
use mrtk_stream::stream::Stream;

pub const MAXSOLBUF: usize = 256;
pub const MAXOBSBUF: usize = 128;
pub const MAXSTRRTK: usize = 8;
pub const MAXSAT: usize = 231;
pub const NSATGLO: usize = 27;
pub const NSATSBS: usize = 39;
pub const MAXSBSMSG: usize = 32;

/// fidelity: sbsmsg_t — SBAS message buffer entry
#[derive(Clone, Default)]
pub struct SbsMsgEnt {
    pub week: i32,
    pub tow: i32,
    pub prn: i32,
    pub band: i32,
    pub msg: [u8; 29],
}

/// fidelity: sstat_t — single-epoch statistics control
pub struct Sstat {
    pub time: Gtime,
    pub sat: [i32; 64],
    pub az: [f64; 64],
    pub el: [f64; 64],
    pub resp: [f64; 64],
    pub resc: [f64; 64],
    pub vsat: [u8; 64],
    pub snr: [u16; 64],
    pub fix: [u8; 64],
    pub frq: [u8; 64],
}

impl Default for Sstat {
    fn default() -> Self {
        Sstat {
            time: Gtime::default(),
            sat: [0; 64],
            az: [0.0; 64],
            el: [0.0; 64],
            resp: [0.0; 64],
            resc: [0.0; 64],
            vsat: [0; 64],
            snr: [0; 64],
            fix: [0; 64],
            frq: [0; 64],
        }
    }
}

/// fidelity: rtksvr_t — input buffers are heap rows allocated at start;
/// the obs ring cells carry no data allocation until first use
pub struct RtkSvr {
    pub state: i32,
    pub cycle: i32,
    pub nmeacycle: i32,
    pub nmeareq: i32,
    pub nmeapos: [f64; 3],
    pub buffsize: i32,
    pub format: [i32; 3],
    pub solopt: [SolOpt; 2],
    pub navsel: i32,
    pub nsbs: i32,
    pub nsol: i32,
    pub rtk: Rtk,
    /// fidelity: prcopt_t backing rtk.opt — kept whole because realtime
    /// stream filtering and correction routing need fields outside the
    /// postprocessing RtkOptions subset
    pub prcopt: PrcOpt,
    pub nb: [i32; 3],
    pub nsb: [i32; 2],
    pub npb: [i32; 3],
    pub buff: [Vec<u8>; 3],
    pub sbuf: [Vec<u8>; 2],
    pub pbuf: [Vec<u8>; 3],
    pub obsdata: Vec<mrtk_rtcm::msm::Obsd>,
    pub solbuf: Vec<Sol>,
    pub nmsg: [[u32; 12]; 3],
    pub raw: [Raw; 3],
    pub rtcm: [Rtcm; 3],
    pub sstat: Sstat,
    pub ftime: [Gtime; 3],
    pub files: [String; 3],
    /// fidelity: obs[3][MAXOBSBUF] — ring buffers of observation epochs
    pub obs: Vec<Obs>,
    pub nav: Nav,
    /// upstream nav.eph/geph/seph heap tables — sizes pinned by init
    pub nav_eph: Vec<Eph>,
    pub nav_geph: Vec<Geph>,
    pub nav_seph: Vec<Eph>,
    pub sbsmsg: Vec<SbsMsgEnt>,
    pub stream: [Stream; MAXSTRRTK],
    pub tick: u32,
    pub cputime: i32,
    pub prcout: i32,
    pub nave: i32,
    pub rb_ave: [f64; 3],
    pub cmds_periodic: [String; 3],
    pub cmd_reset: String,
    pub bl_reset: f64,
    /// lifecycle runtime — shared authoritative state + server thread
    pub state_shared: Option<std::sync::Arc<std::sync::atomic::AtomicI32>>,
    pub thread: Option<std::thread::JoinHandle<()>>,
}

impl RtkSvr {
    /// fidelity: rtksvrinit — canonical initial state regardless of prior
    /// content. in Rust the constructor IS the initialization; a reuse-into
    /// lane is provided by init_into
    pub fn new() -> Box<RtkSvr> {
        let rtk = Rtk::new([0.0; 3], mrtk_rtk::rtk::RtkOptions::default());
        assert!(rtk.x.len() == rtk.p.len() / rtk.x.len().max(1) || !rtk.x.is_empty());
        Box::new(RtkSvr {
            state: 0,
            cycle: 0,
            nmeacycle: 0,
            nmeareq: 0,
            nmeapos: [0.0; 3],
            buffsize: 0,
            format: [0; 3],
            solopt: std::array::from_fn(|_| SolOpt::default()),
            navsel: 0,
            nsbs: 0,
            nsol: 0,
            rtk,
            prcopt: PrcOpt::default(),
            nb: [0; 3],
            nsb: [0; 2],
            npb: [0; 3],
            buff: std::array::from_fn(|_| Vec::new()),
            sbuf: [Vec::new(), Vec::new()],
            pbuf: std::array::from_fn(|_| Vec::new()),
            obsdata: Vec::new(),
            solbuf: vec![Sol::default(); MAXSOLBUF],
            nmsg: [[0; 12]; 3],
            raw: std::array::from_fn(|_| Raw::default()),
            rtcm: std::array::from_fn(|_| Rtcm::default()),
            sstat: Sstat::default(),
            ftime: [Gtime::default(); 3],
            files: std::array::from_fn(|_| String::new()),
            obs: std::iter::repeat_with(Obs::default)
                .take(3 * MAXOBSBUF)
                .collect(),
            nav: Nav::default(),
            /* fidelity: nav table allocation sizes — upstream n=MAXSAT*4,
            ng=NSATGLO*2, ns=NSATSBS*2 */
            nav_eph: vec![Eph::default(); MAXSAT * 4],
            nav_geph: vec![Geph::default(); NSATGLO * 2],
            nav_seph: vec![Eph::default(); NSATSBS * 2],
            sbsmsg: vec![SbsMsgEnt::default(); MAXSBSMSG],
            stream: std::array::from_fn(|_| Stream::default()),
            tick: 0,
            cputime: 0,
            prcout: 0,
            nave: 0,
            rb_ave: [0.0; 3],
            cmds_periodic: std::array::from_fn(|_| String::new()),
            cmd_reset: String::new(),
            bl_reset: 0.0,
            state_shared: None,
            thread: None,
        })
    }

    /// fidelity: rtksvrinit on arbitrary memory — overwrite any prior content
    /// with the canonical state (the 0xA5 lane: the target is first scrambled)
    pub fn init_into(slot: &mut Option<Box<RtkSvr>>) {
        *slot = Some(RtkSvr::new());
    }
}

impl Default for RtkSvr {
    fn default() -> Self {
        RtkSvr {
            state: 0,
            cycle: 0,
            nmeacycle: 0,
            nmeareq: 0,
            nmeapos: [0.0; 3],
            buffsize: 0,
            format: [0; 3],
            solopt: [SolOpt::default(), SolOpt::default()],
            navsel: 0,
            nsbs: 0,
            nsol: 0,
            rtk: Rtk::new([0.0; 3], mrtk_rtk::rtk::RtkOptions::default()),
            prcopt: PrcOpt::default(),
            nb: [0; 3],
            nsb: [0; 2],
            npb: [0; 3],
            buff: std::array::from_fn(|_| Vec::new()),
            sbuf: [Vec::new(), Vec::new()],
            pbuf: std::array::from_fn(|_| Vec::new()),
            obsdata: Vec::new(),
            solbuf: vec![Sol::default(); MAXSOLBUF],
            nmsg: [[0; 12]; 3],
            raw: std::array::from_fn(|_| Raw::default()),
            rtcm: std::array::from_fn(|_| Rtcm::default()),
            sstat: Sstat::default(),
            ftime: [Gtime::default(); 3],
            files: std::array::from_fn(|_| String::new()),
            obs: std::iter::repeat_with(Obs::default)
                .take(3 * MAXOBSBUF)
                .collect(),
            nav: Nav::default(),
            nav_eph: vec![Eph::default(); MAXSAT * 4],
            nav_geph: vec![Geph::default(); NSATGLO * 2],
            nav_seph: vec![Eph::default(); NSATSBS * 2],
            sbsmsg: vec![SbsMsgEnt::default(); MAXSBSMSG],
            stream: std::array::from_fn(|_| Stream::default()),
            tick: 0,
            cputime: 0,
            prcout: 0,
            nave: 0,
            rb_ave: [0.0; 3],
            cmds_periodic: std::array::from_fn(|_| String::new()),
            cmd_reset: String::new(),
            bl_reset: 0.0,
            state_shared: None,
            thread: None,
        }
    }
}
