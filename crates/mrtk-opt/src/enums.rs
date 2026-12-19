//! enum value-definition strings — fidelity: mrtk_options.c #define tables.
//! format: "num:label,num:label,..." parsed by fmt-3 options.
pub const ARALPHAOPT: &str = "0:0.1%,1:0.5%,2:1%,3:5%,4:10%,5:20%";
pub const ARMOPT: &str = "0:off,1:continuous,2:instantaneous,3:fix-and-hold";
pub const BDS2OPT: &str = "satid(C01-C18),.. BDS-2 in PRN 1-18 (\\:no BDS-2)";
pub const BDSGEOOPT: &str = "satid,.. BDS-3 GEO, PPP-B2b (\\:C01-C04)";
pub const COMOPT: &str = "0:off,1:ssr,2:meas";
pub const CORROPT: &str =
    "-1:auto,0:none,1:igs,2:igs-rts,3:qzs-madoca,4:gal-has,5:bds-b2b,6:qzs-clas,7:southpan-pvs";
pub const DFTOPT: &str = "0:deg,1:dms";
pub const DOPOPT: &str = "0:zd,1:sd";
pub const EPHOPT: &str = "0:brdc,1:precise,2:brdc+sbas,3:brdc+ssrapc,4:brdc+ssrcom";
pub const FRQOPT: &str = "1:l1,2:l1+2,2:l1+l2,3:l1+2+3,3:l1+l2+l5,4:l1+2+3+4,4:l1+l2+l5+l6,5:l1+2+3+4+5,5:l1+l2+l5+l6+l7";
pub const FRQOPT2: &str = "0:auto,1:l1,2:l1+l2,3:l1+l5,4:l1+l2+l5,5:l1+l5(l2)";
pub const GAROPT: &str = "0:off,1:on";
pub const GEOOPT: &str = "0:internal,1:egm96,2:egm08_2.5,3:egm08_1,4:gsi2000";
pub const HGTOPT: &str = "0:ellipsoidal,1:geodetic";
pub const IGSOOPT: &str = "satid,.. BDS-3 IGSO (\\:C06-C08)";
pub const IONOPT: &str =
    "0:off,1:brdc,2:sbas,3:dual-freq,4:est-stec,5:ionex-tec,6:qzs-brdc,9:est-adaptive";
pub const ISBOPT: &str = "0:off,1:table,1:on";
pub const MODOPT: &str = "0:single,1:dgps,2:kinematic,3:static,4:movingbase,5:fixed,6:ppp-kine,7:ppp-static,8:ppp-fixed,9:ppp-rtk,10:ssr2osr,11:ssr2osr-fixed,12:vrs-rtk";
pub const NAVOPT: &str = "1:gps+2:sbas+4:glo+8:gal+16:qzs+32:bds+64:navic";
pub const PHWOPT: &str = "0:off,1:on,2:precise";
pub const POSOPT: &str = "0:llh,1:xyz,2:single,3:posfile,4:rinexhead,5:rtcm,6:raw";
pub const PSHFTOPT: &str = "0:off,1:table";
pub const ROBOPT: &str = "0:off,1:igg3";
pub const SATCB: &str = "0:auto,1:ssr,2:bia,3:dcb";
pub const SATPB: &str = "0:auto,1:ssr,2:bia,3:fcb";
pub const SEEDOPT: &str = "0:off,1:cn0+tdcp,2:cn0+tdcp+robust";
pub const SIGOPT1: &str = "0:L1/L2,1:L1/L5,2:L1/L2/L5";
pub const SIGOPT2: &str = "0:L1/L5,1:L1/L2,2:L1/L5/L2";
pub const SIGOPT3: &str = "0:E1/E5a,1:E1/E5b,2:E1/E6,3:E1/E5a/E5b/E6,4:E1/E5a/E6/E5b";
pub const SIGOPT4: &str = "0:B1I/B3I,1:B1I/B2I,2:B1I/B3I/B2I";
pub const SIGOPT5: &str = "0:B1I/B3I,1:B1I/B2a,2:B1I/B3I/B2a";
pub const SOLOPT: &str = "0:llh,1:xyz,2:enu,3:nmea";
pub const STAOPT: &str = "0:all,1:single";
pub const STSOPT: &str = "0:off,1:state,2:residual";
pub const SWTOPT: &str = "0:off,1:on";
pub const TFTOPT: &str = "0:tow,1:hms";
pub const TIDEOPT: &str = "0:off,1:on,2:otl,3:solid+otl-clasgrid+pole";
pub const TRPOPT: &str = "0:off,1:saas,2:sbas,3:est-ztd,4:est-ztdgrad";
pub const TSYOPT: &str = "0:gpst,1:utc,2:jst";
pub const TYPOPT: &str = "0:forward,1:backward,2:combined";
