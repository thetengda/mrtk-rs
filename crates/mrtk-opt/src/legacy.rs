//! legacy sysopts-name accessors — fidelity: mrtk_options.c sysopts[] table and
//! str2opt/opt2str conversion semantics. fmt: 0=int 1=double 2=string 3=enum.

use crate::enums::*;
use crate::types::{FilOpt, OptAux, PrcOpt, SolOpt};

/// the full staged options state — replaces the file-scope statics of mrtk_options.c
#[derive(Clone, Debug, Default)]
pub struct SysOpts {
    pub prcopt: PrcOpt,
    pub solopt: SolOpt,
    pub filopt: FilOpt,
    pub aux: OptAux,
}

/// one sysopts entry — fidelity: opt_t (name, fmt, target, comment)
#[derive(Clone, Copy, Debug)]
pub struct OptEntry {
    pub name: &'static str,
    pub fmt: i32,
    pub target: Target,
    pub comment: &'static str,
}

#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Aux_Antpos_0_0,
    Aux_Antpos_0_1,
    Aux_Antpos_0_2,
    Aux_Antpos_1_0,
    Aux_Antpos_1_1,
    Aux_Antpos_1_2,
    Aux_Antpostype_0,
    Aux_Antpostype_1,
    Aux_Elmask,
    Aux_Elmaskar,
    Aux_Elmaskhold,
    Aux_Exsats,
    Aux_Signals,
    Aux_Snrmask_0,
    Aux_Snrmask_1,
    Aux_Snrmask_2,
    Fil_Bia,
    Fil_Blq,
    Fil_Dcb,
    Fil_Elmask,
    Fil_Eop,
    Fil_Fcb,
    Fil_Geexe,
    Fil_Geoid,
    Fil_Grid,
    Fil_Iono,
    Fil_Isb,
    Fil_Phacyc,
    Fil_Rcvantp,
    Fil_Satantp,
    Fil_Solstat,
    Fil_Stapos,
    Fil_Tempdir,
    Fil_Trace,
    Prc_Afgainion,
    Prc_Afgainpva,
    Prc_Alphaar,
    Prc_Antdel_0_0,
    Prc_Antdel_0_1,
    Prc_Antdel_0_2,
    Prc_Antdel_1_0,
    Prc_Antdel_1_1,
    Prc_Antdel_1_2,
    Prc_Anttype_0,
    Prc_Anttype_1,
    Prc_Arfilter,
    Prc_Armaxdelsat,
    Prc_Armaxiter,
    Prc_Arsys,
    Prc_Baseline_0,
    Prc_Baseline_1,
    Prc_Bds2bias,
    Prc_Bds2prn,
    Prc_Bds3igso,
    Prc_Bdsgeo,
    Prc_Bdsmodear,
    Prc_Clockjump,
    Prc_Correction,
    Prc_Dynamics,
    Prc_Enhanced_spp_seed,
    Prc_Eratio_0,
    Prc_Eratio_1,
    Prc_Eratio_2,
    Prc_Err_1,
    Prc_Err_2,
    Prc_Err_3,
    Prc_Err_4,
    Prc_Err_5,
    Prc_Err_6,
    Prc_Floatcnt,
    Prc_Forgetion,
    Prc_Forgetpva,
    Prc_Glomodear,
    Prc_Gpsmodear,
    Prc_Gridsel,
    Prc_Ign_chierr,
    Prc_Initrst,
    Prc_Intpref,
    Prc_Ionocorr,
    Prc_Ionoopt,
    Prc_Isb,
    Prc_L6mrg,
    Prc_Maxaveep,
    Prc_Maxbiasdt,
    Prc_Maxdiffp,
    Prc_Maxgdop,
    Prc_Maxinno,
    Prc_Maxinno_code,
    Prc_Maxinno_ext_0,
    Prc_Maxinno_ext_1,
    Prc_Maxinno_ext_2,
    Prc_Maxinno_ext_3,
    Prc_Maxinno_ext_4,
    Prc_Maxobsloss_s,
    Prc_Maxout,
    Prc_Maxpdopar,
    Prc_Maxpdophold,
    Prc_Maxtdiff,
    Prc_Minamb,
    Prc_Mindropsats,
    Prc_Minfix,
    Prc_Minfixsats,
    Prc_Minholdsats,
    Prc_Minlock,
    Prc_Mode,
    Prc_Modear,
    Prc_Navsys,
    Prc_Nf,
    Prc_Niter,
    Prc_Outsingle,
    Prc_Phasshft,
    Prc_Poserrcnt,
    Prc_Posopt_0,
    Prc_Posopt_1,
    Prc_Posopt_10,
    Prc_Posopt_11,
    Prc_Posopt_12,
    Prc_Posopt_2,
    Prc_Posopt_3,
    Prc_Posopt_4,
    Prc_Posopt_5,
    Prc_Posopt_6,
    Prc_Posopt_7,
    Prc_Posopt_9,
    Prc_Pppopt,
    Prc_Pppsatcb,
    Prc_Pppsatpb,
    Prc_Pppsig_0,
    Prc_Pppsig_1,
    Prc_Pppsig_2,
    Prc_Pppsig_3,
    Prc_Pppsig_4,
    Prc_Prn_0,
    Prc_Prn_1,
    Prc_Prn_2,
    Prc_Prn_3,
    Prc_Prn_4,
    Prc_Prn_5,
    Prc_Prn_6,
    Prc_Prnadpt,
    Prc_Prnionomax,
    Prc_Qzsmodear,
    Prc_Rectype_0,
    Prc_Rectype_1,
    Prc_Refdop,
    Prc_Regularly,
    Prc_Rejeminsat,
    Prc_Rejethres,
    Prc_Rnxopt_0,
    Prc_Rnxopt_1,
    Prc_Robust,
    Prc_Robustk_0,
    Prc_Robustk_1,
    Prc_Rtcmopt,
    Prc_Sateph,
    Prc_Sattmode,
    Prc_Sbassatsel,
    Prc_Sclkstab,
    Prc_Semicodeless_fact,
    Prc_Snrmask_ena_0,
    Prc_Snrmask_ena_1,
    Prc_Soltype,
    Prc_Stats_erriono,
    Prc_Stats_errtrop,
    Prc_Stats_prnposith,
    Prc_Stats_prnpositv,
    Prc_Stats_tconstiono,
    Prc_Std_0,
    Prc_Std_1,
    Prc_Std_2,
    Prc_Syncsol,
    Prc_Tdcp,
    Prc_Tdcpjump,
    Prc_Thresar_0,
    Prc_Thresar_1,
    Prc_Thresar_2,
    Prc_Thresar_3,
    Prc_Thresar_4,
    Prc_Thresar_5,
    Prc_Thresar_6,
    Prc_Thresdop,
    Prc_Thresslip,
    Prc_Tidecorr,
    Prc_Tropopt,
    Prc_Unbias,
    Prc_Uraratio,
    Prc_Varholdamb,
    Sol_Clasrefid,
    Sol_Degf,
    Sol_Geoid,
    Sol_Height,
    Sol_Maxsolstd,
    Sol_Nmeaintv_0,
    Sol_Nmeaintv_1,
    Sol_Outhead,
    Sol_Outopt,
    Sol_Outvel,
    Sol_Posf,
    Sol_Sep,
    Sol_Solstatic,
    Sol_Sstat,
    Sol_Timef,
    Sol_Times,
    Sol_Timeu,
}

pub static SYSOPTS: &[OptEntry] = &[
    OptEntry {
        name: "pos1-posmode",
        fmt: 3,
        target: Target::Prc_Mode,
        comment: MODOPT,
    },
    OptEntry {
        name: "pos1-correction",
        fmt: 3,
        target: Target::Prc_Correction,
        comment: CORROPT,
    },
    OptEntry {
        name: "pos1-frequency",
        fmt: 3,
        target: Target::Prc_Nf,
        comment: FRQOPT,
    },
    OptEntry {
        name: "pos1-soltype",
        fmt: 3,
        target: Target::Prc_Soltype,
        comment: TYPOPT,
    },
    OptEntry {
        name: "pos1-snrmask_r",
        fmt: 3,
        target: Target::Prc_Snrmask_ena_0,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos1-snrmask_b",
        fmt: 3,
        target: Target::Prc_Snrmask_ena_1,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos1-dynamics",
        fmt: 3,
        target: Target::Prc_Dynamics,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos1-tidecorr",
        fmt: 3,
        target: Target::Prc_Tidecorr,
        comment: TIDEOPT,
    },
    OptEntry {
        name: "pos1-ionoopt",
        fmt: 3,
        target: Target::Prc_Ionoopt,
        comment: IONOPT,
    },
    OptEntry {
        name: "pos1-tropopt",
        fmt: 3,
        target: Target::Prc_Tropopt,
        comment: TRPOPT,
    },
    OptEntry {
        name: "pos1-robust",
        fmt: 3,
        target: Target::Prc_Robust,
        comment: ROBOPT,
    },
    OptEntry {
        name: "pos1-robustk0",
        fmt: 1,
        target: Target::Prc_Robustk_0,
        comment: "",
    },
    OptEntry {
        name: "pos1-robustk1",
        fmt: 1,
        target: Target::Prc_Robustk_1,
        comment: "",
    },
    OptEntry {
        name: "pos1-tdcp",
        fmt: 3,
        target: Target::Prc_Tdcp,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos1-tdcpjump",
        fmt: 1,
        target: Target::Prc_Tdcpjump,
        comment: "m",
    },
    OptEntry {
        name: "pos1-seedenh",
        fmt: 3,
        target: Target::Prc_Enhanced_spp_seed,
        comment: SEEDOPT,
    },
    OptEntry {
        name: "pos1-sateph",
        fmt: 3,
        target: Target::Prc_Sateph,
        comment: EPHOPT,
    },
    OptEntry {
        name: "pos1-posopt1",
        fmt: 3,
        target: Target::Prc_Posopt_0,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos1-posopt2",
        fmt: 3,
        target: Target::Prc_Posopt_1,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos1-posopt3",
        fmt: 3,
        target: Target::Prc_Posopt_2,
        comment: PHWOPT,
    },
    OptEntry {
        name: "pos1-posopt4",
        fmt: 3,
        target: Target::Prc_Posopt_3,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos1-posopt5",
        fmt: 3,
        target: Target::Prc_Posopt_4,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos1-posopt6",
        fmt: 3,
        target: Target::Prc_Posopt_5,
        comment: COMOPT,
    },
    OptEntry {
        name: "pos1-navsys",
        fmt: 0,
        target: Target::Prc_Navsys,
        comment: NAVOPT,
    },
    OptEntry {
        name: "pos1-posopt7",
        fmt: 3,
        target: Target::Prc_Posopt_6,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos1-posopt8",
        fmt: 3,
        target: Target::Prc_Posopt_7,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos1-posopt10",
        fmt: 3,
        target: Target::Prc_Posopt_9,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos1-posopt11",
        fmt: 3,
        target: Target::Prc_Posopt_10,
        comment: FRQOPT2,
    },
    OptEntry {
        name: "pos1-posopt12",
        fmt: 0,
        target: Target::Prc_Posopt_11,
        comment: "dB-Hz",
    },
    OptEntry {
        name: "pos1-posopt13",
        fmt: 3,
        target: Target::Prc_Posopt_12,
        comment: FRQOPT2,
    },
    OptEntry {
        name: "pos1-gridsel",
        fmt: 0,
        target: Target::Prc_Gridsel,
        comment: "m",
    },
    OptEntry {
        name: "pos1-rectype",
        fmt: 2,
        target: Target::Prc_Rectype_0,
        comment: "",
    },
    OptEntry {
        name: "pos2-armode",
        fmt: 3,
        target: Target::Prc_Modear,
        comment: ARMOPT,
    },
    OptEntry {
        name: "pos2-gloarmode",
        fmt: 3,
        target: Target::Prc_Glomodear,
        comment: GAROPT,
    },
    OptEntry {
        name: "pos2-bdsarmode",
        fmt: 3,
        target: Target::Prc_Bdsmodear,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos2-arsys",
        fmt: 0,
        target: Target::Prc_Arsys,
        comment: NAVOPT,
    },
    OptEntry {
        name: "pos2-arthres",
        fmt: 1,
        target: Target::Prc_Thresar_0,
        comment: "",
    },
    OptEntry {
        name: "pos2-arthres1",
        fmt: 1,
        target: Target::Prc_Thresar_1,
        comment: "",
    },
    OptEntry {
        name: "pos2-arthres2",
        fmt: 1,
        target: Target::Prc_Thresar_2,
        comment: "",
    },
    OptEntry {
        name: "pos2-arthres3",
        fmt: 1,
        target: Target::Prc_Thresar_3,
        comment: "",
    },
    OptEntry {
        name: "pos2-arthres4",
        fmt: 1,
        target: Target::Prc_Thresar_4,
        comment: "",
    },
    OptEntry {
        name: "pos2-arlockcnt",
        fmt: 0,
        target: Target::Prc_Minlock,
        comment: "",
    },
    OptEntry {
        name: "pos2-arminfix",
        fmt: 0,
        target: Target::Prc_Minfix,
        comment: "",
    },
    OptEntry {
        name: "pos2-armaxiter",
        fmt: 0,
        target: Target::Prc_Armaxiter,
        comment: "",
    },
    OptEntry {
        name: "pos2-aroutcnt",
        fmt: 0,
        target: Target::Prc_Maxout,
        comment: "",
    },
    OptEntry {
        name: "pos2-maxage",
        fmt: 1,
        target: Target::Prc_Maxtdiff,
        comment: "s",
    },
    OptEntry {
        name: "pos2-syncsol",
        fmt: 3,
        target: Target::Prc_Syncsol,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos2-slipthres",
        fmt: 1,
        target: Target::Prc_Thresslip,
        comment: "m",
    },
    OptEntry {
        name: "pos2-thresdop",
        fmt: 1,
        target: Target::Prc_Thresdop,
        comment: "cyc/s",
    },
    OptEntry {
        name: "pos2-rejethres",
        fmt: 1,
        target: Target::Prc_Rejethres,
        comment: "m",
    },
    OptEntry {
        name: "pos2-rejeminsat",
        fmt: 0,
        target: Target::Prc_Rejeminsat,
        comment: "",
    },
    OptEntry {
        name: "pos2-rejionno",
        fmt: 1,
        target: Target::Prc_Maxinno,
        comment: "m",
    },
    OptEntry {
        name: "pos2-rejcode",
        fmt: 1,
        target: Target::Prc_Maxinno_code,
        comment: "m",
    },
    OptEntry {
        name: "pos2-rejgdop",
        fmt: 1,
        target: Target::Prc_Maxgdop,
        comment: "",
    },
    OptEntry {
        name: "pos2-niter",
        fmt: 0,
        target: Target::Prc_Niter,
        comment: "",
    },
    OptEntry {
        name: "pos2-baselen",
        fmt: 1,
        target: Target::Prc_Baseline_0,
        comment: "m",
    },
    OptEntry {
        name: "pos2-basesig",
        fmt: 1,
        target: Target::Prc_Baseline_1,
        comment: "m",
    },
    OptEntry {
        name: "pos2-siggps",
        fmt: 3,
        target: Target::Prc_Pppsig_0,
        comment: SIGOPT1,
    },
    OptEntry {
        name: "pos2-sigqzs",
        fmt: 3,
        target: Target::Prc_Pppsig_1,
        comment: SIGOPT2,
    },
    OptEntry {
        name: "pos2-siggal",
        fmt: 3,
        target: Target::Prc_Pppsig_2,
        comment: SIGOPT3,
    },
    OptEntry {
        name: "pos2-sigbds2",
        fmt: 3,
        target: Target::Prc_Pppsig_3,
        comment: SIGOPT4,
    },
    OptEntry {
        name: "pos2-sigbds3",
        fmt: 3,
        target: Target::Prc_Pppsig_4,
        comment: SIGOPT5,
    },
    OptEntry {
        name: "pos2-ionocorr",
        fmt: 3,
        target: Target::Prc_Ionocorr,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos2-ign_chierr",
        fmt: 3,
        target: Target::Prc_Ign_chierr,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos2-bds2bias",
        fmt: 3,
        target: Target::Prc_Bds2bias,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos2-bds2prn",
        fmt: 2,
        target: Target::Prc_Bds2prn,
        comment: BDS2OPT,
    },
    OptEntry {
        name: "pos2-bds3igso",
        fmt: 2,
        target: Target::Prc_Bds3igso,
        comment: IGSOOPT,
    },
    OptEntry {
        name: "pos2-bdsgeo",
        fmt: 2,
        target: Target::Prc_Bdsgeo,
        comment: BDSGEOOPT,
    },
    OptEntry {
        name: "pos2-pppsatcb",
        fmt: 0,
        target: Target::Prc_Pppsatcb,
        comment: SATCB,
    },
    OptEntry {
        name: "pos2-pppsatpb",
        fmt: 0,
        target: Target::Prc_Pppsatpb,
        comment: SATPB,
    },
    OptEntry {
        name: "pos2-uncorrbias",
        fmt: 3,
        target: Target::Prc_Unbias,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos2-clkjump",
        fmt: 3,
        target: Target::Prc_Clockjump,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos2-maxbiasdt",
        fmt: 0,
        target: Target::Prc_Maxbiasdt,
        comment: "s",
    },
    OptEntry {
        name: "pos2-sattmode",
        fmt: 0,
        target: Target::Prc_Sattmode,
        comment: "",
    },
    OptEntry {
        name: "pos2-qzsarmode",
        fmt: 3,
        target: Target::Prc_Qzsmodear,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos2-aralpha",
        fmt: 3,
        target: Target::Prc_Alphaar,
        comment: ARALPHAOPT,
    },
    OptEntry {
        name: "pos2-arminamb",
        fmt: 0,
        target: Target::Prc_Minamb,
        comment: "",
    },
    OptEntry {
        name: "pos2-maxpdopar",
        fmt: 1,
        target: Target::Prc_Maxpdopar,
        comment: "",
    },
    OptEntry {
        name: "pos2-maxpdophold",
        fmt: 1,
        target: Target::Prc_Maxpdophold,
        comment: "",
    },
    OptEntry {
        name: "pos2-refdop",
        fmt: 3,
        target: Target::Prc_Refdop,
        comment: DOPOPT,
    },
    OptEntry {
        name: "pos2-armaxdelsat",
        fmt: 0,
        target: Target::Prc_Armaxdelsat,
        comment: "",
    },
    OptEntry {
        name: "pos2-varholdamb",
        fmt: 1,
        target: Target::Prc_Varholdamb,
        comment: "cyc^2",
    },
    OptEntry {
        name: "pos2-arthres5",
        fmt: 1,
        target: Target::Prc_Thresar_5,
        comment: "",
    },
    OptEntry {
        name: "pos2-arthres6",
        fmt: 1,
        target: Target::Prc_Thresar_6,
        comment: "",
    },
    OptEntry {
        name: "pos2-arminfixsats",
        fmt: 0,
        target: Target::Prc_Minfixsats,
        comment: "",
    },
    OptEntry {
        name: "pos2-armindropsats",
        fmt: 0,
        target: Target::Prc_Mindropsats,
        comment: "",
    },
    OptEntry {
        name: "pos2-arminholdsats",
        fmt: 0,
        target: Target::Prc_Minholdsats,
        comment: "",
    },
    OptEntry {
        name: "pos2-arfilter",
        fmt: 3,
        target: Target::Prc_Arfilter,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos2-gpsarmode",
        fmt: 3,
        target: Target::Prc_Gpsmodear,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos2-rejionno1",
        fmt: 1,
        target: Target::Prc_Maxinno_ext_0,
        comment: "sigma",
    },
    OptEntry {
        name: "pos2-rejionno2",
        fmt: 1,
        target: Target::Prc_Maxinno_ext_1,
        comment: "sigma",
    },
    OptEntry {
        name: "pos2-rejionno3",
        fmt: 1,
        target: Target::Prc_Maxinno_ext_2,
        comment: "sigma",
    },
    OptEntry {
        name: "pos2-rejionno4",
        fmt: 1,
        target: Target::Prc_Maxinno_ext_3,
        comment: "",
    },
    OptEntry {
        name: "pos2-rejionno5",
        fmt: 1,
        target: Target::Prc_Maxinno_ext_4,
        comment: "",
    },
    OptEntry {
        name: "pos2-rejdiffpse",
        fmt: 1,
        target: Target::Prc_Maxdiffp,
        comment: "m",
    },
    OptEntry {
        name: "pos2-poserrcnt",
        fmt: 0,
        target: Target::Prc_Poserrcnt,
        comment: "cnt",
    },
    OptEntry {
        name: "pos2-forgetion",
        fmt: 1,
        target: Target::Prc_Forgetion,
        comment: "",
    },
    OptEntry {
        name: "pos2-afgainion",
        fmt: 1,
        target: Target::Prc_Afgainion,
        comment: "",
    },
    OptEntry {
        name: "pos2-prnadpt",
        fmt: 3,
        target: Target::Prc_Prnadpt,
        comment: SWTOPT,
    },
    OptEntry {
        name: "pos2-forgetpva",
        fmt: 1,
        target: Target::Prc_Forgetpva,
        comment: "",
    },
    OptEntry {
        name: "pos2-afgainpva",
        fmt: 1,
        target: Target::Prc_Afgainpva,
        comment: "",
    },
    OptEntry {
        name: "pos2-phasshft",
        fmt: 3,
        target: Target::Prc_Phasshft,
        comment: PSHFTOPT,
    },
    OptEntry {
        name: "pos2-rectype",
        fmt: 2,
        target: Target::Prc_Rectype_1,
        comment: "",
    },
    OptEntry {
        name: "pos2-isb",
        fmt: 3,
        target: Target::Prc_Isb,
        comment: ISBOPT,
    },
    OptEntry {
        name: "out-outsingle",
        fmt: 3,
        target: Target::Prc_Outsingle,
        comment: SWTOPT,
    },
    OptEntry {
        name: "stats-eratio1",
        fmt: 1,
        target: Target::Prc_Eratio_0,
        comment: "",
    },
    OptEntry {
        name: "stats-eratio2",
        fmt: 1,
        target: Target::Prc_Eratio_1,
        comment: "",
    },
    OptEntry {
        name: "stats-eratio3",
        fmt: 1,
        target: Target::Prc_Eratio_2,
        comment: "",
    },
    OptEntry {
        name: "stats-semicodeless",
        fmt: 1,
        target: Target::Prc_Semicodeless_fact,
        comment: "",
    },
    OptEntry {
        name: "stats-errphase",
        fmt: 1,
        target: Target::Prc_Err_1,
        comment: "m",
    },
    OptEntry {
        name: "stats-errphaseel",
        fmt: 1,
        target: Target::Prc_Err_2,
        comment: "m",
    },
    OptEntry {
        name: "stats-errphasebl",
        fmt: 1,
        target: Target::Prc_Err_3,
        comment: "m/10km",
    },
    OptEntry {
        name: "stats-errdoppler",
        fmt: 1,
        target: Target::Prc_Err_4,
        comment: "Hz",
    },
    OptEntry {
        name: "stats-snrmax",
        fmt: 1,
        target: Target::Prc_Err_5,
        comment: "dBHz",
    },
    OptEntry {
        name: "stats-errsnr",
        fmt: 1,
        target: Target::Prc_Err_6,
        comment: "m",
    },
    OptEntry {
        name: "stats-erriono",
        fmt: 1,
        target: Target::Prc_Stats_erriono,
        comment: "m",
    },
    OptEntry {
        name: "stats-errtrop",
        fmt: 1,
        target: Target::Prc_Stats_errtrop,
        comment: "m",
    },
    OptEntry {
        name: "stats-stdbias",
        fmt: 1,
        target: Target::Prc_Std_0,
        comment: "m",
    },
    OptEntry {
        name: "stats-stdiono",
        fmt: 1,
        target: Target::Prc_Std_1,
        comment: "m",
    },
    OptEntry {
        name: "stats-stdtrop",
        fmt: 1,
        target: Target::Prc_Std_2,
        comment: "m",
    },
    OptEntry {
        name: "stats-prnaccelh",
        fmt: 1,
        target: Target::Prc_Prn_3,
        comment: "m/s^2",
    },
    OptEntry {
        name: "stats-prnaccelv",
        fmt: 1,
        target: Target::Prc_Prn_4,
        comment: "m/s^2",
    },
    OptEntry {
        name: "stats-prnbias",
        fmt: 1,
        target: Target::Prc_Prn_0,
        comment: "m",
    },
    OptEntry {
        name: "stats-prniono",
        fmt: 1,
        target: Target::Prc_Prn_1,
        comment: "m",
    },
    OptEntry {
        name: "stats-prntrop",
        fmt: 1,
        target: Target::Prc_Prn_2,
        comment: "m",
    },
    OptEntry {
        name: "stats-prnpos",
        fmt: 1,
        target: Target::Prc_Prn_5,
        comment: "m",
    },
    OptEntry {
        name: "stats-prndcb",
        fmt: 1,
        target: Target::Prc_Prn_6,
        comment: "m",
    },
    OptEntry {
        name: "stats-prndcb",
        fmt: 1,
        target: Target::Prc_Prn_6,
        comment: "m",
    },
    OptEntry {
        name: "stats-uraratio",
        fmt: 1,
        target: Target::Prc_Uraratio,
        comment: "",
    },
    OptEntry {
        name: "stats-clkstab",
        fmt: 1,
        target: Target::Prc_Sclkstab,
        comment: "s/s",
    },
    OptEntry {
        name: "stats-prnionomax",
        fmt: 1,
        target: Target::Prc_Prnionomax,
        comment: "m",
    },
    OptEntry {
        name: "stats-prnposith",
        fmt: 1,
        target: Target::Prc_Stats_prnposith,
        comment: "m",
    },
    OptEntry {
        name: "stats-prnpositv",
        fmt: 1,
        target: Target::Prc_Stats_prnpositv,
        comment: "m",
    },
    OptEntry {
        name: "stats-tconstiono",
        fmt: 1,
        target: Target::Prc_Stats_tconstiono,
        comment: "s",
    },
    OptEntry {
        name: "ant1-anttype",
        fmt: 2,
        target: Target::Prc_Anttype_0,
        comment: "",
    },
    OptEntry {
        name: "ant1-antdele",
        fmt: 1,
        target: Target::Prc_Antdel_0_0,
        comment: "m",
    },
    OptEntry {
        name: "ant1-antdeln",
        fmt: 1,
        target: Target::Prc_Antdel_0_1,
        comment: "m",
    },
    OptEntry {
        name: "ant1-antdelu",
        fmt: 1,
        target: Target::Prc_Antdel_0_2,
        comment: "m",
    },
    OptEntry {
        name: "ant2-anttype",
        fmt: 2,
        target: Target::Prc_Anttype_1,
        comment: "",
    },
    OptEntry {
        name: "ant2-antdele",
        fmt: 1,
        target: Target::Prc_Antdel_1_0,
        comment: "m",
    },
    OptEntry {
        name: "ant2-antdeln",
        fmt: 1,
        target: Target::Prc_Antdel_1_1,
        comment: "m",
    },
    OptEntry {
        name: "ant2-antdelu",
        fmt: 1,
        target: Target::Prc_Antdel_1_2,
        comment: "m",
    },
    OptEntry {
        name: "ant2-maxaveep",
        fmt: 0,
        target: Target::Prc_Maxaveep,
        comment: "",
    },
    OptEntry {
        name: "ant2-initrst",
        fmt: 3,
        target: Target::Prc_Initrst,
        comment: SWTOPT,
    },
    OptEntry {
        name: "misc-timeinterp",
        fmt: 3,
        target: Target::Prc_Intpref,
        comment: SWTOPT,
    },
    OptEntry {
        name: "misc-sbasatsel",
        fmt: 0,
        target: Target::Prc_Sbassatsel,
        comment: "0:all",
    },
    OptEntry {
        name: "misc-rnxopt1",
        fmt: 2,
        target: Target::Prc_Rnxopt_0,
        comment: "",
    },
    OptEntry {
        name: "misc-rnxopt2",
        fmt: 2,
        target: Target::Prc_Rnxopt_1,
        comment: "",
    },
    OptEntry {
        name: "misc-pppopt",
        fmt: 2,
        target: Target::Prc_Pppopt,
        comment: "",
    },
    OptEntry {
        name: "misc-maxobsloss",
        fmt: 1,
        target: Target::Prc_Maxobsloss_s,
        comment: "s",
    },
    OptEntry {
        name: "misc-floatcnt",
        fmt: 0,
        target: Target::Prc_Floatcnt,
        comment: "epoch",
    },
    OptEntry {
        name: "misc-rtcmopt",
        fmt: 2,
        target: Target::Prc_Rtcmopt,
        comment: "",
    },
    OptEntry {
        name: "misc-l6mrg",
        fmt: 0,
        target: Target::Prc_L6mrg,
        comment: "",
    },
    OptEntry {
        name: "misc-regularly",
        fmt: 0,
        target: Target::Prc_Regularly,
        comment: "",
    },
    OptEntry {
        name: "out-solformat",
        fmt: 3,
        target: Target::Sol_Posf,
        comment: SOLOPT,
    },
    OptEntry {
        name: "out-outhead",
        fmt: 3,
        target: Target::Sol_Outhead,
        comment: SWTOPT,
    },
    OptEntry {
        name: "out-outopt",
        fmt: 3,
        target: Target::Sol_Outopt,
        comment: SWTOPT,
    },
    OptEntry {
        name: "out-outvel",
        fmt: 3,
        target: Target::Sol_Outvel,
        comment: SWTOPT,
    },
    OptEntry {
        name: "out-timesys",
        fmt: 3,
        target: Target::Sol_Times,
        comment: TSYOPT,
    },
    OptEntry {
        name: "out-timeform",
        fmt: 3,
        target: Target::Sol_Timef,
        comment: TFTOPT,
    },
    OptEntry {
        name: "out-timendec",
        fmt: 0,
        target: Target::Sol_Timeu,
        comment: "",
    },
    OptEntry {
        name: "out-degform",
        fmt: 3,
        target: Target::Sol_Degf,
        comment: DFTOPT,
    },
    OptEntry {
        name: "out-fieldsep",
        fmt: 2,
        target: Target::Sol_Sep,
        comment: "",
    },
    OptEntry {
        name: "out-maxsolstd",
        fmt: 1,
        target: Target::Sol_Maxsolstd,
        comment: "m",
    },
    OptEntry {
        name: "out-height",
        fmt: 3,
        target: Target::Sol_Height,
        comment: HGTOPT,
    },
    OptEntry {
        name: "out-geoid",
        fmt: 3,
        target: Target::Sol_Geoid,
        comment: GEOOPT,
    },
    OptEntry {
        name: "out-solstatic",
        fmt: 3,
        target: Target::Sol_Solstatic,
        comment: STAOPT,
    },
    OptEntry {
        name: "out-nmeaintv1",
        fmt: 1,
        target: Target::Sol_Nmeaintv_0,
        comment: "s",
    },
    OptEntry {
        name: "out-nmeaintv2",
        fmt: 1,
        target: Target::Sol_Nmeaintv_1,
        comment: "s",
    },
    OptEntry {
        name: "out-clasrefid",
        fmt: 3,
        target: Target::Sol_Clasrefid,
        comment: SWTOPT,
    },
    OptEntry {
        name: "out-outstat",
        fmt: 3,
        target: Target::Sol_Sstat,
        comment: STSOPT,
    },
    OptEntry {
        name: "file-satantfile",
        fmt: 2,
        target: Target::Fil_Satantp,
        comment: "",
    },
    OptEntry {
        name: "file-rcvantfile",
        fmt: 2,
        target: Target::Fil_Rcvantp,
        comment: "",
    },
    OptEntry {
        name: "file-staposfile",
        fmt: 2,
        target: Target::Fil_Stapos,
        comment: "",
    },
    OptEntry {
        name: "file-geoidfile",
        fmt: 2,
        target: Target::Fil_Geoid,
        comment: "",
    },
    OptEntry {
        name: "file-ionofile",
        fmt: 2,
        target: Target::Fil_Iono,
        comment: "",
    },
    OptEntry {
        name: "file-dcbfile",
        fmt: 2,
        target: Target::Fil_Dcb,
        comment: "",
    },
    OptEntry {
        name: "file-eopfile",
        fmt: 2,
        target: Target::Fil_Eop,
        comment: "",
    },
    OptEntry {
        name: "file-blqfile",
        fmt: 2,
        target: Target::Fil_Blq,
        comment: "",
    },
    OptEntry {
        name: "file-elmaskfile",
        fmt: 2,
        target: Target::Fil_Elmask,
        comment: "",
    },
    OptEntry {
        name: "file-tempdir",
        fmt: 2,
        target: Target::Fil_Tempdir,
        comment: "",
    },
    OptEntry {
        name: "file-geexefile",
        fmt: 2,
        target: Target::Fil_Geexe,
        comment: "",
    },
    OptEntry {
        name: "file-solstatfile",
        fmt: 2,
        target: Target::Fil_Solstat,
        comment: "",
    },
    OptEntry {
        name: "file-tracefile",
        fmt: 2,
        target: Target::Fil_Trace,
        comment: "",
    },
    OptEntry {
        name: "file-fcbfile",
        fmt: 2,
        target: Target::Fil_Fcb,
        comment: "",
    },
    OptEntry {
        name: "file-biafile",
        fmt: 2,
        target: Target::Fil_Bia,
        comment: "",
    },
    OptEntry {
        name: "file-cssrgridfile",
        fmt: 2,
        target: Target::Fil_Grid,
        comment: "",
    },
    OptEntry {
        name: "file-isbfile",
        fmt: 2,
        target: Target::Fil_Isb,
        comment: "",
    },
    OptEntry {
        name: "file-phacycfile",
        fmt: 2,
        target: Target::Fil_Phacyc,
        comment: "",
    },
    OptEntry {
        name: "pos1-elmask",
        fmt: 1,
        target: Target::Aux_Elmask,
        comment: "deg",
    },
    OptEntry {
        name: "pos1-snrmask_L1",
        fmt: 2,
        target: Target::Aux_Snrmask_0,
        comment: "",
    },
    OptEntry {
        name: "pos1-snrmask_L2",
        fmt: 2,
        target: Target::Aux_Snrmask_1,
        comment: "",
    },
    OptEntry {
        name: "pos1-snrmask_L5",
        fmt: 2,
        target: Target::Aux_Snrmask_2,
        comment: "",
    },
    OptEntry {
        name: "pos1-exclsats",
        fmt: 2,
        target: Target::Aux_Exsats,
        comment: "prn ...",
    },
    OptEntry {
        name: "pos1-signals",
        fmt: 2,
        target: Target::Aux_Signals,
        comment: "",
    },
    OptEntry {
        name: "pos2-arelmask",
        fmt: 1,
        target: Target::Aux_Elmaskar,
        comment: "deg",
    },
    OptEntry {
        name: "pos2-elmaskhold",
        fmt: 1,
        target: Target::Aux_Elmaskhold,
        comment: "deg",
    },
    OptEntry {
        name: "ant1-postype",
        fmt: 3,
        target: Target::Aux_Antpostype_0,
        comment: POSOPT,
    },
    OptEntry {
        name: "ant1-pos1",
        fmt: 1,
        target: Target::Aux_Antpos_0_0,
        comment: "deg|m",
    },
    OptEntry {
        name: "ant1-pos2",
        fmt: 1,
        target: Target::Aux_Antpos_0_1,
        comment: "deg|m",
    },
    OptEntry {
        name: "ant1-pos3",
        fmt: 1,
        target: Target::Aux_Antpos_0_2,
        comment: "m|m",
    },
    OptEntry {
        name: "ant2-postype",
        fmt: 3,
        target: Target::Aux_Antpostype_1,
        comment: POSOPT,
    },
    OptEntry {
        name: "ant2-pos1",
        fmt: 1,
        target: Target::Aux_Antpos_1_0,
        comment: "deg|m",
    },
    OptEntry {
        name: "ant2-pos2",
        fmt: 1,
        target: Target::Aux_Antpos_1_1,
        comment: "deg|m",
    },
    OptEntry {
        name: "ant2-pos3",
        fmt: 1,
        target: Target::Aux_Antpos_1_2,
        comment: "m|m",
    },
];

pub fn entry_comment(target: Target) -> &'static str {
    SYSOPTS
        .iter()
        .find(|e| e.target == target)
        .map(|e| e.comment)
        .unwrap_or("")
}

pub fn find_entry(name: &str) -> Option<&'static OptEntry> {
    SYSOPTS.iter().find(|e| e.name == name)
}

/// fidelity: str2enum — label exact match wins, else numeric parse
pub fn parse_enum(v: &str, def: &str) -> Option<i32> {
    for item in def.split(',') {
        let mut it = item.splitn(2, ':');
        let num: i32 = it.next()?.trim().parse().ok()?;
        if let Some(label) = it.next() {
            if label.trim() == v {
                return Some(num);
            }
        }
    }
    v.parse().ok()
}

/// fidelity: enum2str inverse
pub fn enum_label(val: i32, def: &str) -> String {
    for item in def.split(',') {
        let mut it = item.splitn(2, ':');
        if let Ok(num) = it.next().unwrap_or("").trim().parse::<i32>() {
            if num == val {
                if let Some(label) = it.next() {
                    return label.trim().to_string();
                }
            }
        }
    }
    val.to_string()
}

/// set one entry from its string form — fidelity: str2opt. false on unparseable input.
/// upstream buffer capacities of the fmt-2 targets — fidelity: strcap() byte limits
fn strcap(target: Target) -> usize {
    match target {
        Target::Prc_Bds2prn
        | Target::Prc_Bds3igso
        | Target::Prc_Bdsgeo
        | Target::Prc_Pppopt
        | Target::Prc_Rtcmopt => 256,
        _ => 1024,
    }
}

fn fmt_of(target: Target) -> i32 {
    SYSOPTS
        .iter()
        .find(|e| e.target == target)
        .map(|e| e.fmt)
        .unwrap_or(0)
}

pub fn set_target(s: &mut SysOpts, target: Target, val: &str) -> bool {
    fn inner(s: &mut SysOpts, target: Target, v: &str) -> Option<()> {
        if fmt_of(target) == 2 && v.len() >= strcap(target) {
            return None;
        }
        match target {
            Target::Prc_Mode => {
                s.prcopt.mode = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Correction => {
                s.prcopt.correction = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Nf => {
                s.prcopt.nf = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Soltype => {
                s.prcopt.soltype = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Snrmask_ena_0 => {
                s.prcopt.snrmask.ena[0] = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Snrmask_ena_1 => {
                s.prcopt.snrmask.ena[1] = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Dynamics => {
                s.prcopt.dynamics = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Tidecorr => {
                s.prcopt.tidecorr = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Ionoopt => {
                s.prcopt.ionoopt = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Tropopt => {
                s.prcopt.tropopt = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Robust => {
                s.prcopt.robust = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Robustk_0 => {
                s.prcopt.robustk[0] = v.parse().ok()?;
            }
            Target::Prc_Robustk_1 => {
                s.prcopt.robustk[1] = v.parse().ok()?;
            }
            Target::Prc_Tdcp => {
                s.prcopt.tdcp = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Tdcpjump => {
                s.prcopt.tdcpjump = v.parse().ok()?;
            }
            Target::Prc_Enhanced_spp_seed => {
                s.prcopt.enhanced_spp_seed = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Sateph => {
                s.prcopt.sateph = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Posopt_0 => {
                s.prcopt.posopt[0] = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Posopt_1 => {
                s.prcopt.posopt[1] = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Posopt_2 => {
                s.prcopt.posopt[2] = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Posopt_3 => {
                s.prcopt.posopt[3] = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Posopt_4 => {
                s.prcopt.posopt[4] = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Posopt_5 => {
                s.prcopt.posopt[5] = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Navsys => {
                s.prcopt.navsys = v.parse().ok()?;
            }
            Target::Prc_Posopt_6 => {
                s.prcopt.posopt[6] = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Posopt_7 => {
                s.prcopt.posopt[7] = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Posopt_9 => {
                s.prcopt.posopt[9] = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Posopt_10 => {
                s.prcopt.posopt[10] = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Posopt_11 => {
                s.prcopt.posopt[11] = v.parse().ok()?;
            }
            Target::Prc_Posopt_12 => {
                s.prcopt.posopt[12] = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Gridsel => {
                s.prcopt.gridsel = v.parse().ok()?;
            }
            Target::Prc_Rectype_0 => {
                s.prcopt.rectype[0] = v.to_string();
            }
            Target::Prc_Modear => {
                s.prcopt.modear = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Glomodear => {
                s.prcopt.glomodear = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Bdsmodear => {
                s.prcopt.bdsmodear = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Arsys => {
                s.prcopt.arsys = v.parse().ok()?;
            }
            Target::Prc_Thresar_0 => {
                s.prcopt.thresar[0] = v.parse().ok()?;
            }
            Target::Prc_Thresar_1 => {
                s.prcopt.thresar[1] = v.parse().ok()?;
            }
            Target::Prc_Thresar_2 => {
                s.prcopt.thresar[2] = v.parse().ok()?;
            }
            Target::Prc_Thresar_3 => {
                s.prcopt.thresar[3] = v.parse().ok()?;
            }
            Target::Prc_Thresar_4 => {
                s.prcopt.thresar[4] = v.parse().ok()?;
            }
            Target::Prc_Minlock => {
                s.prcopt.minlock = v.parse().ok()?;
            }
            Target::Prc_Minfix => {
                s.prcopt.minfix = v.parse().ok()?;
            }
            Target::Prc_Armaxiter => {
                s.prcopt.armaxiter = v.parse().ok()?;
            }
            Target::Prc_Maxout => {
                s.prcopt.maxout = v.parse().ok()?;
            }
            Target::Prc_Maxtdiff => {
                s.prcopt.maxtdiff = v.parse().ok()?;
            }
            Target::Prc_Syncsol => {
                s.prcopt.syncsol = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Thresslip => {
                s.prcopt.thresslip = v.parse().ok()?;
            }
            Target::Prc_Thresdop => {
                s.prcopt.thresdop = v.parse().ok()?;
            }
            Target::Prc_Rejethres => {
                s.prcopt.rejethres = v.parse().ok()?;
            }
            Target::Prc_Rejeminsat => {
                s.prcopt.rejeminsat = v.parse().ok()?;
            }
            Target::Prc_Maxinno => {
                s.prcopt.maxinno = v.parse().ok()?;
            }
            Target::Prc_Maxinno_code => {
                s.prcopt.maxinno_code = v.parse().ok()?;
            }
            Target::Prc_Maxgdop => {
                s.prcopt.maxgdop = v.parse().ok()?;
            }
            Target::Prc_Niter => {
                s.prcopt.niter = v.parse().ok()?;
            }
            Target::Prc_Baseline_0 => {
                s.prcopt.baseline[0] = v.parse().ok()?;
            }
            Target::Prc_Baseline_1 => {
                s.prcopt.baseline[1] = v.parse().ok()?;
            }
            Target::Prc_Pppsig_0 => {
                s.prcopt.pppsig[0] = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Pppsig_1 => {
                s.prcopt.pppsig[1] = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Pppsig_2 => {
                s.prcopt.pppsig[2] = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Pppsig_3 => {
                s.prcopt.pppsig[3] = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Pppsig_4 => {
                s.prcopt.pppsig[4] = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Ionocorr => {
                s.prcopt.ionocorr = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Ign_chierr => {
                s.prcopt.ign_chierr = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Bds2bias => {
                s.prcopt.bds2bias = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Bds2prn => {
                s.prcopt.bds2prn = v.to_string();
            }
            Target::Prc_Bds3igso => {
                s.prcopt.bds3igso = v.to_string();
            }
            Target::Prc_Bdsgeo => {
                s.prcopt.bdsgeo = v.to_string();
            }
            Target::Prc_Pppsatcb => {
                s.prcopt.pppsatcb = v.parse().ok()?;
            }
            Target::Prc_Pppsatpb => {
                s.prcopt.pppsatpb = v.parse().ok()?;
            }
            Target::Prc_Unbias => {
                s.prcopt.unbias = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Clockjump => {
                s.prcopt.clockjump = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Maxbiasdt => {
                s.prcopt.maxbiasdt = v.parse().ok()?;
            }
            Target::Prc_Sattmode => {
                s.prcopt.sattmode = v.parse().ok()?;
            }
            Target::Prc_Qzsmodear => {
                s.prcopt.qzsmodear = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Alphaar => {
                s.prcopt.alphaar = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Minamb => {
                s.prcopt.minamb = v.parse().ok()?;
            }
            Target::Prc_Maxpdopar => {
                s.prcopt.maxpdopar = v.parse().ok()?;
            }
            Target::Prc_Maxpdophold => {
                s.prcopt.maxpdophold = v.parse().ok()?;
            }
            Target::Prc_Refdop => {
                s.prcopt.refdop = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Armaxdelsat => {
                s.prcopt.armaxdelsat = v.parse().ok()?;
            }
            Target::Prc_Varholdamb => {
                s.prcopt.varholdamb = v.parse().ok()?;
            }
            Target::Prc_Thresar_5 => {
                s.prcopt.thresar[5] = v.parse().ok()?;
            }
            Target::Prc_Thresar_6 => {
                s.prcopt.thresar[6] = v.parse().ok()?;
            }
            Target::Prc_Minfixsats => {
                s.prcopt.minfixsats = v.parse().ok()?;
            }
            Target::Prc_Mindropsats => {
                s.prcopt.mindropsats = v.parse().ok()?;
            }
            Target::Prc_Minholdsats => {
                s.prcopt.minholdsats = v.parse().ok()?;
            }
            Target::Prc_Arfilter => {
                s.prcopt.arfilter = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Gpsmodear => {
                s.prcopt.gpsmodear = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Maxinno_ext_0 => {
                s.prcopt.maxinno_ext[0] = v.parse().ok()?;
            }
            Target::Prc_Maxinno_ext_1 => {
                s.prcopt.maxinno_ext[1] = v.parse().ok()?;
            }
            Target::Prc_Maxinno_ext_2 => {
                s.prcopt.maxinno_ext[2] = v.parse().ok()?;
            }
            Target::Prc_Maxinno_ext_3 => {
                s.prcopt.maxinno_ext[3] = v.parse().ok()?;
            }
            Target::Prc_Maxinno_ext_4 => {
                s.prcopt.maxinno_ext[4] = v.parse().ok()?;
            }
            Target::Prc_Maxdiffp => {
                s.prcopt.maxdiffp = v.parse().ok()?;
            }
            Target::Prc_Poserrcnt => {
                s.prcopt.poserrcnt = v.parse().ok()?;
            }
            Target::Prc_Forgetion => {
                s.prcopt.forgetion = v.parse().ok()?;
            }
            Target::Prc_Afgainion => {
                s.prcopt.afgainion = v.parse().ok()?;
            }
            Target::Prc_Prnadpt => {
                s.prcopt.prnadpt = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Forgetpva => {
                s.prcopt.forgetpva = v.parse().ok()?;
            }
            Target::Prc_Afgainpva => {
                s.prcopt.afgainpva = v.parse().ok()?;
            }
            Target::Prc_Phasshft => {
                s.prcopt.phasshft = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Rectype_1 => {
                s.prcopt.rectype[1] = v.to_string();
            }
            Target::Prc_Isb => {
                s.prcopt.isb = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Outsingle => {
                s.prcopt.outsingle = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Eratio_0 => {
                s.prcopt.eratio[0] = v.parse().ok()?;
            }
            Target::Prc_Eratio_1 => {
                s.prcopt.eratio[1] = v.parse().ok()?;
            }
            Target::Prc_Eratio_2 => {
                s.prcopt.eratio[2] = v.parse().ok()?;
            }
            Target::Prc_Semicodeless_fact => {
                s.prcopt.semicodeless_fact = v.parse().ok()?;
            }
            Target::Prc_Err_1 => {
                s.prcopt.err[1] = v.parse().ok()?;
            }
            Target::Prc_Err_2 => {
                s.prcopt.err[2] = v.parse().ok()?;
            }
            Target::Prc_Err_3 => {
                s.prcopt.err[3] = v.parse().ok()?;
            }
            Target::Prc_Err_4 => {
                s.prcopt.err[4] = v.parse().ok()?;
            }
            Target::Prc_Err_5 => {
                s.prcopt.err[5] = v.parse().ok()?;
            }
            Target::Prc_Err_6 => {
                s.prcopt.err[6] = v.parse().ok()?;
            }
            Target::Prc_Stats_erriono => {
                s.prcopt.stats_erriono = v.parse().ok()?;
            }
            Target::Prc_Stats_errtrop => {
                s.prcopt.stats_errtrop = v.parse().ok()?;
            }
            Target::Prc_Std_0 => {
                s.prcopt.std[0] = v.parse().ok()?;
            }
            Target::Prc_Std_1 => {
                s.prcopt.std[1] = v.parse().ok()?;
            }
            Target::Prc_Std_2 => {
                s.prcopt.std[2] = v.parse().ok()?;
            }
            Target::Prc_Prn_3 => {
                s.prcopt.prn[3] = v.parse().ok()?;
            }
            Target::Prc_Prn_4 => {
                s.prcopt.prn[4] = v.parse().ok()?;
            }
            Target::Prc_Prn_0 => {
                s.prcopt.prn[0] = v.parse().ok()?;
            }
            Target::Prc_Prn_1 => {
                s.prcopt.prn[1] = v.parse().ok()?;
            }
            Target::Prc_Prn_2 => {
                s.prcopt.prn[2] = v.parse().ok()?;
            }
            Target::Prc_Prn_5 => {
                s.prcopt.prn[5] = v.parse().ok()?;
            }
            Target::Prc_Prn_6 => {
                s.prcopt.prn[6] = v.parse().ok()?;
            }
            Target::Prc_Uraratio => {
                s.prcopt.uraratio = v.parse().ok()?;
            }
            Target::Prc_Sclkstab => {
                s.prcopt.sclkstab = v.parse().ok()?;
            }
            Target::Prc_Prnionomax => {
                s.prcopt.prnionomax = v.parse().ok()?;
            }
            Target::Prc_Stats_prnposith => {
                s.prcopt.stats_prnposith = v.parse().ok()?;
            }
            Target::Prc_Stats_prnpositv => {
                s.prcopt.stats_prnpositv = v.parse().ok()?;
            }
            Target::Prc_Stats_tconstiono => {
                s.prcopt.stats_tconstiono = v.parse().ok()?;
            }
            Target::Prc_Anttype_0 => {
                s.prcopt.anttype[0] = v.to_string();
            }
            Target::Prc_Antdel_0_0 => {
                s.prcopt.antdel[0][0] = v.parse().ok()?;
            }
            Target::Prc_Antdel_0_1 => {
                s.prcopt.antdel[0][1] = v.parse().ok()?;
            }
            Target::Prc_Antdel_0_2 => {
                s.prcopt.antdel[0][2] = v.parse().ok()?;
            }
            Target::Prc_Anttype_1 => {
                s.prcopt.anttype[1] = v.to_string();
            }
            Target::Prc_Antdel_1_0 => {
                s.prcopt.antdel[1][0] = v.parse().ok()?;
            }
            Target::Prc_Antdel_1_1 => {
                s.prcopt.antdel[1][1] = v.parse().ok()?;
            }
            Target::Prc_Antdel_1_2 => {
                s.prcopt.antdel[1][2] = v.parse().ok()?;
            }
            Target::Prc_Maxaveep => {
                s.prcopt.maxaveep = v.parse().ok()?;
            }
            Target::Prc_Initrst => {
                s.prcopt.initrst = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Intpref => {
                s.prcopt.intpref = parse_enum(v, entry_comment(target))?;
            }
            Target::Prc_Sbassatsel => {
                s.prcopt.sbassatsel = v.parse().ok()?;
            }
            Target::Prc_Rnxopt_0 => {
                s.prcopt.rnxopt[0] = v.to_string();
            }
            Target::Prc_Rnxopt_1 => {
                s.prcopt.rnxopt[1] = v.to_string();
            }
            Target::Prc_Pppopt => {
                s.prcopt.pppopt = v.to_string();
            }
            Target::Prc_Maxobsloss_s => {
                s.prcopt.maxobsloss_s = v.parse().ok()?;
            }
            Target::Prc_Floatcnt => {
                s.prcopt.floatcnt = v.parse().ok()?;
            }
            Target::Prc_Rtcmopt => {
                s.prcopt.rtcmopt = v.to_string();
            }
            Target::Prc_L6mrg => {
                s.prcopt.l6mrg = v.parse().ok()?;
            }
            Target::Prc_Regularly => {
                s.prcopt.regularly = v.parse().ok()?;
            }
            Target::Sol_Posf => {
                s.solopt.posf = parse_enum(v, entry_comment(target))?;
            }
            Target::Sol_Outhead => {
                s.solopt.outhead = parse_enum(v, entry_comment(target))?;
            }
            Target::Sol_Outopt => {
                s.solopt.outopt = parse_enum(v, entry_comment(target))?;
            }
            Target::Sol_Outvel => {
                s.solopt.outvel = parse_enum(v, entry_comment(target))?;
            }
            Target::Sol_Times => {
                s.solopt.times = parse_enum(v, entry_comment(target))?;
            }
            Target::Sol_Timef => {
                s.solopt.timef = parse_enum(v, entry_comment(target))?;
            }
            Target::Sol_Timeu => {
                s.solopt.timeu = v.parse().ok()?;
            }
            Target::Sol_Degf => {
                s.solopt.degf = parse_enum(v, entry_comment(target))?;
            }
            Target::Sol_Sep => {
                s.solopt.sep = v.to_string();
            }
            Target::Sol_Maxsolstd => {
                s.solopt.maxsolstd = v.parse().ok()?;
            }
            Target::Sol_Height => {
                s.solopt.height = parse_enum(v, entry_comment(target))?;
            }
            Target::Sol_Geoid => {
                s.solopt.geoid = parse_enum(v, entry_comment(target))?;
            }
            Target::Sol_Solstatic => {
                s.solopt.solstatic = parse_enum(v, entry_comment(target))?;
            }
            Target::Sol_Nmeaintv_0 => {
                s.solopt.nmeaintv[0] = v.parse().ok()?;
            }
            Target::Sol_Nmeaintv_1 => {
                s.solopt.nmeaintv[1] = v.parse().ok()?;
            }
            Target::Sol_Clasrefid => {
                s.solopt.clasrefid = parse_enum(v, entry_comment(target))?;
            }
            Target::Sol_Sstat => {
                s.solopt.sstat = parse_enum(v, entry_comment(target))?;
            }
            Target::Fil_Satantp => {
                s.filopt.satantp = v.to_string();
            }
            Target::Fil_Rcvantp => {
                s.filopt.rcvantp = v.to_string();
            }
            Target::Fil_Stapos => {
                s.filopt.stapos = v.to_string();
            }
            Target::Fil_Geoid => {
                s.filopt.geoid = v.to_string();
            }
            Target::Fil_Iono => {
                s.filopt.iono = v.to_string();
            }
            Target::Fil_Dcb => {
                s.filopt.dcb = v.to_string();
            }
            Target::Fil_Eop => {
                s.filopt.eop = v.to_string();
            }
            Target::Fil_Blq => {
                s.filopt.blq = v.to_string();
            }
            Target::Fil_Elmask => {
                s.filopt.elmask = v.to_string();
            }
            Target::Fil_Tempdir => {
                s.filopt.tempdir = v.to_string();
            }
            Target::Fil_Geexe => {
                s.filopt.geexe = v.to_string();
            }
            Target::Fil_Solstat => {
                s.filopt.solstat = v.to_string();
            }
            Target::Fil_Trace => {
                s.filopt.trace = v.to_string();
            }
            Target::Fil_Fcb => {
                s.filopt.fcb = v.to_string();
            }
            Target::Fil_Bia => {
                s.filopt.bia = v.to_string();
            }
            Target::Fil_Grid => {
                s.filopt.grid = v.to_string();
            }
            Target::Fil_Isb => {
                s.filopt.isb = v.to_string();
            }
            Target::Fil_Phacyc => {
                s.filopt.phacyc = v.to_string();
            }
            Target::Aux_Elmask => {
                s.aux.elmask_deg = v.parse().ok()?;
            }
            Target::Aux_Snrmask_0 => {
                s.aux.snrmask_str[0] = v.to_string();
            }
            Target::Aux_Snrmask_1 => {
                s.aux.snrmask_str[1] = v.to_string();
            }
            Target::Aux_Snrmask_2 => {
                s.aux.snrmask_str[2] = v.to_string();
            }
            Target::Aux_Exsats => {
                s.aux.exsats_str = v.to_string();
            }
            Target::Aux_Signals => {
                s.aux.signals_str = v.to_string();
            }
            Target::Aux_Elmaskar => {
                s.aux.elmaskar_deg = v.parse().ok()?;
            }
            Target::Aux_Elmaskhold => {
                s.aux.elmaskhold_deg = v.parse().ok()?;
            }
            Target::Aux_Antpostype_0 => {
                s.aux.antpostype[0] = parse_enum(v, entry_comment(target))?;
            }
            Target::Aux_Antpos_0_0 => {
                s.aux.antpos[0][0] = v.parse().ok()?;
            }
            Target::Aux_Antpos_0_1 => {
                s.aux.antpos[0][1] = v.parse().ok()?;
            }
            Target::Aux_Antpos_0_2 => {
                s.aux.antpos[0][2] = v.parse().ok()?;
            }
            Target::Aux_Antpostype_1 => {
                s.aux.antpostype[1] = parse_enum(v, entry_comment(target))?;
            }
            Target::Aux_Antpos_1_0 => {
                s.aux.antpos[1][0] = v.parse().ok()?;
            }
            Target::Aux_Antpos_1_1 => {
                s.aux.antpos[1][1] = v.parse().ok()?;
            }
            Target::Aux_Antpos_1_2 => {
                s.aux.antpos[1][2] = v.parse().ok()?;
            }
        }
        Some(())
    }
    // fidelity: bds2prn_given — set only when the value parses (after the cap check)
    let ok = inner(s, target, val.trim()).is_some();
    if ok && target == Target::Prc_Bds2prn {
        s.prcopt.bds2prn_set = 1;
    }
    ok
}

/// format one entry back to string — fidelity: opt2str
pub fn get_target(s: &SysOpts, target: Target) -> String {
    match target {
        Target::Prc_Mode => enum_label(s.prcopt.mode, entry_comment(target)),
        Target::Prc_Correction => enum_label(s.prcopt.correction, entry_comment(target)),
        Target::Prc_Nf => enum_label(s.prcopt.nf, entry_comment(target)),
        Target::Prc_Soltype => enum_label(s.prcopt.soltype, entry_comment(target)),
        Target::Prc_Snrmask_ena_0 => enum_label(s.prcopt.snrmask.ena[0], entry_comment(target)),
        Target::Prc_Snrmask_ena_1 => enum_label(s.prcopt.snrmask.ena[1], entry_comment(target)),
        Target::Prc_Dynamics => enum_label(s.prcopt.dynamics, entry_comment(target)),
        Target::Prc_Tidecorr => enum_label(s.prcopt.tidecorr, entry_comment(target)),
        Target::Prc_Ionoopt => enum_label(s.prcopt.ionoopt, entry_comment(target)),
        Target::Prc_Tropopt => enum_label(s.prcopt.tropopt, entry_comment(target)),
        Target::Prc_Robust => enum_label(s.prcopt.robust, entry_comment(target)),
        Target::Prc_Robustk_0 => (s.prcopt.robustk[0]).to_string(),
        Target::Prc_Robustk_1 => (s.prcopt.robustk[1]).to_string(),
        Target::Prc_Tdcp => enum_label(s.prcopt.tdcp, entry_comment(target)),
        Target::Prc_Tdcpjump => (s.prcopt.tdcpjump).to_string(),
        Target::Prc_Enhanced_spp_seed => {
            enum_label(s.prcopt.enhanced_spp_seed, entry_comment(target))
        }
        Target::Prc_Sateph => enum_label(s.prcopt.sateph, entry_comment(target)),
        Target::Prc_Posopt_0 => enum_label(s.prcopt.posopt[0], entry_comment(target)),
        Target::Prc_Posopt_1 => enum_label(s.prcopt.posopt[1], entry_comment(target)),
        Target::Prc_Posopt_2 => enum_label(s.prcopt.posopt[2], entry_comment(target)),
        Target::Prc_Posopt_3 => enum_label(s.prcopt.posopt[3], entry_comment(target)),
        Target::Prc_Posopt_4 => enum_label(s.prcopt.posopt[4], entry_comment(target)),
        Target::Prc_Posopt_5 => enum_label(s.prcopt.posopt[5], entry_comment(target)),
        Target::Prc_Navsys => (s.prcopt.navsys).to_string(),
        Target::Prc_Posopt_6 => enum_label(s.prcopt.posopt[6], entry_comment(target)),
        Target::Prc_Posopt_7 => enum_label(s.prcopt.posopt[7], entry_comment(target)),
        Target::Prc_Posopt_9 => enum_label(s.prcopt.posopt[9], entry_comment(target)),
        Target::Prc_Posopt_10 => enum_label(s.prcopt.posopt[10], entry_comment(target)),
        Target::Prc_Posopt_11 => (s.prcopt.posopt[11]).to_string(),
        Target::Prc_Posopt_12 => enum_label(s.prcopt.posopt[12], entry_comment(target)),
        Target::Prc_Gridsel => (s.prcopt.gridsel).to_string(),
        Target::Prc_Rectype_0 => (s.prcopt.rectype[0]).clone(),
        Target::Prc_Modear => enum_label(s.prcopt.modear, entry_comment(target)),
        Target::Prc_Glomodear => enum_label(s.prcopt.glomodear, entry_comment(target)),
        Target::Prc_Bdsmodear => enum_label(s.prcopt.bdsmodear, entry_comment(target)),
        Target::Prc_Arsys => (s.prcopt.arsys).to_string(),
        Target::Prc_Thresar_0 => (s.prcopt.thresar[0]).to_string(),
        Target::Prc_Thresar_1 => (s.prcopt.thresar[1]).to_string(),
        Target::Prc_Thresar_2 => (s.prcopt.thresar[2]).to_string(),
        Target::Prc_Thresar_3 => (s.prcopt.thresar[3]).to_string(),
        Target::Prc_Thresar_4 => (s.prcopt.thresar[4]).to_string(),
        Target::Prc_Minlock => (s.prcopt.minlock).to_string(),
        Target::Prc_Minfix => (s.prcopt.minfix).to_string(),
        Target::Prc_Armaxiter => (s.prcopt.armaxiter).to_string(),
        Target::Prc_Maxout => (s.prcopt.maxout).to_string(),
        Target::Prc_Maxtdiff => (s.prcopt.maxtdiff).to_string(),
        Target::Prc_Syncsol => enum_label(s.prcopt.syncsol, entry_comment(target)),
        Target::Prc_Thresslip => (s.prcopt.thresslip).to_string(),
        Target::Prc_Thresdop => (s.prcopt.thresdop).to_string(),
        Target::Prc_Rejethres => (s.prcopt.rejethres).to_string(),
        Target::Prc_Rejeminsat => (s.prcopt.rejeminsat).to_string(),
        Target::Prc_Maxinno => (s.prcopt.maxinno).to_string(),
        Target::Prc_Maxinno_code => (s.prcopt.maxinno_code).to_string(),
        Target::Prc_Maxgdop => (s.prcopt.maxgdop).to_string(),
        Target::Prc_Niter => (s.prcopt.niter).to_string(),
        Target::Prc_Baseline_0 => (s.prcopt.baseline[0]).to_string(),
        Target::Prc_Baseline_1 => (s.prcopt.baseline[1]).to_string(),
        Target::Prc_Pppsig_0 => enum_label(s.prcopt.pppsig[0], entry_comment(target)),
        Target::Prc_Pppsig_1 => enum_label(s.prcopt.pppsig[1], entry_comment(target)),
        Target::Prc_Pppsig_2 => enum_label(s.prcopt.pppsig[2], entry_comment(target)),
        Target::Prc_Pppsig_3 => enum_label(s.prcopt.pppsig[3], entry_comment(target)),
        Target::Prc_Pppsig_4 => enum_label(s.prcopt.pppsig[4], entry_comment(target)),
        Target::Prc_Ionocorr => enum_label(s.prcopt.ionocorr, entry_comment(target)),
        Target::Prc_Ign_chierr => enum_label(s.prcopt.ign_chierr, entry_comment(target)),
        Target::Prc_Bds2bias => enum_label(s.prcopt.bds2bias, entry_comment(target)),
        Target::Prc_Bds2prn => (s.prcopt.bds2prn).clone(),
        Target::Prc_Bds3igso => (s.prcopt.bds3igso).clone(),
        Target::Prc_Bdsgeo => (s.prcopt.bdsgeo).clone(),
        Target::Prc_Pppsatcb => (s.prcopt.pppsatcb).to_string(),
        Target::Prc_Pppsatpb => (s.prcopt.pppsatpb).to_string(),
        Target::Prc_Unbias => enum_label(s.prcopt.unbias, entry_comment(target)),
        Target::Prc_Clockjump => enum_label(s.prcopt.clockjump, entry_comment(target)),
        Target::Prc_Maxbiasdt => (s.prcopt.maxbiasdt).to_string(),
        Target::Prc_Sattmode => (s.prcopt.sattmode).to_string(),
        Target::Prc_Qzsmodear => enum_label(s.prcopt.qzsmodear, entry_comment(target)),
        Target::Prc_Alphaar => enum_label(s.prcopt.alphaar, entry_comment(target)),
        Target::Prc_Minamb => (s.prcopt.minamb).to_string(),
        Target::Prc_Maxpdopar => (s.prcopt.maxpdopar).to_string(),
        Target::Prc_Maxpdophold => (s.prcopt.maxpdophold).to_string(),
        Target::Prc_Refdop => enum_label(s.prcopt.refdop, entry_comment(target)),
        Target::Prc_Armaxdelsat => (s.prcopt.armaxdelsat).to_string(),
        Target::Prc_Varholdamb => (s.prcopt.varholdamb).to_string(),
        Target::Prc_Thresar_5 => (s.prcopt.thresar[5]).to_string(),
        Target::Prc_Thresar_6 => (s.prcopt.thresar[6]).to_string(),
        Target::Prc_Minfixsats => (s.prcopt.minfixsats).to_string(),
        Target::Prc_Mindropsats => (s.prcopt.mindropsats).to_string(),
        Target::Prc_Minholdsats => (s.prcopt.minholdsats).to_string(),
        Target::Prc_Arfilter => enum_label(s.prcopt.arfilter, entry_comment(target)),
        Target::Prc_Gpsmodear => enum_label(s.prcopt.gpsmodear, entry_comment(target)),
        Target::Prc_Maxinno_ext_0 => (s.prcopt.maxinno_ext[0]).to_string(),
        Target::Prc_Maxinno_ext_1 => (s.prcopt.maxinno_ext[1]).to_string(),
        Target::Prc_Maxinno_ext_2 => (s.prcopt.maxinno_ext[2]).to_string(),
        Target::Prc_Maxinno_ext_3 => (s.prcopt.maxinno_ext[3]).to_string(),
        Target::Prc_Maxinno_ext_4 => (s.prcopt.maxinno_ext[4]).to_string(),
        Target::Prc_Maxdiffp => (s.prcopt.maxdiffp).to_string(),
        Target::Prc_Poserrcnt => (s.prcopt.poserrcnt).to_string(),
        Target::Prc_Forgetion => (s.prcopt.forgetion).to_string(),
        Target::Prc_Afgainion => (s.prcopt.afgainion).to_string(),
        Target::Prc_Prnadpt => enum_label(s.prcopt.prnadpt, entry_comment(target)),
        Target::Prc_Forgetpva => (s.prcopt.forgetpva).to_string(),
        Target::Prc_Afgainpva => (s.prcopt.afgainpva).to_string(),
        Target::Prc_Phasshft => enum_label(s.prcopt.phasshft, entry_comment(target)),
        Target::Prc_Rectype_1 => (s.prcopt.rectype[1]).clone(),
        Target::Prc_Isb => enum_label(s.prcopt.isb, entry_comment(target)),
        Target::Prc_Outsingle => enum_label(s.prcopt.outsingle, entry_comment(target)),
        Target::Prc_Eratio_0 => (s.prcopt.eratio[0]).to_string(),
        Target::Prc_Eratio_1 => (s.prcopt.eratio[1]).to_string(),
        Target::Prc_Eratio_2 => (s.prcopt.eratio[2]).to_string(),
        Target::Prc_Semicodeless_fact => (s.prcopt.semicodeless_fact).to_string(),
        Target::Prc_Err_1 => (s.prcopt.err[1]).to_string(),
        Target::Prc_Err_2 => (s.prcopt.err[2]).to_string(),
        Target::Prc_Err_3 => (s.prcopt.err[3]).to_string(),
        Target::Prc_Err_4 => (s.prcopt.err[4]).to_string(),
        Target::Prc_Err_5 => (s.prcopt.err[5]).to_string(),
        Target::Prc_Err_6 => (s.prcopt.err[6]).to_string(),
        Target::Prc_Stats_erriono => (s.prcopt.stats_erriono).to_string(),
        Target::Prc_Stats_errtrop => (s.prcopt.stats_errtrop).to_string(),
        Target::Prc_Std_0 => (s.prcopt.std[0]).to_string(),
        Target::Prc_Std_1 => (s.prcopt.std[1]).to_string(),
        Target::Prc_Std_2 => (s.prcopt.std[2]).to_string(),
        Target::Prc_Prn_3 => (s.prcopt.prn[3]).to_string(),
        Target::Prc_Prn_4 => (s.prcopt.prn[4]).to_string(),
        Target::Prc_Prn_0 => (s.prcopt.prn[0]).to_string(),
        Target::Prc_Prn_1 => (s.prcopt.prn[1]).to_string(),
        Target::Prc_Prn_2 => (s.prcopt.prn[2]).to_string(),
        Target::Prc_Prn_5 => (s.prcopt.prn[5]).to_string(),
        Target::Prc_Prn_6 => (s.prcopt.prn[6]).to_string(),
        Target::Prc_Uraratio => (s.prcopt.uraratio).to_string(),
        Target::Prc_Sclkstab => (s.prcopt.sclkstab).to_string(),
        Target::Prc_Prnionomax => (s.prcopt.prnionomax).to_string(),
        Target::Prc_Stats_prnposith => (s.prcopt.stats_prnposith).to_string(),
        Target::Prc_Stats_prnpositv => (s.prcopt.stats_prnpositv).to_string(),
        Target::Prc_Stats_tconstiono => (s.prcopt.stats_tconstiono).to_string(),
        Target::Prc_Anttype_0 => (s.prcopt.anttype[0]).clone(),
        Target::Prc_Antdel_0_0 => (s.prcopt.antdel[0][0]).to_string(),
        Target::Prc_Antdel_0_1 => (s.prcopt.antdel[0][1]).to_string(),
        Target::Prc_Antdel_0_2 => (s.prcopt.antdel[0][2]).to_string(),
        Target::Prc_Anttype_1 => (s.prcopt.anttype[1]).clone(),
        Target::Prc_Antdel_1_0 => (s.prcopt.antdel[1][0]).to_string(),
        Target::Prc_Antdel_1_1 => (s.prcopt.antdel[1][1]).to_string(),
        Target::Prc_Antdel_1_2 => (s.prcopt.antdel[1][2]).to_string(),
        Target::Prc_Maxaveep => (s.prcopt.maxaveep).to_string(),
        Target::Prc_Initrst => enum_label(s.prcopt.initrst, entry_comment(target)),
        Target::Prc_Intpref => enum_label(s.prcopt.intpref, entry_comment(target)),
        Target::Prc_Sbassatsel => (s.prcopt.sbassatsel).to_string(),
        Target::Prc_Rnxopt_0 => (s.prcopt.rnxopt[0]).clone(),
        Target::Prc_Rnxopt_1 => (s.prcopt.rnxopt[1]).clone(),
        Target::Prc_Pppopt => (s.prcopt.pppopt).clone(),
        Target::Prc_Maxobsloss_s => (s.prcopt.maxobsloss_s).to_string(),
        Target::Prc_Floatcnt => (s.prcopt.floatcnt).to_string(),
        Target::Prc_Rtcmopt => (s.prcopt.rtcmopt).clone(),
        Target::Prc_L6mrg => (s.prcopt.l6mrg).to_string(),
        Target::Prc_Regularly => (s.prcopt.regularly).to_string(),
        Target::Sol_Posf => enum_label(s.solopt.posf, entry_comment(target)),
        Target::Sol_Outhead => enum_label(s.solopt.outhead, entry_comment(target)),
        Target::Sol_Outopt => enum_label(s.solopt.outopt, entry_comment(target)),
        Target::Sol_Outvel => enum_label(s.solopt.outvel, entry_comment(target)),
        Target::Sol_Times => enum_label(s.solopt.times, entry_comment(target)),
        Target::Sol_Timef => enum_label(s.solopt.timef, entry_comment(target)),
        Target::Sol_Timeu => (s.solopt.timeu).to_string(),
        Target::Sol_Degf => enum_label(s.solopt.degf, entry_comment(target)),
        Target::Sol_Sep => (s.solopt.sep).clone(),
        Target::Sol_Maxsolstd => (s.solopt.maxsolstd).to_string(),
        Target::Sol_Height => enum_label(s.solopt.height, entry_comment(target)),
        Target::Sol_Geoid => enum_label(s.solopt.geoid, entry_comment(target)),
        Target::Sol_Solstatic => enum_label(s.solopt.solstatic, entry_comment(target)),
        Target::Sol_Nmeaintv_0 => (s.solopt.nmeaintv[0]).to_string(),
        Target::Sol_Nmeaintv_1 => (s.solopt.nmeaintv[1]).to_string(),
        Target::Sol_Clasrefid => enum_label(s.solopt.clasrefid, entry_comment(target)),
        Target::Sol_Sstat => enum_label(s.solopt.sstat, entry_comment(target)),
        Target::Fil_Satantp => (s.filopt.satantp).clone(),
        Target::Fil_Rcvantp => (s.filopt.rcvantp).clone(),
        Target::Fil_Stapos => (s.filopt.stapos).clone(),
        Target::Fil_Geoid => (s.filopt.geoid).clone(),
        Target::Fil_Iono => (s.filopt.iono).clone(),
        Target::Fil_Dcb => (s.filopt.dcb).clone(),
        Target::Fil_Eop => (s.filopt.eop).clone(),
        Target::Fil_Blq => (s.filopt.blq).clone(),
        Target::Fil_Elmask => (s.filopt.elmask).clone(),
        Target::Fil_Tempdir => (s.filopt.tempdir).clone(),
        Target::Fil_Geexe => (s.filopt.geexe).clone(),
        Target::Fil_Solstat => (s.filopt.solstat).clone(),
        Target::Fil_Trace => (s.filopt.trace).clone(),
        Target::Fil_Fcb => (s.filopt.fcb).clone(),
        Target::Fil_Bia => (s.filopt.bia).clone(),
        Target::Fil_Grid => (s.filopt.grid).clone(),
        Target::Fil_Isb => (s.filopt.isb).clone(),
        Target::Fil_Phacyc => (s.filopt.phacyc).clone(),
        Target::Aux_Elmask => (s.aux.elmask_deg).to_string(),
        Target::Aux_Snrmask_0 => (s.aux.snrmask_str[0]).clone(),
        Target::Aux_Snrmask_1 => (s.aux.snrmask_str[1]).clone(),
        Target::Aux_Snrmask_2 => (s.aux.snrmask_str[2]).clone(),
        Target::Aux_Exsats => (s.aux.exsats_str).clone(),
        Target::Aux_Signals => (s.aux.signals_str).clone(),
        Target::Aux_Elmaskar => (s.aux.elmaskar_deg).to_string(),
        Target::Aux_Elmaskhold => (s.aux.elmaskhold_deg).to_string(),
        Target::Aux_Antpostype_0 => enum_label(s.aux.antpostype[0], entry_comment(target)),
        Target::Aux_Antpos_0_0 => (s.aux.antpos[0][0]).to_string(),
        Target::Aux_Antpos_0_1 => (s.aux.antpos[0][1]).to_string(),
        Target::Aux_Antpos_0_2 => (s.aux.antpos[0][2]).to_string(),
        Target::Aux_Antpostype_1 => enum_label(s.aux.antpostype[1], entry_comment(target)),
        Target::Aux_Antpos_1_0 => (s.aux.antpos[1][0]).to_string(),
        Target::Aux_Antpos_1_1 => (s.aux.antpos[1][1]).to_string(),
        Target::Aux_Antpos_1_2 => (s.aux.antpos[1][2]).to_string(),
    }
}
/// fidelity: buff2sysopts — staged-aux conversion into the effective options
pub fn finalize(s: &mut SysOpts) {
    for row in 0..3 {
        for bin in 0..9 {
            s.prcopt.snrmask.mask[row][bin] = 0.0;
        }
        for (bin, tok) in s.aux.snrmask_str[row]
            .split(',')
            .map(str::trim)
            .filter(|tok| !tok.is_empty())
            .enumerate()
        {
            if bin >= 9 {
                break;
            }
            s.prcopt.snrmask.mask[row][bin] = tok.parse().unwrap_or(0.0);
        }
    }
    s.prcopt.elmin = s.aux.elmask_deg.to_radians();
    s.prcopt.elmaskar = s.aux.elmaskar_deg.to_radians();
    s.prcopt.elmaskhold = s.aux.elmaskhold_deg.to_radians();
    for i in 0..2 {
        match s.aux.antpostype[i] {
            0 => {
                let pos = [
                    s.aux.antpos[i][0].to_radians(),
                    s.aux.antpos[i][1].to_radians(),
                    s.aux.antpos[i][2],
                ];
                if i == 0 {
                    s.prcopt.rovpos = 0;
                    s.prcopt.ru = mrtk_core::coord::pos2ecef(&pos);
                } else {
                    s.prcopt.refpos = 0;
                    s.prcopt.rb = mrtk_core::coord::pos2ecef(&pos);
                }
            }
            1 => {
                if i == 0 {
                    s.prcopt.rovpos = 0;
                    s.prcopt.ru = s.aux.antpos[i];
                } else {
                    s.prcopt.refpos = 0;
                    s.prcopt.rb = s.aux.antpos[i];
                }
            }
            t => {
                if i == 0 {
                    s.prcopt.rovpos = t - 1;
                } else {
                    s.prcopt.refpos = t - 1;
                }
            }
        }
    }
    for x in s.prcopt.exsats.iter_mut() {
        *x = 0;
    }
    if !s.aux.exsats_str.is_empty() {
        for tok in s.aux.exsats_str.split_whitespace() {
            let (inc, id) = if let Some(rest) = tok.strip_prefix('+') {
                (true, rest)
            } else {
                (false, tok)
            };
            if let Some(sat) = satid2no(id) {
                if (1..=231).contains(&sat) {
                    s.prcopt.exsats[(sat - 1) as usize] = if inc { 2 } else { 1 };
                }
            }
        }
    }
    // explicit signal configuration — fidelity: buff2sysopts signals tail: comma-split,
    // trim, sigcfg parse; nf = max signal count when it fits NFREQ(=3)
    if !s.aux.signals_str.is_empty() {
        let sigs: Vec<&str> = s
            .aux
            .signals_str
            .split(',')
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .collect();
        if !sigs.is_empty() {
            if let Ok((cfg, nf)) = mrtk_io::sigplan::sigcfg_from_signals(&sigs) {
                if nf > 0 && nf <= 3 {
                    s.prcopt.sigcfg = cfg;
                    s.prcopt.sigcfg_set = 1;
                    s.prcopt.nf = nf as i32;
                }
            }
        }
    }
}

/// satellite id string → number — fidelity: satid2no minimal
pub fn satid2no(id: &str) -> Option<i32> {
    if id.len() < 3 {
        return None;
    }
    let (sys, prn) = id.split_at(1);
    let prn: i32 = prn.parse().ok()?;
    let (minp, maxp, base) = match sys {
        "G" => (1, 32, 0),
        "R" => (1, 27, 32),
        "E" => (1, 36, 32 + 27),
        "J" => (193, 202, 32 + 27 + 36),
        "C" => (1, 63, 32 + 27 + 36 + 10),
        "I" => (1, 14, 32 + 27 + 36 + 10 + 63),
        "S" => (120, 158, 32 + 27 + 36 + 10 + 63 + 14),
        _ => return None,
    };
    if !(minp..=maxp).contains(&prn) {
        return None;
    }
    Some(base + prn - minp + 1)
}

pub const MRTK_OBSDEF_PPPSIG: i32 = 0x1;
pub const MRTK_OBSDEF_NF_SET: i32 = 0x4;

/// fidelity: mrtk_apply_obsdef — builds opt.sigplan: default layout, sigcfg or pppsig
/// applied, claslib layout for the CLAS engines (mode decides, #606), nf follows the
/// highest slot 0-2 the listed bands occupy there, auto frequency pairs resolved
pub fn apply_obsdef(opt: &mut crate::types::PrcOpt, flags: i32) -> Vec<String> {
    use mrtk_io::sigplan::*;
    let mut infos: Vec<String> = Vec::new();
    const PMODE_PPP_RTK: i32 = 9;
    const PMODE_VRS_RTK: i32 = 12;
    const CORR_IGS: i32 = 1;
    let clas = opt.mode == PMODE_PPP_RTK || opt.mode == PMODE_VRS_RTK;
    let clas_sys = [SYS_GPS, SYS_GAL, SYS_QZS];
    let clas_idx = [0usize, 2, 3];

    opt.sigplan = SigPlan::default_layout();
    if opt.sigcfg_set != 0 {
        let _ = sigcfg_to_obsdef(&opt.sigcfg, &mut opt.sigplan);
    } else if (flags & MRTK_OBSDEF_PPPSIG) != 0 && opt.correction != CORR_IGS {
        apply_pppsig(&mut opt.sigplan, &opt.pppsig);
    }
    if clas {
        apply_claslib_ppprtk_obsdef(&mut opt.sigplan);
    }
    if clas && opt.sigcfg_set != 0 {
        let mut nsig = 0usize;
        let mut nf = 0usize;
        for c in opt.sigcfg.iter() {
            nsig = nsig.max(c.nsig);
        }
        for i in 0..3 {
            for e in opt.sigcfg[clas_idx[i]]
                .sig
                .iter()
                .take(opt.sigcfg[clas_idx[i]].nsig)
            {
                let fn_ = band_to_freq_num(clas_sys[i], e.band);
                let slot = freq_num2freq_idx(clas_sys[i], fn_, Some(&opt.sigplan));
                if (0..=2).contains(&slot) && (slot as usize) + 1 > nf {
                    nf = slot as usize + 1;
                }
            }
        }
        // nf given apart from the list (NF_SET flag, or one differing from the count) is kept
        if nf > 0 && (flags & MRTK_OBSDEF_NF_SET) == 0 && opt.nf as usize == nsig {
            opt.nf = nf.min(3) as i32;
        }
        clas_freq_pair(opt, 0, SYS_GPS, 10, "gps_frequency", &mut infos);
        clas_freq_pair(opt, 3, SYS_QZS, 12, "qzs_frequency", &mut infos);
    }
    infos
}

/// fidelity: sigcfg_bands — bitmask of configured freq numbers
fn sigcfg_bands(opt: &crate::types::PrcOpt, idx: usize, sys: u32) -> i32 {
    let mut mask = 0;
    for e in opt.sigcfg[idx].sig.iter().take(opt.sigcfg[idx].nsig) {
        let fn_ = mrtk_io::sigplan::band_to_freq_num(sys, e.band);
        if fn_ > 0 {
            mask |= 1 << fn_;
        }
    }
    mask
}

/// fidelity: clas_freq_pair — auto resolves from the list (l1+l5 without L2, l1 for
/// L1 only, unchanged when L2 listed); explicit values kept, mismatch warned
fn clas_freq_pair(
    opt: &mut crate::types::PrcOpt,
    idx: usize,
    sys: u32,
    k: usize,
    key: &str,
    infos: &mut Vec<String>,
) {
    let bands = sigcfg_bands(opt, idx, sys);
    if bands == 0 {
        return; // constellation not in the signals list
    }
    const FRQ_AUTO: i32 = 0;
    const FRQ_L1: i32 = 1;
    const FRQ_L1L5: i32 = 3;
    if opt.posopt[k] == FRQ_AUTO {
        if bands & (1 << 2) != 0 {
            return; // L2 listed: claslib default (slot 1 = L2)
        }
        opt.posopt[k] = if bands & (1 << 5) != 0 {
            FRQ_L1L5
        } else {
            FRQ_L1
        };
        infos.push(format!(
            "info : [positioning.corrections] {} not set, {} used for the signals list",
            key,
            if opt.posopt[k] == FRQ_L1L5 {
                "l1+l5"
            } else {
                "l1"
            }
        ));
    } else {
        let k2 = opt.posopt[k] == 2 || opt.posopt[k] == 4;
        let k5 = (3..=5).contains(&opt.posopt[k]);
        if (k2 && bands & (1 << 2) == 0) || (k5 && bands & (1 << 5) == 0) {
            infos.push(format!(
                "warning : {} names a {} band that is not in the signals list",
                key,
                if sys == mrtk_io::sigplan::SYS_GPS {
                    "GPS"
                } else {
                    "QZSS"
                }
            ));
        }
    }
}
