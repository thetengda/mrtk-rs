//! Time systems: calendar/GPST conversions with leap seconds.
//! fidelity: src/core/mrtk_time.c (MRTKLIB develop @ b9bf8206)
//!
//! Copyright heritage (BSD 2-Clause): T. Takasu (RTKLIB), MRTKLIB project contributors.

use crate::MrtkError;

/// GNSS time: integral seconds since Unix epoch plus fractional part in [0, 1).
/// Mirrors upstream gtime_t {time, sec} semantics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gtime {
    pub sec: i64,
    pub frac: f64,
}

impl Default for Gtime {
    fn default() -> Self {
        Gtime { sec: 0, frac: 0.0 }
    }
}

/// Leap second table {year, mon, day, hour, min, sec, offset(gpst-utc added to gpst)}.
/// fidelity: mrtk_time.c:49 static leaps[]
const LEAPS: &[(i32, i32, i32, f64)] = &[
    (2017, 1, 1, -18.0),
    (2015, 7, 1, -17.0),
    (2012, 7, 1, -16.0),
    (2009, 1, 1, -15.0),
    (2006, 1, 1, -14.0),
    (1999, 1, 1, -13.0),
    (1997, 7, 1, -12.0),
    (1996, 1, 1, -11.0),
    (1994, 7, 1, -10.0),
    (1993, 7, 1, -9.0),
    (1992, 7, 1, -8.0),
    (1991, 1, 1, -7.0),
    (1990, 1, 1, -6.0),
    (1988, 1, 1, -5.0),
    (1985, 7, 1, -4.0),
    (1983, 7, 1, -3.0),
    (1982, 7, 1, -2.0),
    (1981, 7, 1, -1.0),
];

const GPST0: [f64; 6] = [1980.0, 1.0, 6.0, 0.0, 0.0, 0.0];
const BDT0: [f64; 6] = [2006.0, 1.0, 1.0, 0.0, 0.0, 0.0];

static TIME_OFFSET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn time_offset() -> f64 {
    f64::from_bits(TIME_OFFSET.load(std::sync::atomic::Ordering::SeqCst))
}

fn system_time_utc() -> Gtime {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    Gtime {
        sec: now.as_secs() as i64,
        frac: now.subsec_nanos() as f64 * 1e-9,
    }
}

/// fidelity: mrtk_time.c timeget — current UTC plus the process-global replay
/// offset. Upstream documents this mechanism as non-reentrant.
pub fn timeget() -> Gtime {
    system_time_utc().timeadd(time_offset())
}

/// fidelity: mrtk_time.c timeset — shift the process-global UTC clock toward
/// `t` by accumulating the difference from the current adjusted time
pub fn timeset(t: Gtime) {
    use std::sync::atomic::Ordering;
    let delta = t.timediff(&timeget());
    loop {
        let old = TIME_OFFSET.load(Ordering::SeqCst);
        let new = (f64::from_bits(old) + delta).to_bits();
        if TIME_OFFSET
            .compare_exchange(old, new, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            break;
        }
    }
}

/// fidelity: mrtk_time.c timereset
pub fn timereset() {
    TIME_OFFSET.store(0.0f64.to_bits(), std::sync::atomic::Ordering::SeqCst);
}

/// fidelity: mrtk_time.c:113 epoch2time
pub fn epoch2time(ep: &[f64; 6]) -> Gtime {
    const DOY: [i32; 12] = [1, 32, 60, 91, 121, 152, 182, 213, 244, 274, 305, 335];
    let year = ep[0] as i32;
    let mon = ep[1] as i32;
    let day = ep[2] as i32;

    if !(1970..=2099).contains(&year) || !(1..=12).contains(&mon) {
        return Gtime::default();
    }
    let days = (year - 1970) * 365 + (year - 1969) / 4 + DOY[(mon - 1) as usize] + day - 2
        + if year % 4 == 0 && mon >= 3 { 1 } else { 0 };
    let sec = ep[5].floor() as i64;
    Gtime {
        sec: days as i64 * 86400 + ep[3] as i64 * 3600 + ep[4] as i64 * 60 + sec,
        frac: ep[5] - sec as f64,
    }
}

/// fidelity: mrtk_time.c:136 time2epoch
pub fn time2epoch(t: Gtime) -> [f64; 6] {
    const MDAY: [i32; 48] = [
        31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31, 31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30,
        31, 31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31, 31, 28, 31, 30, 31, 30, 31, 31, 30, 31,
        30, 31,
    ];
    let days = (t.sec / 86400) as i32;
    let sec_in_day = (t.sec - days as i64 * 86400) as i32;
    let mut day = days % 1461;
    if day < 0 {
        day += 1461;
    }
    let mut mon = 0usize;
    while mon < 48 {
        if day >= MDAY[mon] {
            day -= MDAY[mon];
            mon += 1;
        } else {
            break;
        }
    }
    [
        (1970 + days.div_euclid(1461) * 4 + mon as i32 / 12) as f64,
        (mon % 12 + 1) as f64,
        (day + 1) as f64,
        (sec_in_day / 3600) as f64,
        (sec_in_day % 3600 / 60) as f64,
        (sec_in_day % 60) as f64 + t.frac,
    ]
}

fn parse_c_double_prefix(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let start = i;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let mut digits = 0usize;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    let mut end = i;
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let exp_start = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_start {
            end = j;
        }
    }
    s[start..end].parse().ok()
}

/// fidelity: mrtk_sys.c str2num — substring conversion with D/d exponent
/// normalization and sscanf-style numeric-prefix parsing
pub fn str2num(s: &str, i: i32, n: i32) -> f64 {
    if i < 0 || s.len() < i as usize || 255 < n {
        return 0.0;
    }
    let start = i as usize;
    let mut out = String::new();
    for &b in s.as_bytes().iter().skip(start).take(n.max(0) as usize) {
        if b == 0 {
            break;
        }
        out.push(if b == b'd' || b == b'D' {
            'E'
        } else {
            b as char
        });
    }
    parse_c_double_prefix(&out).unwrap_or(0.0)
}

/// fidelity: mrtk_time.c str2time — parse six whitespace-separated fields,
/// with upstream two-digit year pivot (<80 => 2000, otherwise 1900)
pub fn str2time(s: &str, i: i32, n: i32) -> Option<Gtime> {
    if i < 0 || s.len() < i as usize || 255 < i {
        return None;
    }
    let mut out = String::new();
    for &b in s.as_bytes().iter().skip(i as usize).take(n.max(0) as usize) {
        if b == 0 {
            break;
        }
        out.push(b as char);
    }
    let mut ep = [0.0; 6];
    let mut tokens = out.split_whitespace();
    for item in &mut ep {
        let token = tokens.next()?;
        let value = parse_c_double_prefix(token)?;
        *item = value;
    }
    if ep[0] < 100.0 {
        ep[0] += if ep[0] < 80.0 { 2000.0 } else { 1900.0 };
    }
    Some(epoch2time(&ep))
}

/// fidelity: mrtk_time.c time2str — n clamped to 0..12 with upstream
/// fractional-second carry before fixed-width formatting
pub fn time2str(mut t: Gtime, n: i32) -> String {
    let n = n.clamp(0, 12) as usize;
    if 1.0 - t.frac < 0.5 / 10.0f64.powi(n as i32) {
        t.sec += 1;
        t.frac = 0.0;
    }
    let ep = time2epoch(t);
    let width = if n == 0 { 2 } else { n + 3 };
    format!(
        "{:04.0}/{:02.0}/{:02.0} {:02.0}:{:02.0}:{:0width$.prec$}",
        ep[0],
        ep[1],
        ep[2],
        ep[3],
        ep[4],
        ep[5],
        width = width,
        prec = n
    )
}

/// fidelity: mrtk_time.c time2doy
pub fn time2doy(t: Gtime) -> f64 {
    let ep = time2epoch(t);
    let t0 = epoch2time(&[ep[0], 1.0, 1.0, 0.0, 0.0, 0.0]);
    t.timediff(&t0) / 86400.0 + 1.0
}

impl Gtime {
    pub fn from_epoch(ep: &[f64; 6]) -> Result<Gtime, MrtkError> {
        let t = epoch2time(ep);
        if t.sec == 0 && t.frac == 0.0 && ep[0] != 1970.0 {
            return Err(MrtkError::InvalidTime(format!("{ep:?}")));
        }
        Ok(t)
    }

    pub fn epoch(&self) -> [f64; 6] {
        time2epoch(*self)
    }

    /// fidelity: mrtk_time.c timeadd
    pub fn timeadd(&self, sec: f64) -> Gtime {
        let mut frac = self.frac + sec;
        let tt = frac.floor();
        frac -= tt;
        Gtime {
            sec: self.sec + tt as i64,
            frac,
        }
    }

    /// fidelity: mrtk_time.c timeadd — shift by seconds with frac normalization
    pub fn timadd(&self, secs: f64) -> Gtime {
        let mut g = Gtime {
            sec: self.sec,
            frac: self.frac + secs,
        };
        let extra = g.frac.floor() as i64;
        g.sec += extra;
        g.frac -= extra as f64;
        g
    }

    /// fidelity: mrtk_time.c timediff (t1 - t2 in seconds)
    pub fn timediff(&self, other: &Gtime) -> f64 {
        (self.sec - other.sec) as f64 + self.frac - other.frac
    }

    /// fidelity: mrtk_time.c gpst2time
    pub fn gpst(week: i32, tow: f64) -> Gtime {
        let t0 = epoch2time(&GPST0);
        let tow = if !(-1e9..=1e9).contains(&tow) {
            0.0
        } else {
            tow
        };
        let isec = tow as i64;
        Gtime {
            sec: t0.sec + 86400 * 7 * week as i64 + isec,
            frac: tow - isec as f64,
        }
    }

    /// fidelity: mrtk_time.c time2gpst
    pub fn time2gpst(&self) -> (i32, f64) {
        let t0 = epoch2time(&GPST0);
        let sec = self.sec - t0.sec;
        let w = (sec / (86400 * 7)) as i32;
        (w, (sec - w as i64 * 86400 * 7) as f64 + self.frac)
    }

    pub fn gpst_week(&self) -> i32 {
        self.time2gpst().0
    }

    pub fn tow(&self) -> f64 {
        self.time2gpst().1
    }

    /// fidelity: mrtk_time.c gpst2utc
    pub fn gpst2utc(&self) -> Gtime {
        for &(y, m, d, off) in LEAPS {
            let tu = self.timeadd(off);
            if tu.timediff(&epoch2time(&[y as f64, m as f64, d as f64, 0.0, 0.0, 0.0])) >= 0.0 {
                return tu;
            }
        }
        *self
    }

    /// fidelity: mrtk_time.c utc2gpst
    pub fn utc2gpst(&self) -> Gtime {
        for &(y, m, d, off) in LEAPS {
            if self.timediff(&epoch2time(&[y as f64, m as f64, d as f64, 0.0, 0.0, 0.0])) >= 0.0 {
                return self.timeadd(-off);
            }
        }
        *self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_roundtrip_exact() {
        let t = Gtime::from_epoch(&[2024.0, 3.0, 15.0, 12.0, 30.0, 45.5]).unwrap();
        let ep = t.epoch();
        assert_eq!(&ep[..5], &[2024.0, 3.0, 15.0, 12.0, 30.0]);
        assert!((ep[5] - 45.5).abs() < 1e-9);
    }

    #[test]
    fn gpst_utc_offset_2017_boundary() {
        let utc = Gtime::from_epoch(&[2017.0, 1.0, 1.0, 0.0, 0.0, 0.0]).unwrap();
        let gpst = utc.utc2gpst();
        assert!((gpst.timediff(&utc) - 18.0).abs() < 1e-9);
        let before = utc.timeadd(-1.0);
        assert!((before.utc2gpst().timediff(&before) - 17.0).abs() < 1e-9);
    }

    #[test]
    fn gpst_week_tow_roundtrip() {
        let t = Gtime::gpst(2309, 259200.0);
        assert_eq!(t.gpst_week(), 2309);
        assert!((t.tow() - 259200.0).abs() < 1e-6);
    }

    #[test]
    fn bdt_epoch_and_gpst_offset() {
        let bdt = Gtime::bdt(972, 385200.0);
        assert_eq!(bdt.time2bdt(), (972, 385200.0));
        let gpst = bdt.bdt2gpst();
        assert_eq!(gpst.gpst_week(), 2328);
        assert!((gpst.tow() - 385214.0).abs() < 1e-9);
    }

    #[test]
    fn timeset_shifts_process_clock() {
        timereset();
        let target = Gtime::from_epoch(&[2024.0, 6.0, 1.0, 12.0, 0.0, 0.0]).unwrap();
        timeset(target);
        assert!(timeget().timediff(&target).abs() < 0.2);
        timereset();
    }
}

/// seconds-of-day and the same time at midnight. fidelity: mrtk_time.c time2sec
pub fn time2sec(time: Gtime) -> (f64, Gtime) {
    let ep = time2epoch(time);
    let sec = ep[3] * 3600.0 + ep[4] * 60.0 + ep[5];
    (sec, epoch2time(&[ep[0], ep[1], ep[2], 0.0, 0.0, 0.0]))
}

/// fidelity: mrtk_time.c gpst2bdt/bdt2gpst — BDT is GPST - 14 s
impl Gtime {
    pub fn gpst2bdt(&self) -> Gtime {
        self.timadd(-14.0)
    }
    pub fn bdt2gpst(&self) -> Gtime {
        self.timadd(14.0)
    }
    /// fidelity: time2bdt — (week, tow) in the BDT frame, whose week zero is
    /// 2006-01-01 rather than the GPS epoch
    pub fn time2bdt(&self) -> (i32, f64) {
        let t0 = epoch2time(&BDT0);
        let sec = self.sec - t0.sec;
        let w = (sec / (86400 * 7)) as i32;
        (w, (sec - w as i64 * 86400 * 7) as f64 + self.frac)
    }
    /// fidelity: bdt2time
    pub fn bdt(week: i32, tow: f64) -> Gtime {
        let t0 = epoch2time(&BDT0);
        let tow = if !(-1e9..=1e9).contains(&tow) {
            0.0
        } else {
            tow
        };
        let isec = tow as i64;
        Gtime {
            sec: t0.sec + 86400 * 7 * week as i64 + isec,
            frac: tow - isec as f64,
        }
    }
}
