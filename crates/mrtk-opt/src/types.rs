//! faithful port of prcopt_t/solopt_t/filopt_t — Rust-native types (fmt2 char arrays
//! become String). fidelity: include/mrtklib/mrtk_opt.h struct layout + mrtk_opt.c
//! prcopt_default/solopt_default values exactly.

/// snrmask enable flags — fidelity: snrmask_t (ena[0]=rover, ena[1]=base)
#[derive(Clone, Debug, Default)]
pub struct SnrMaskOpt {
    pub ena: [i32; 2],
    /// per-frequency 9-bin elevation profile (fidelity: snrmask_t.mask)
    pub mask: [[f64; 9]; 5],
}

/// processing options — fidelity: prcopt_t (field-for-field where the options
/// system exposes them; foreign sub-structs pcv/sigcfg/sigplan/exterr are owned
/// by their own crates and not duplicated here)
#[derive(Clone, Debug)]
pub struct PrcOpt {
    pub afgainion: f64,
    pub afgainpva: f64,
    pub alphaar: i32,
    pub arfilter: i32,
    pub armaxdelsat: i32,
    pub armaxiter: i32,
    pub arsys: i32,
    pub bds2bias: i32,
    pub bds2prn: String,
    pub bds3igso: String,
    pub bdsgeo: String,
    pub bdsmodear: i32,
    pub clockjump: i32,
    pub correction: i32,
    pub dynamics: i32,
    pub enhanced_spp_seed: i32,
    pub floatcnt: i32,
    pub forgetion: f64,
    pub forgetpva: f64,
    pub glomodear: i32,
    pub gpsmodear: i32,
    pub gridsel: i32,
    pub ign_chierr: i32,
    pub initrst: i32,
    pub intpref: i32,
    pub ionocorr: i32,
    pub ionoopt: i32,
    pub isb: i32,
    pub l6mrg: i32,
    pub maxaveep: i32,
    pub maxbiasdt: i32,
    pub maxdiffp: f64,
    pub maxgdop: f64,
    pub maxinno: f64,
    pub maxinno_code: f64,
    pub maxobsloss_s: f64,
    pub maxout: i32,
    pub maxpdopar: f64,
    pub maxpdophold: f64,
    pub maxtdiff: f64,
    pub minamb: i32,
    pub mindropsats: i32,
    pub minfix: i32,
    pub minfixsats: i32,
    pub minholdsats: i32,
    pub minlock: i32,
    pub mode: i32,
    pub modear: i32,
    pub navsys: i32,
    pub nf: i32,
    pub niter: i32,
    pub outsingle: i32,
    pub phasshft: i32,
    pub poserrcnt: i32,
    pub pppopt: String,
    pub pppsatcb: i32,
    pub pppsatpb: i32,
    pub prnadpt: i32,
    pub prnionomax: f64,
    pub qzsmodear: i32,
    pub refdop: i32,
    pub regularly: i32,
    pub rejeminsat: i32,
    pub rejethres: f64,
    pub robust: i32,
    pub rtcmopt: String,
    pub sateph: i32,
    pub sattmode: i32,
    pub sbassatsel: i32,
    pub sclkstab: f64,
    pub semicodeless_fact: f64,
    pub soltype: i32,
    pub stats_erriono: f64,
    pub stats_errtrop: f64,
    pub stats_prnposith: f64,
    pub stats_prnpositv: f64,
    pub stats_tconstiono: f64,
    pub syncsol: i32,
    pub tdcp: i32,
    pub tdcpjump: f64,
    pub thresdop: f64,
    pub thresslip: f64,
    pub tidecorr: i32,
    pub tropopt: i32,
    pub unbias: i32,
    pub uraratio: f64,
    pub varholdamb: f64,
    pub antdel: [[f64; 3]; 2],
    pub anttype: [String; 2],
    pub baseline: [f64; 2],
    pub eratio: [f64; 3],
    pub err: [f64; 8],
    pub maxinno_ext: [f64; 5],
    pub posopt: [i32; 13],
    pub pppsig: [i32; 5],
    pub prn: [f64; 7],
    pub rectype: [String; 2],
    pub rnxopt: [String; 2],
    pub robustk: [f64; 2],
    pub std: [f64; 3],
    pub thresar: [f64; 8],
    pub staname: String,
    pub elmin: f64,
    pub codesmooth: i32,
    pub sbascorr: i32,
    pub rovpos: i32,
    pub refpos: i32,
    pub elmaskar: f64,
    pub elmaskhold: f64,
    pub freqopt: i32,
    pub beta: f64,
    pub gainholdamb: f64,
    pub sigcfg_set: i32,
    pub bds2prn_set: i32,
    pub exsats: [u8; 231],
    pub odisp: [[f64; 66]; 2],
    pub ru: [f64; 3],
    pub rb: [f64; 3],
    pub sigcfg: [mrtk_io::sigplan::SigCfg; 7],
    pub sigplan: mrtk_io::sigplan::SigPlan,
    pub snrmask: SnrMaskOpt,
}

impl Default for PrcOpt {
    /// fidelity: prcopt_default — zeroed then non-zero overrides (mrtk_opt.c)
    fn default() -> Self {
        let mut p = PrcOpt {
            afgainion: 0.0,
            afgainpva: 0.0,
            alphaar: 0,
            arfilter: 0,
            armaxdelsat: 0,
            armaxiter: 0,
            arsys: 0,
            bds2bias: 0,
            bds2prn: String::new(),
            bds3igso: String::new(),
            bdsgeo: String::new(),
            bdsmodear: 0,
            clockjump: 0,
            correction: 0,
            dynamics: 0,
            enhanced_spp_seed: 0,
            floatcnt: 0,
            forgetion: 0.0,
            forgetpva: 0.0,
            glomodear: 0,
            gpsmodear: 0,
            gridsel: 0,
            ign_chierr: 0,
            initrst: 0,
            intpref: 0,
            ionocorr: 0,
            ionoopt: 0,
            isb: 0,
            l6mrg: 0,
            maxaveep: 0,
            maxbiasdt: 0,
            maxdiffp: 0.0,
            maxgdop: 0.0,
            maxinno: 0.0,
            maxinno_code: 0.0,
            maxobsloss_s: 0.0,
            maxout: 0,
            maxpdopar: 0.0,
            maxpdophold: 0.0,
            maxtdiff: 0.0,
            minamb: 0,
            mindropsats: 0,
            minfix: 0,
            minfixsats: 0,
            minholdsats: 0,
            minlock: 0,
            mode: 0,
            modear: 0,
            navsys: 0,
            nf: 0,
            niter: 0,
            outsingle: 0,
            phasshft: 0,
            poserrcnt: 0,
            pppopt: String::new(),
            pppsatcb: 0,
            pppsatpb: 0,
            prnadpt: 0,
            prnionomax: 0.0,
            qzsmodear: 0,
            refdop: 0,
            regularly: 0,
            rejeminsat: 0,
            rejethres: 0.0,
            robust: 0,
            rtcmopt: String::new(),
            sateph: 0,
            sattmode: 0,
            sbassatsel: 0,
            sclkstab: 0.0,
            semicodeless_fact: 0.0,
            soltype: 0,
            stats_erriono: 0.0,
            stats_errtrop: 0.0,
            stats_prnposith: 0.0,
            stats_prnpositv: 0.0,
            stats_tconstiono: 0.0,
            syncsol: 0,
            tdcp: 0,
            tdcpjump: 0.0,
            thresdop: 0.0,
            thresslip: 0.0,
            tidecorr: 0,
            tropopt: 0,
            unbias: 0,
            uraratio: 0.0,
            varholdamb: 0.0,
            antdel: [[0.0; 3]; 2],
            anttype: [String::new(), String::new()],
            baseline: [0.0; 2],
            eratio: [0.0; 3],
            err: [0.0; 8],
            maxinno_ext: [0.0; 5],
            posopt: [0; 13],
            pppsig: [0; 5],
            prn: [0.0; 7],
            rectype: [String::new(), String::new()],
            rnxopt: [String::new(), String::new()],
            robustk: [0.0; 2],
            std: [0.0; 3],
            thresar: [0.0; 8],
            staname: String::new(),
            elmin: 0.0,
            codesmooth: 0,
            sbascorr: 0,
            rovpos: 0,
            refpos: 0,
            elmaskar: 0.0,
            elmaskhold: 0.0,
            freqopt: 0,
            beta: 0.0,
            gainholdamb: 0.0,
            sigcfg_set: 0,
            bds2prn_set: 0,
            exsats: [0; 231],
            odisp: [[0.0; 66]; 2],
            ru: [0.0; 3],
            rb: [0.0; 3],
            sigcfg: [mrtk_io::sigplan::SigCfg::default(); 7],
            sigplan: mrtk_io::sigplan::SigPlan::default(),
            snrmask: SnrMaskOpt::default(),
        };

        // fidelity: prcopt_default non-zero values (mrtk_opt.c)
        p.nf = 2;
        p.navsys = 0x01; // SYS_GPS
        p.arsys = 0x01;
        p.elmin = 15.0f64.to_radians();
        p.modear = 1;
        p.maxout = 5;
        p.minfix = 10;
        p.armaxiter = 1;
        p.niter = 1;
        p.eratio = [100.0, 100.0, 0.0]; // upstream brace-init fills only first two
        p.semicodeless_fact = 1.0;
        p.err = [100.0, 0.003, 0.003, 0.0, 1.0, 0.0, 0.0, 0.0];
        p.std = [30.0, 0.03, 0.3];
        p.prn = [1e-4, 1e-3, 1e-4, 1e-1, 1e-2, 0.0, 0.0];
        p.sclkstab = 5e-12;
        p.thresar = [3.0, 0.9999, 0.25, 0.1, 0.05, 0.0, 0.0, 0.0];
        p.thresslip = 0.05;
        p.maxtdiff = 30.0;
        p.maxinno = 30.0;
        p.maxgdop = 30.0;
        p.alphaar = 3; // 5% (#677)
        p.correction = -1; // CORR_AUTO
        p.enhanced_spp_seed = 1; // SEEDENH_BASE
        p.rejeminsat = 7;
        p.varholdamb = 0.001; // #564
        p.maxinno_code = -1.0; // unset inherits maxinno (#563)
        p
    }
}

/// solution output options — fidelity: solopt_t/solopt_default
#[derive(Clone, Debug)]
pub struct SolOpt {
    pub posf: i32,
    pub times: i32,
    pub timef: i32,
    pub timeu: i32,
    pub degf: i32,
    pub outhead: i32,
    pub outopt: i32,
    pub outvel: i32,
    pub datum: i32,
    pub height: i32,
    pub geoid: i32,
    pub solstatic: i32,
    pub sstat: i32,
    pub trace: i32,
    pub nmeaintv: [f64; 2],
    pub sep: String,
    pub prog: String,
    pub maxsolstd: f64,
    pub clasrefid: i32,
}

impl Default for SolOpt {
    fn default() -> Self {
        // fidelity: solopt_default — SOLF_LLH TIMES_GPST timef=1 timeu=3 degf=0
        // outhead=1 sep=" " clasrefid=1
        SolOpt {
            posf: 0,
            times: 0,
            timef: 1,
            timeu: 3,
            degf: 0,
            outhead: 1,
            outopt: 0,
            outvel: 0,
            datum: 0,
            height: 0,
            geoid: 0,
            solstatic: 0,
            sstat: 0,
            trace: 0,
            nmeaintv: [0.0; 2],
            sep: " ".to_string(),
            prog: String::new(),
            maxsolstd: 0.0,
            clasrefid: 1,
        }
    }
}

/// file options — fidelity: filopt_t (paths as String)
#[derive(Clone, Debug, Default)]
pub struct FilOpt {
    pub satantp: String,
    pub rcvantp: String,
    pub stapos: String,
    pub geoid: String,
    pub iono: String,
    pub dcb: String,
    pub eop: String,
    pub blq: String,
    pub tempdir: String,
    pub geexe: String,
    pub solstat: String,
    pub trace: String,
    pub outdir: String,
    pub bia: String,
    pub elmask: String,
    pub fcb: String,
    pub grid: String,
    pub isb: String,
    pub phacyc: String,
}

/// aux statics of mrtk_options.c — values staged by str2opt before getsysopts
/// converts them (degree inputs, list strings). fidelity: static storage there
#[derive(Clone, Debug, Default)]
pub struct OptAux {
    pub elmask_deg: f64,
    pub elmaskar_deg: f64,
    pub elmaskhold_deg: f64,
    pub exsats_str: String,
    pub signals_str: String,
    pub snrmask_str: [String; 3],
    pub antpostype: [i32; 2],
    pub antpos: [[f64; 3]; 2],
}
