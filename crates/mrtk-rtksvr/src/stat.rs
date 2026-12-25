//! Detailed realtime solution-status output.
//!
//! fidelity: upstream rtkopenstat/outsolstat/swapsolstat/rtkclosestat. Rust
//! scopes the file and rotation state to the server instead of upstream's
//! process-global `fp_stat/file_stat/time_stat/statlevel`.

use crate::position::{PMODE_PPP_FIXED, PMODE_PPP_KINEMA, PMODE_PPP_RTK, PMODE_PPP_STATIC};
use crate::svr::RtkSvr;
use mrtk_core::misc::reppath;
use mrtk_core::time::{timeget, Gtime};
use std::io::Write;

pub const INT_SWAP_STAT: f64 = 86400.0;

#[derive(Default)]
pub struct SolStat {
    pub level: i32,
    /// original path template, including any reppath time keywords
    pub file: String,
    pub time: Gtime,
    writer: Option<std::io::BufWriter<std::fs::File>>,
}

fn stat_day(time: Gtime) -> i32 {
    (time.time2gpst().1 / INT_SWAP_STAT) as i32
}

impl SolStat {
    /// fidelity: rtkopenstat. The path template is expanded at the current
    /// replay-adjusted clock, not at the first solution epoch.
    pub fn open(&mut self, file: &str, level: i32) -> bool {
        if level <= 0 {
            return false;
        }
        let time = timeget().utc2gpst();
        let Ok((path, _)) = reppath(file, time, "", "") else {
            return false;
        };
        let Ok(fp) = std::fs::File::create(path) else {
            return false;
        };
        self.writer = Some(std::io::BufWriter::new(fp));
        self.file = file.to_string();
        self.time = time;
        self.level = level;
        true
    }

    /// fidelity: rtkclosestat
    pub fn close(&mut self) {
        if let Some(mut writer) = self.writer.take() {
            let _ = writer.flush();
        }
        self.file.clear();
        self.level = 0;
    }

    /// fidelity: swapsolstat. upstream compares GPST time-of-week divided by
    /// 86400 seconds, so this is a daily swap for operational replay spans.
    fn swap(&mut self) {
        let time = timeget().utc2gpst();
        if stat_day(time) == stat_day(self.time) {
            return;
        }
        self.time = time;
        let Ok((path, _)) = reppath(&self.file, time, "", "") else {
            return;
        };
        if let Some(mut writer) = self.writer.take() {
            let _ = writer.flush();
        }
        if let Ok(fp) = std::fs::File::create(path) {
            self.writer = Some(std::io::BufWriter::new(fp));
        }
    }

    /// fidelity: the file-write portion of outsolstat. Write errors are
    /// intentionally ignored like upstream's unchecked fputs/fprintf lane.
    pub fn write_text(&mut self, text: &str) {
        if self.level <= 0 || self.writer.is_none() {
            return;
        }
        self.swap();
        if let Some(writer) = self.writer.as_mut() {
            let _ = writer.write_all(text.as_bytes());
        }
    }

    #[cfg(test)]
    fn open_at_for_test(&mut self, file: &str, level: i32, time: Gtime) -> bool {
        if level <= 0 {
            return false;
        }
        let Ok((path, _)) = reppath(file, time, "", "") else {
            return false;
        };
        let Ok(fp) = std::fs::File::create(path) else {
            return false;
        };
        self.writer = Some(std::io::BufWriter::new(fp));
        self.file = file.to_string();
        self.time = time;
        self.level = level;
        true
    }

    #[cfg(test)]
    fn swap_at_for_test(&mut self, time: Gtime) {
        if stat_day(time) == stat_day(self.time) {
            return;
        }
        self.time = time;
        let Ok((path, _)) = reppath(&self.file, time, "", "") else {
            return;
        };
        if let Some(mut writer) = self.writer.take() {
            let _ = writer.flush();
        }
        if let Ok(fp) = std::fs::File::create(path) {
            self.writer = Some(std::io::BufWriter::new(fp));
        }
    }
}

impl RtkSvr {
    /// Open the server-scoped detailed solution-status file. The caller chooses
    /// the upstream rtkrcv template (`rtkrcv_%Y%m%d%h%M.stat` in upstream) or a
    /// test-local path; upstream itself opens that fixed template from the CLI,
    /// not through solopt output-stream paths.
    pub fn open_solution_stat(&mut self, file: &str, level: i32) -> bool {
        self.solstat.open(file, level)
    }

    pub fn close_solution_stat(&mut self) {
        self.solstat.close();
    }

    /// fidelity: outsolstat for the realtime PPP-RTK and supported PPP lanes.
    /// State records are written at every positive statlevel; statlevel > 1
    /// additionally emits PPP-RTK per-satellite `$SAT` residual/status rows.
    pub fn write_solution_stat(&mut self) {
        if self.solstat.level <= 0 || self.sol.stat <= 0 {
            return;
        }
        if self.prcopt.mode == PMODE_PPP_RTK {
            let Some(engine) = self.ppprtk_engine.as_ref() else {
                return;
            };
            let mut text = mrtk_ppprtk::outstat::ppprtk_outstat(
                engine,
                self.sol.time,
                self.sol.stat,
                self.sol.rr,
            );
            if self.solstat.level > 1 {
                text.push_str(&mrtk_ppprtk::outstat::ppprtk_satstat(
                    engine,
                    self.sol.time,
                    self.prcopt.nf.max(1) as usize,
                ));
            }
            self.solstat.write_text(&text);
            return;
        }
        if matches!(
            self.prcopt.mode,
            PMODE_PPP_KINEMA | PMODE_PPP_STATIC | PMODE_PPP_FIXED
        ) {
            let Some(engine) = self.ppp_engine.as_ref() else {
                return;
            };
            let mut text = mrtk_ppp::outstat::ppp_outstat(
                engine,
                self.sol.time,
                self.sol.stat,
                self.sol.rr,
                self.prcopt.dynamics != 0,
                self.prcopt.tropopt,
                self.prcopt.ionoopt,
            );
            if self.solstat.level > 1 {
                let iflc = self.prcopt.ionoopt == mrtk_ppp::outstat::IONOOPT_IFLC;
                let nfreq = if iflc {
                    1
                } else {
                    self.prcopt.nf.clamp(1, mrtk_ppp::ppp::NFREQ as i32) as usize
                };
                text.push_str(&mrtk_ppp::outstat::ppp_satstat(
                    engine,
                    self.sol.time,
                    nfreq,
                    iflc,
                ));
            }
            self.solstat.write_text(&text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_swap_rewrites_time_expanded_path() {
        let dir = std::env::temp_dir().join(format!("mrtk-rs-stat-swap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let template = dir.join("rtkrcv_%Y%m%d%h%M.stat");
        let t1 = Gtime::from_epoch(&[2019.0, 8.0, 27.0, 16.0, 2.0, 3.0]).unwrap();
        let t2 = Gtime::from_epoch(&[2019.0, 8.0, 28.0, 0.0, 0.0, 1.0]).unwrap();
        let mut stat = SolStat::default();
        assert!(stat.open_at_for_test(template.to_str().unwrap(), 1, t1));
        stat.writer.as_mut().unwrap().write_all(b"first\n").unwrap();
        stat.swap_at_for_test(t2);
        stat.writer
            .as_mut()
            .unwrap()
            .write_all(b"second\n")
            .unwrap();
        stat.close();
        let mut files = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        files.sort();
        assert_eq!(files.len(), 2);
        assert!(files[0].contains("20190827"));
        assert!(files[1].contains("20190828"));
        let second = std::fs::read_to_string(dir.join(&files[1])).unwrap();
        assert!(second.ends_with("second\n"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
