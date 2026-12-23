//! fidelity: upstream file-stream replay semantics — frames emitted in file
//! order, paced by observation timestamps scaled with playback speed
//! (run_rtkrcv_test.sh playback_speed semantics: speed=10 ⇒ 1h data in 6min).
//! Engine-agnostic shell: the consumer drives epoch extraction; this module
//! owns ordering+pacing only.

use std::time::Instant;

/// one replayed frame in stream order
pub enum ReplayFrame {
    /// decoded obs epoch — gps seconds of week-scale timestamp as extracted
    Obs {
        time_gps_s: f64,
        epoch: mrtk_rcv::binex::BnxEpoch,
    },
    /// navigation/other record passthrough (raw body, record id)
    Nav { rec: u8, body: Vec<u8> },
}

/// walk a binex image in file order without decoding fidelity loss.
/// fidelity: upstream streams are byte-streams; frame boundaries come from
/// the same sync+length machinery the byte-machine uses (0xE2 sync, getbnxi
/// length, crc 1|2 by length threshold).
pub struct BnxReplay<'a> {
    buf: &'a [u8],
    pos: usize,
    /// playback speed multiplier (upstream `-speed` semantics)
    pub speed: f64,
    first_obs_t: Option<f64>,
    wall_t0: Option<Instant>,
    /// pacing enabled (tests disable to iterate dry)
    pub paced: bool,
}

impl<'a> BnxReplay<'a> {
    pub fn new(buf: &'a [u8], speed: f64) -> Self {
        BnxReplay {
            buf,
            pos: 0,
            speed: speed.max(0.1),
            first_obs_t: None,
            wall_t0: None,
            paced: true,
        }
    }

    /// target wall-clock offset for a frame at obs-time t (seconds)
    pub fn pace_offset(&self, t: f64) -> f64 {
        match self.first_obs_t {
            Some(t0) => (t - t0) / self.speed,
            None => 0.0,
        }
    }

    fn pace_sleep(&mut self, t: f64) {
        if !self.paced {
            return;
        }
        if self.first_obs_t.is_none() {
            self.first_obs_t = Some(t);
            self.wall_t0 = Some(Instant::now());
            return;
        }
        let target = self.pace_offset(t);
        let elapsed = self.wall_t0.unwrap().elapsed().as_secs_f64();
        if target > elapsed {
            std::thread::sleep(std::time::Duration::from_secs_f64(target - elapsed));
        }
    }
}

impl<'a> Iterator for BnxReplay<'a> {
    type Item = ReplayFrame;

    fn next(&mut self) -> Option<ReplayFrame> {
        let buf = self.buf;
        while self.pos + 4 < buf.len() {
            if buf[self.pos] != 0xE2 {
                self.pos += 1;
                continue;
            }
            let rec = buf[self.pos + 1];
            if !matches!(rec, 0x00 | 0x01 | 0x02 | 0x03 | 0x7D | 0x7E | 0x7F) {
                self.pos += 1;
                continue;
            }
            let (lenh, rlen) = mrtk_rcv::binex::getbnxi_pub(&buf[self.pos + 2..]);
            let len = rlen as usize;
            let crc_len = if len + lenh + 1 < 128 { 1 } else { 2 };
            let end = self.pos + 2 + lenh + len + crc_len;
            if end > buf.len() {
                return None;
            }
            let body_start = self.pos + 2 + lenh;
            let body = &buf[body_start..body_start + len];
            self.pos = end;
            if rec == 0x7F && !body.is_empty() && body[0] == 0x05 {
                if let Some(ep) = mrtk_rcv::binex::parse_bnx_obs_record(body) {
                    let t = ep.time_gps_s;
                    self.pace_sleep(t);
                    return Some(ReplayFrame::Obs {
                        time_gps_s: t,
                        epoch: ep,
                    });
                }
                continue;
            }
            if rec == 0x01 {
                return Some(ReplayFrame::Nav {
                    rec,
                    body: body.to_vec(),
                });
            }
            // other records skipped (site metadata etc)
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pace_math() {
        let mut r = BnxReplay::new(&[], 10.0);
        r.first_obs_t = Some(1000.0);
        // 100 obs-seconds later at x10 ⇒ 10 wall seconds
        assert!((r.pace_offset(1100.0) - 10.0).abs() < 1e-9);
    }

    #[test]
    fn replay_239q_epochs_monotonic() {
        let path = format!(
            "{}/.cache/mrtk-rs-data/0627239Q.bnx",
            std::env::var("HOME").unwrap()
        );
        let Ok(buf) = std::fs::read(&path) else {
            eprintln!("data absent — skip");
            return;
        };
        let mut r = BnxReplay::new(&buf, 10.0);
        r.paced = false;
        let mut n = 0usize;
        let mut prev = f64::NEG_INFINITY;
        let mut first = None;
        let mut last = 0.0f64;
        for fr in &mut r {
            if let ReplayFrame::Obs { time_gps_s, .. } = fr {
                if first.is_none() {
                    first = Some(time_gps_s);
                }
                assert!(
                    time_gps_s >= prev - 1e-6,
                    "non-monotonic at {time_gps_s} after {prev}"
                );
                prev = time_gps_s;
                last = time_gps_s;
                n += 1;
            }
        }
        // 1h at 1Hz ⇒ ~3600 obs epochs
        assert!(n > 3500, "epoch count {n}");
        let span = last - first.unwrap();
        assert!((3590.0..=3605.0).contains(&span), "span {span}");
    }
}
