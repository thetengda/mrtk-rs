//! fidelity: rtkrcv configuration loading. Upstream loads the same file twice:
//! once through sysopts (processing/output/file options) and once through the
//! application-local rcvopts table (server, stream, console and command-file
//! options). This module is the Rust rcvopts half and the start glue.

use mrtk_core::coord::pos2ecef;
use mrtk_opt::conf::loadopts_str;
use mrtk_opt::legacy::{apply_obsdef, finalize, SysOpts, MRTK_OBSDEF_PPPSIG};
use mrtk_opt::toml::{parse, LoadOutcome};
use mrtk_opt::toml_tables::TOML_MAPPING;
use mrtk_rcv::{STRFMT_JAVAD, STRFMT_RTCM3, STRFMT_SP3, STRFMT_UBX};

const TIMOPT: &str = "0:gpst,1:utc,2:jst,3:tow";
const CONOPT: &str = "0:dms,1:deg,2:xyz,3:enu,4:pyl";
const ISTOPT: &str =
    "0:off,1:serial,2:file,3:tcpsvr,4:tcpcli,6:ntripcli,7:ftp,8:http,10:udpsvr,11:udpcli";
const OSTOPT: &str =
    "0:off,1:serial,2:file,3:tcpsvr,4:tcpcli,5:ntripsvr,9:ntripcas,10:udpsvr,11:udpcli";
const FMTOPT: &str = "0:rtcm2,1:rtcm3,2:oem4,3:oem3,4:ubx,5:ss2,6:hemis,7:skytraq,8:javad,9:nvs,10:binex,11:rt17,12:sbf,14:sp3,20:stat,21:l6e,22:clas,23:dgs,24:qgc";
const NMEOPT: &str = "0:off,1:latlon,2:single";
const SOLOPT: &str = "0:llh,1:xyz,2:enu,3:nmea,4:stat";
const MSGOPT: &str = "0:all,1:rover,2:base,3:corr";

pub const SOLF_LLH: i32 = 0;
pub const SOLF_NMEA: i32 = 3;

/// fidelity: rtkrcv rcvopts-backed runtime options and their upstream defaults
#[derive(Clone, Debug)]
pub struct RcvOptions {
    pub passwd: String,
    pub timetype: i32,
    pub soltype: i32,
    pub solflag: i32,
    pub strtype: [i32; 8],
    pub strpath: [String; 8],
    pub strfmt: [i32; 8],
    pub nmeareq: i32,
    pub nmeapos: [f64; 3],
    pub svrcycle: i32,
    pub timeout: i32,
    pub reconnect: i32,
    pub nmeacycle: i32,
    pub buffsize: i32,
    pub navmsgsel: i32,
    pub proxyaddr: String,
    pub fswapmargin: i32,
    pub startcmd: String,
    pub stopcmd: String,
    pub rcvcmds: [String; 3],
}

impl Default for RcvOptions {
    fn default() -> Self {
        Self {
            passwd: "admin".to_string(),
            timetype: 0,
            soltype: 0,
            solflag: 2,
            strtype: [mrtk_stream::stream::STR_SERIAL, 0, 0, 0, 0, 0, 0, 0],
            strpath: std::array::from_fn(|_| String::new()),
            strfmt: [
                STRFMT_UBX,
                STRFMT_RTCM3,
                STRFMT_SP3,
                SOLF_LLH,
                SOLF_NMEA,
                0,
                0,
                0,
            ],
            nmeareq: 0,
            nmeapos: [0.0; 3],
            svrcycle: 10,
            timeout: 10000,
            reconnect: 10000,
            nmeacycle: 5000,
            buffsize: 32768,
            navmsgsel: 0,
            proxyaddr: String::new(),
            fswapmargin: 30,
            startcmd: String::new(),
            stopcmd: String::new(),
            rcvcmds: std::array::from_fn(|_| String::new()),
        }
    }
}

fn parse_enum(v: &str, spec: &str) -> Option<i32> {
    for item in spec.split(',') {
        let (id, label) = item.split_once(':')?;
        // fidelity: str2enum accepts any substring of a label; exact numeric
        // ids are the numeric fallback used by config files generated as ints
        if (!v.is_empty() && label.contains(v)) || v == id {
            return id.parse().ok();
        }
    }
    None
}

fn rcv_enum(name: &str) -> Option<&'static str> {
    Some(match name {
        "console-timetype" => TIMOPT,
        "console-soltype" => CONOPT,
        "inpstr1-type" | "inpstr2-type" | "inpstr3-type" => ISTOPT,
        "inpstr1-format" | "inpstr2-format" | "inpstr3-format" => FMTOPT,
        "inpstr2-nmeareq" => NMEOPT,
        "outstr1-type" | "outstr2-type" | "logstr1-type" | "logstr2-type" | "logstr3-type" => {
            OSTOPT
        }
        "outstr1-format" | "outstr2-format" => SOLOPT,
        "misc-navmsgsel" => MSGOPT,
        _ => return None,
    })
}

fn is_rcvopt(name: &str) -> bool {
    name.starts_with("console-")
        || name.starts_with("inpstr")
        || name.starts_with("outstr")
        || name.starts_with("logstr")
        || matches!(
            name,
            "misc-svrcycle"
                | "misc-timeout"
                | "misc-reconnect"
                | "misc-nmeacycle"
                | "misc-buffsize"
                | "misc-navmsgsel"
                | "misc-proxyaddr"
                | "misc-fswapmargin"
                | "misc-startcmd"
                | "misc-stopcmd"
        )
        || name.starts_with("file-cmdfile")
}

impl RcvOptions {
    /// fidelity: str2opt over the application-local rcvopts table. Enum labels
    /// and numeric ids are both accepted, as upstream str2enum does.
    pub fn set_legacy(&mut self, name: &str, value: &str) -> bool {
        if let Some(spec) = rcv_enum(name) {
            let Some(v) = parse_enum(value, spec) else {
                return false;
            };
            match name {
                "console-timetype" => self.timetype = v,
                "console-soltype" => self.soltype = v,
                "inpstr1-type" => self.strtype[0] = v,
                "inpstr2-type" => self.strtype[1] = v,
                "inpstr3-type" => self.strtype[2] = v,
                "inpstr1-format" => self.strfmt[0] = v,
                "inpstr2-format" => self.strfmt[1] = v,
                "inpstr3-format" => self.strfmt[2] = v,
                "inpstr2-nmeareq" => self.nmeareq = v,
                "outstr1-type" => self.strtype[3] = v,
                "outstr2-type" => self.strtype[4] = v,
                "outstr1-format" => self.strfmt[3] = v,
                "outstr2-format" => self.strfmt[4] = v,
                "logstr1-type" => self.strtype[5] = v,
                "logstr2-type" => self.strtype[6] = v,
                "logstr3-type" => self.strtype[7] = v,
                "misc-navmsgsel" => self.navmsgsel = v,
                _ => return false,
            }
            return true;
        }
        match name {
            "console-passwd" => self.passwd = value.to_string(),
            "console-solflag" => {
                let Ok(v) = value.parse() else { return false };
                self.solflag = v;
            }
            "inpstr1-path" => self.strpath[0] = value.to_string(),
            "inpstr2-path" => self.strpath[1] = value.to_string(),
            "inpstr3-path" => self.strpath[2] = value.to_string(),
            "inpstr2-nmealat" => {
                let Ok(v) = value.parse() else { return false };
                self.nmeapos[0] = v;
            }
            "inpstr2-nmealon" => {
                let Ok(v) = value.parse() else { return false };
                self.nmeapos[1] = v;
            }
            "inpstr2-nmeahgt" => {
                let Ok(v) = value.parse() else { return false };
                self.nmeapos[2] = v;
            }
            "outstr1-path" => self.strpath[3] = value.to_string(),
            "outstr2-path" => self.strpath[4] = value.to_string(),
            "logstr1-path" => self.strpath[5] = value.to_string(),
            "logstr2-path" => self.strpath[6] = value.to_string(),
            "logstr3-path" => self.strpath[7] = value.to_string(),
            "misc-svrcycle" => {
                let Ok(v) = value.parse() else { return false };
                self.svrcycle = v;
            }
            "misc-timeout" => {
                let Ok(v) = value.parse() else { return false };
                self.timeout = v;
            }
            "misc-reconnect" => {
                let Ok(v) = value.parse() else { return false };
                self.reconnect = v;
            }
            "misc-nmeacycle" => {
                let Ok(v) = value.parse() else { return false };
                self.nmeacycle = v;
            }
            "misc-buffsize" => {
                let Ok(v) = value.parse() else { return false };
                self.buffsize = v;
            }
            "misc-proxyaddr" => self.proxyaddr = value.to_string(),
            "misc-fswapmargin" => {
                let Ok(v) = value.parse() else { return false };
                self.fswapmargin = v;
            }
            "misc-startcmd" => self.startcmd = value.to_string(),
            "misc-stopcmd" => self.stopcmd = value.to_string(),
            "file-cmdfile1" => self.rcvcmds[0] = value.to_string(),
            "file-cmdfile2" => self.rcvcmds[1] = value.to_string(),
            "file-cmdfile3" => self.rcvcmds[2] = value.to_string(),
            _ => return false,
        }
        true
    }

    fn load_toml(&mut self, text: &str) -> LoadOutcome {
        let mut out = LoadOutcome::default();
        let doc = match parse(text) {
            Ok(d) => d,
            Err(e) => {
                out.warnings.push(format!("TOML parse error: {e}"));
                return out;
            }
        };
        out.ok = true;
        for (section, key, legacy) in TOML_MAPPING {
            if !is_rcvopt(legacy) {
                continue;
            }
            let Some(v) = doc.val(section, key) else {
                continue;
            };
            let vs = v.to_opt_string();
            if !self.set_legacy(legacy, &vs) {
                out.warnings.push(format!(
                    "TOML: invalid value for {section}.{key} = {vs} (legacy: {legacy})"
                ));
                continue;
            }
            out.count += 1;
        }
        out
    }

    fn load_conf(&mut self, text: &str) -> LoadOutcome {
        let mut out = LoadOutcome {
            ok: true,
            ..Default::default()
        };
        for (n, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some(eq) = line.find('=') else {
                continue;
            };
            let name = line[..eq].trim();
            if !is_rcvopt(name) {
                continue;
            }
            let value = line[eq + 1..].trim_start();
            if !self.set_legacy(name, value) {
                out.warnings
                    .push(format!("invalid option value {} (line {})", name, n + 1));
                continue;
            }
            out.count += 1;
        }
        out
    }
}

/// complete staged rtkrcv configuration: sysopts plus rcvopts
#[derive(Clone, Debug)]
pub struct RtkRcvConfig {
    pub sys: SysOpts,
    pub rcv: RcvOptions,
    pub warnings: Vec<String>,
}

/// fidelity: rtkrcv startup load — read both option families from one file,
/// then apply the sysopts staged-value conversion (degrees, excluded sats,
/// signal configuration). `mrtk_apply_obsdef` is intentionally deferred to
/// start, as upstream does, so saved shell options remain unexpanded.
pub fn load_config_str(text: &str, is_toml: bool) -> Result<RtkRcvConfig, String> {
    let mut sys = SysOpts::default();
    let mut sweep = None;
    let sysout = loadopts_str(text, is_toml, &mut sys, &mut sweep);
    finalize(&mut sys);
    let mut rcv = RcvOptions::default();
    let rcvout = if is_toml {
        rcv.load_toml(text)
    } else {
        rcv.load_conf(text)
    };
    let mut warnings = sysout.warnings;
    warnings.extend(rcvout.warnings);
    if !sysout.ok || !rcvout.ok {
        return Err(warnings.join("\n"));
    }
    Ok(RtkRcvConfig { sys, rcv, warnings })
}

pub fn load_config_file(path: &std::path::Path) -> Result<RtkRcvConfig, String> {
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("no options file: {path:?}: {e}"))?;
    load_config_str(&text, path.extension().is_some_and(|e| e == "toml"))
}

impl crate::svr::RtkSvr {
    /// fidelity: startsrv's rtksvrstart call after mrtk_apply_obsdef. Console,
    /// monitor, antenna/DCB/geoid auxiliary files, command files, global stream
    /// timeout/reconnect/swap options and output SolOpt format selection are
    /// later rtkrcv lanes; the realtime file-stream configuration itself is
    /// complete here.
    pub fn start_with_config(&mut self, config: &RtkRcvConfig) -> Result<(), String> {
        /* fidelity: rtkinit set_bdsopt — BeiDou generation, BDS-3 IGSO and GEO
        membership are configuration, not hard-coded PRN rules. Invalid lists
        reset that table to upstream defaults while later tables are still
        applied, matching upstream's warning-but-start behavior. */
        mrtk_opt::bdsopt::set_bdsopt(&config.sys.prcopt, false);
        let mut prcopt = config.sys.prcopt.clone();
        /* fidelity: startsvr resolve_correction — CORR_AUTO inference plus the
        full mode/correction validity matrix before rtksvrstart. */
        mrtk_opt::correction::resolve_correction(&mut prcopt)?;
        apply_obsdef(&mut prcopt, MRTK_OBSDEF_PPPSIG);
        let mut formats = [
            config.rcv.strfmt[0],
            config.rcv.strfmt[1],
            config.rcv.strfmt[2],
        ];
        // fidelity: rtkrcv historically accepts correction format 8 (javad) as SP3
        if formats[2] == STRFMT_JAVAD {
            formats[2] = STRFMT_SP3;
        }
        let nmea_llh = [
            config.rcv.nmeapos[0].to_radians(),
            config.rcv.nmeapos[1].to_radians(),
            config.rcv.nmeapos[2],
        ];
        let nmeapos = pos2ecef(&nmea_llh);
        /* fidelity: rtkrcv keeps one configured solopt base per output stream,
        then overrides posf from outstr1/2-format before rtksvrstart writes the
        stream headers. */
        self.solopt = [config.sys.solopt.clone(), config.sys.solopt.clone()];
        self.solopt[0].posf = config.rcv.strfmt[3];
        self.solopt[1].posf = config.rcv.strfmt[4];
        /* fidelity: rcvcmd readant runs before rtksvrstart. Loading here is
        required for correctness, not just convenience: the first replayed
        epoch may initialize ionosphere/ambiguity states, so post-start
        mutation would race the worker. The receiver half is copied into the
        rover processing state; the satellite half fills the per-satellite
        table consumed by PPP's satantpcv residual model. */
        if !config.sys.filopt.rcvantp.is_empty() {
            let ant_time = mrtk_core::time::timeget();
            if !config.sys.prcopt.anttype[0].is_empty() {
                match mrtk_models::antenna::read_antex(std::path::Path::new(
                    &config.sys.filopt.rcvantp,
                )) {
                    Ok(pcvs) => {
                        if let Some(pcv) = mrtk_models::antenna::searchpcv(
                            0,
                            &config.sys.prcopt.anttype[0],
                            ant_time,
                            &pcvs,
                        ) {
                            self.rcv_pcv = Some(pcv.clone());
                        } else {
                            eprintln!(
                                "no antenna {} in {}",
                                config.sys.prcopt.anttype[0], config.sys.filopt.rcvantp
                            );
                        }
                    }
                    Err(_) => eprintln!("antenna file open error {}", config.sys.filopt.rcvantp),
                }
            }
            if !config.sys.filopt.satantp.is_empty() {
                match mrtk_models::antenna::read_antex(std::path::Path::new(
                    &config.sys.filopt.satantp,
                )) {
                    Ok(pcvs) => {
                        let mut satpcv = if self.satpcv.len() == mrtk_ppp::ppp::MAXSAT {
                            self.satpcv.clone()
                        } else {
                            vec![None; mrtk_ppp::ppp::MAXSAT]
                        };
                        for (i, slot) in satpcv.iter_mut().enumerate() {
                            *slot =
                                mrtk_models::antenna::searchpcv(i as i32 + 1, "", ant_time, &pcvs)
                                    .cloned();
                        }
                        self.satpcv = satpcv;
                    }
                    Err(_) => eprintln!("antenna file open error {}", config.sys.filopt.satantp),
                }
            }
        }
        self.start(
            config.rcv.svrcycle,
            config.rcv.buffsize,
            &config.rcv.strtype,
            &config.rcv.strpath,
            &formats,
            config.rcv.navmsgsel,
            config.rcv.nmeacycle,
            config.rcv.nmeareq,
            &nmeapos,
            &prcopt,
        )?;
        /* fidelity: rtkrcv loads the CLAS auxiliary files after rtksvrstart
        under the server lock. The worker Arc is that lock/ownership boundary in
        Rust, so the same post-start ordering is preserved here. */
        if let Some(worker) = &self.worker {
            let mut w = worker.lock().unwrap();
            if !config.sys.filopt.grid.is_empty() {
                match std::fs::read_to_string(&config.sys.filopt.grid)
                    .ok()
                    .and_then(|text| mrtk_clas::griddef::read_grid_def(&text))
                {
                    Some(grid_pos) => w.set_clas_grid_def(grid_pos),
                    None => {
                        // fidelity: rtkrcv reports the auxiliary-file failure but
                        // leaves the started server running
                        eprintln!("clas grid file error: {}", config.sys.filopt.grid);
                    }
                }
            }
            /* CLAS grid ocean-loading BLQ: upstream readblqgrid is likewise a
            post-start auxiliary load. The table is keyed by network/gridpoint
            and shared by every channel correction snapshot. */
            if !config.sys.filopt.blq.is_empty() {
                match std::fs::read_to_string(&config.sys.filopt.blq)
                    .ok()
                    .and_then(|text| mrtk_clas::oload::read_blq_grid(&text))
                {
                    Some(oloads) => w.oloads = oloads,
                    None => eprintln!("blq grid file error: {}", config.sys.filopt.blq),
                }
            }
            /* fidelity: upstream rtkrcv never calls readerp. file-eopfile is
            loaded only by postpos; realtime tides therefore use the empty
            nav.erp object (which still enables the pole-tide branch). */
            /* ISB correction table: upstream readisb + setisb keyed on the rover
            receiver type. Base-station ISB is not part of the single-rover CLAS
            lane. */
            if config.sys.prcopt.isb == 1 && !config.sys.filopt.isb.is_empty() {
                match std::fs::read_to_string(&config.sys.filopt.isb) {
                    Ok(text) => {
                        w.isb = Some(mrtk_clas::isb::IsbTable::parse(
                            &text,
                            &config.sys.prcopt.rectype[0],
                        ));
                    }
                    Err(_) => eprintln!("isb file open error {}", config.sys.filopt.isb),
                }
            }
            if config.sys.prcopt.phasshft == 1 && !config.sys.filopt.phacyc.is_empty() {
                match std::fs::read_to_string(&config.sys.filopt.phacyc) {
                    Ok(text) => match mrtk_clas::isb::L2cShiftTable::parse(&text) {
                        Ok(table) => w.l2c = Some(table),
                        Err(_) => eprintln!("l2c file format error {}", config.sys.filopt.phacyc),
                    },
                    Err(_) => eprintln!("l2c file open error {}", config.sys.filopt.phacyc),
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn realtime_start_does_not_load_eop_table() {
        let erp_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../mrtk-models/tests/data/test_synthetic.erp");
        assert!(
            mrtk_io::erp::readerp(&erp_path).is_ok(),
            "test requires a valid ERP input"
        );
        let mut config = RtkRcvConfig {
            sys: SysOpts::default(),
            rcv: RcvOptions::default(),
            warnings: Vec::new(),
        };
        config.rcv.strtype = [0; 8];
        config.sys.filopt.eop = erp_path.to_string_lossy().into_owned();

        let mut svr = crate::svr::RtkSvr::default();
        svr.start_with_config(&config).unwrap();
        let loaded = svr.with_worker(|w| w.erp.is_some());
        svr.stop();

        assert_eq!(
            loaded,
            Some(false),
            "upstream rtkrcv never calls readerp; realtime tides use the empty nav.erp table"
        );
    }
}
