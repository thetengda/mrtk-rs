//! fidelity: rtksvr_t composition + rtksvrinit/rtksvrnew/rtksvrfree

use mrtk_core::time::Gtime;
use mrtk_nav::eph::{Eph, Geph, Nav};
use mrtk_nav::has::Ssr;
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

/// fidelity: rtksvrinit's eph0={0,-1,-1}/geph0={0,-1}. The negative IODE
/// sentinel is load-bearing: an empty broadcast slot must not validate a
/// zero-IODE SSR orbit correction in update_ssr. SBAS seph0 remains zeroed upstream.
fn empty_eph() -> Eph {
    Eph {
        sat: 0,
        iode: -1,
        iodc: -1,
        ..Eph::default()
    }
}

fn empty_geph() -> Geph {
    Geph {
        sat: 0,
        iode: -1,
        ..Geph::default()
    }
}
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
    /// Rust structural adaptation of upstream rtk.sol: the shared postprocessing
    /// Rtk engine does not own solution output state, so the realtime server does
    pub sol: Sol,
    /// server-scoped detailed solution-status file lifecycle (upstream
    /// process-global fp_stat/file_stat/time_stat/statlevel)
    pub solstat: crate::stat::SolStat,
    /// warm-started rover SPP solver state behind rtkpos' PMODE_SINGLE lane
    pub spp_x: [f64; crate::position::SPP_NX],
    /// pntpos-private previous-carrier memory for the enhanced seed TDCP lane
    pub spp_tdcp: mrtk_spp::spp::SppTdcpState,
    /// rover SPP clock/inter-system states in metres, consumed by PPP udclk
    pub spp_dtr: [f64; mrtk_spp::spp::NT],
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
    pub raw: Box<[Raw]>,
    pub rtcm: Box<[Rtcm]>,
    /// dedicated UBX byte-machine state; upstream shares raw_t/rtcm_t, while
    /// this port keeps the L6-capable receiver protocol decoder separate
    pub ubx: Box<[mrtk_rcv::ubx::UbxInput]>,
    /// dedicated DGS L6-container byte-machine state
    pub dgs: Box<[mrtk_rcv::dgs::DgsInput]>,
    /// dedicated QGC byte-machine state for QGC frames plus embedded RTCM3
    pub qgc: Box<[mrtk_rcv::qgc::QgcInput]>,
    /// dedicated raw QZSS L6E byte-machine state
    pub l6e: Box<[mrtk_rcv::mcssr::L6eInput]>,
    /// server-scoped adaptation of upstream decoderaw's once-only init_mcssr
    /// guard. Rust owns one decoder per input instead of upstream's process-global
    /// mcssr channel, so the guard resets with the server lifecycle.
    pub mcssr_init: bool,
    pub sstat: Sstat,
    pub ftime: [Gtime; 3],
    pub files: [String; 3],
    /// fidelity: obs[3][MAXOBSBUF] — ring buffers of observation epochs
    pub obs: Vec<Obs>,
    pub nav: Nav,
    /// upstream nav.ssr_ch[2][MAXSAT] realtime correction table. It lives in
    /// rtksvr rather than the dynamic postprocessing Nav facade for the same
    /// ownership reason as nav_eph/nav_geph
    pub nav_ssr_ch: Vec<Ssr>,
    /// upstream nav.facility[ch] for CLAS correction snapshots
    pub clas_facility: [i32; 2],
    /// upstream prtk_ctx-static clas_lastfac[ch]. Rust scopes the persistent
    /// facility memory to the server/filter lifecycle rather than the process.
    /// -1 means no facility has been observed; channels without current
    /// corrections keep their last value for check_same_fac.
    pub clas_lastfac: [i32; 2],
    /// upstream nav.filreset as set by check_clas_facility. The reset is
    /// consumed at the next rover epoch before udstate, not in the epoch that
    /// detects the facility change.
    pub clas_filreset: bool,
    /// CLAS channel decode state. Upstream allocates clas_ctx only for
    /// PPP-RTK/L6 configurations; Rust keeps the same lazy Option rather than
    /// making every server carry the large atmospheric/bank state
    pub clas: Option<Vec<mrtk_clas::dispatch::ChannelState>>,
    /// upstream clas_ctx L6 frame demux state shared across both channels
    pub clas_router: mrtk_clas::route::ClasRouter,
    /// upstream rtksvr mdciono per-PRN MADOCA L6D iono decoder slots.
    /// Allocated only for correction=qzs-madoca + iono correction + est-stec.
    pub mdciono: Option<Vec<mrtk_rcv::miono::MdcL6d>>,
    /// upstream rtksvr Galileo HAS correction decoder context
    pub has: Option<mrtk_nav::has::Has>,
    /// upstream rtksvr BeiDou PPP-B2b correction decoder context
    pub b2b: Option<mrtk_nav::b2b::B2b>,
    /// persistent PPP-RTK filter for PMODE_PPP_RTK (upstream rtk->x/P/ssat
    /// ownership concentrated in rtk_t)
    pub ppprtk_engine: Option<mrtk_ppprtk::engine::PppRtkEngine>,
    /// persistent PPP filter for PMODE_PPP_* modes
    pub ppp_engine: Option<mrtk_ppp::ppp::Ppp>,
    /// persistent corrected-measurement assembly state (phase windup and
    /// displacement compensation upstream keeps in the CLAS/OSR contexts)
    pub meas_asm: mrtk_ppprtk::meas::MeasAssembler,
    /// receiver antenna PCV selected by readant semantics; None when no
    /// antenna file/type is configured
    pub rcv_pcv: Option<mrtk_models::antenna::Pcv>,
    /// receiver-dependent ISB table selected by setisb semantics
    pub isb: Option<mrtk_clas::isb::IsbTable>,
    /// network/gridpoint-keyed CLAS ocean-loading BLQ harmonics
    pub oloads: Vec<mrtk_clas::oload::ClasOload>,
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
    /// lifecycle runtime — shared authoritative state + server thread. During
    /// a run the configured server object lives inside `worker`; the outer
    /// object is a control facade, and the worker is moved back on stop.
    pub state_shared: Option<std::sync::Arc<std::sync::atomic::AtomicI32>>,
    pub thread: Option<std::thread::JoinHandle<()>>,
    pub worker: Option<std::sync::Arc<std::sync::Mutex<RtkSvr>>>,
}

impl RtkSvr {
    fn decoder_raw_state() -> Box<[Raw]> {
        (0..3)
            .map(|_| Raw::default())
            .collect::<Vec<_>>()
            .into_boxed_slice()
    }

    fn decoder_rtcm_state() -> Box<[Rtcm]> {
        (0..3)
            .map(|_| Rtcm::default())
            .collect::<Vec<_>>()
            .into_boxed_slice()
    }

    fn decoder_ubx_state() -> Box<[mrtk_rcv::ubx::UbxInput]> {
        (0..3)
            .map(|_| mrtk_rcv::ubx::UbxInput::default())
            .collect::<Vec<_>>()
            .into_boxed_slice()
    }

    fn decoder_dgs_state() -> Box<[mrtk_rcv::dgs::DgsInput]> {
        (0..3)
            .map(|_| mrtk_rcv::dgs::DgsInput::default())
            .collect::<Vec<_>>()
            .into_boxed_slice()
    }

    fn decoder_qgc_state() -> Box<[mrtk_rcv::qgc::QgcInput]> {
        (0..3)
            .map(|_| mrtk_rcv::qgc::QgcInput::default())
            .collect::<Vec<_>>()
            .into_boxed_slice()
    }

    fn decoder_l6e_state() -> Box<[mrtk_rcv::mcssr::L6eInput]> {
        (0..3)
            .map(|_| mrtk_rcv::mcssr::L6eInput::default())
            .collect::<Vec<_>>()
            .into_boxed_slice()
    }

    fn with_decoder_state(raw: Box<[Raw]>, rtcm: Box<[Rtcm]>) -> Self {
        RtkSvr {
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
            sol: Sol::default(),
            solstat: crate::stat::SolStat::default(),
            spp_x: [0.0; crate::position::SPP_NX],
            spp_tdcp: mrtk_spp::spp::SppTdcpState::default(),
            spp_dtr: [0.0; mrtk_spp::spp::NT],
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
            raw,
            rtcm,
            ubx: Self::decoder_ubx_state(),
            dgs: Self::decoder_dgs_state(),
            qgc: Self::decoder_qgc_state(),
            l6e: Self::decoder_l6e_state(),
            mcssr_init: false,
            sstat: Sstat::default(),
            ftime: [Gtime::default(); 3],
            files: std::array::from_fn(|_| String::new()),
            obs: std::iter::repeat_with(Obs::default)
                .take(3 * MAXOBSBUF)
                .collect(),
            nav: Nav::default(),
            nav_ssr_ch: vec![Ssr::default(); 2 * MAXSAT],
            clas_facility: [0; 2],
            clas_lastfac: [-1; 2],
            clas_filreset: false,
            clas: None,
            clas_router: mrtk_clas::route::ClasRouter::new(),
            mdciono: None,
            has: None,
            b2b: None,
            ppprtk_engine: None,
            ppp_engine: None,
            meas_asm: mrtk_ppprtk::meas::MeasAssembler::default(),
            rcv_pcv: None,
            isb: None,
            oloads: (0..mrtk_clas::griddef::CLAS_MAX_NETWORK)
                .map(|_| mrtk_clas::oload::ClasOload::default())
                .collect(),
            /* fidelity: nav table allocation sizes — upstream n=MAXSAT*4,
            ng=NSATGLO*2, ns=NSATSBS*2 */
            nav_eph: vec![empty_eph(); MAXSAT * 4],
            nav_geph: vec![empty_geph(); NSATGLO * 2],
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
            worker: None,
        }
    }

    /// fidelity: rtksvrinit — canonical initial state regardless of prior
    /// content. large decoder blocks are built one element at a time so the
    /// constructor does not place a full upstream-sized array on the caller stack
    pub fn new() -> Box<RtkSvr> {
        Box::new(Self::with_decoder_state(
            Self::decoder_raw_state(),
            Self::decoder_rtcm_state(),
        ))
    }

    /// control facade left behind while the configured worker runs. Decoder
    /// state is empty because all operational access goes through the worker.
    pub(crate) fn control_placeholder() -> Self {
        Self::with_decoder_state(Vec::new().into_boxed_slice(), Vec::new().into_boxed_slice())
    }

    /// fidelity: rtksvrinit on arbitrary memory — overwrite any prior content
    /// with the canonical state (the 0xA5 lane: the target is first scrambled)
    pub fn init_into(slot: &mut Option<Box<RtkSvr>>) {
        *slot = Some(RtkSvr::new());
    }
}

impl Default for RtkSvr {
    fn default() -> Self {
        Self::with_decoder_state(Self::decoder_raw_state(), Self::decoder_rtcm_state())
    }
}
