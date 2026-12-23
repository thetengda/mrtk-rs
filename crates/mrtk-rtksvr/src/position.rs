//! fidelity: the rover-epoch positioning/output lane of rtksvrthread.
//! The first engine lane is upstream PMODE_SINGLE: rtkpos computes the rover
//! SPP solution and returns immediately. Rust structural adaptation: because
//! the existing postprocessing Rtk engine object does not own an upstream-style
//! solution record, rtksvr owns `sol` and the SPP warm-start state directly.

use crate::svr::{RtkSvr, MAXSOLBUF};
use mrtk_core::coord::CLIGHT;
use mrtk_core::time::timeset;
use mrtk_io::sig::satno2sysprn;
use mrtk_nav::satpos::NavSys;
use mrtk_post::sol::{outsol, solhead, Sol};
use mrtk_rtcm::msm::{Obs, SNR_UNIT};
use mrtk_spp::spp::{pntpos_with_init, SppObs, SppOptions, NX};
use mrtk_stream::stream::{strwrite, tickget};

pub const SOLQ_NONE: i32 = 0;
pub const SOLQ_SINGLE: i32 = 5;
pub const PMODE_SINGLE: i32 = 0;
const IONOOPT_BRDC: i32 = 1;
const IONOOPT_IFLC: i32 = 3;
const TROPOPT_SAAS: i32 = 1;
const DTTOL: f64 = 0.025;

impl RtkSvr {
    /// Convert one merged realtime epoch into the rover-only SPP observation
    /// shape. Carrier slots in receiver decoders follow the same NFREQ-first
    /// slot convention as postprocessing; extended slots are not primary
    /// frequencies and therefore are not consumed by this minimal lane.
    fn rover_spp_obs(&self, obs: &Obs) -> Vec<SppObs> {
        obs.data
            .iter()
            .take(obs.n)
            .filter(|d| d.rcv == 1 && d.p[0] != 0.0)
            .filter_map(|d| {
                let (sys, _) = satno2sysprn(d.sat)?;
                if matches!(sys, NavSys::Sbs | NavSys::Irn) {
                    return None;
                }
                Some(SppObs {
                    time: d.time,
                    sat: d.sat,
                    sys,
                    p: d.p[0],
                    snr: d.snr[0] as f64 * SNR_UNIT,
                    p2: if self.prcopt.nf >= 2 && self.prcopt.ionoopt == IONOOPT_IFLC {
                        d.p[1]
                    } else {
                        0.0
                    },
                })
            })
            .collect()
    }

    /// fidelity: the PMODE_SINGLE branch of rtkpos — rover SPP first, then an
    /// immediate return. The solver state is warm-started across epochs exactly
    /// as the continuous upstream rtk control object does.
    pub fn rtkpos_single(&mut self, obs: &Obs) -> bool {
        if self.prcopt.mode != PMODE_SINGLE {
            return false;
        }
        let spobs = self.rover_spp_obs(obs);
        if spobs.is_empty() {
            self.sol = Sol::default();
            return false;
        }
        let mut opt = SppOptions {
            elmin: self.prcopt.elmin,
            iono_brdc: self.prcopt.ionoopt == IONOOPT_BRDC,
            trop_saas: self.prcopt.tropopt == TROPOPT_SAAS,
            use_iflc: self.prcopt.ionoopt == IONOOPT_IFLC,
            iono_off_error: self.prcopt.ionoopt == 0,
            trop_off_error: self.prcopt.tropopt == 0,
            /* upstream pntpos iterates to its fixed MAXITR=10; prcopt.niter is
            the relative-positioning iteration count, not the SPP solver cap */
            ..Default::default()
        };
        opt.err.copy_from_slice(&self.prcopt.err[..4]);
        let ion = self.nav.ion_gps;
        // fidelity: estpos warm-starts only xyz from the previous solution;
        // receiver clock and inter-system offset states restart at zero each epoch
        self.spp_x[3..].fill(0.0);
        let Some(solution) = pntpos_with_init(&spobs, &self.nav, &opt, &ion, &mut self.spp_x)
        else {
            self.sol = Sol::default();
            return false;
        };
        self.sol = Sol {
            // fidelity: upstream estpos sets sol->time to
            // timeadd(obs[0].time,-x[3]/CLIGHT); SppSolution::dtr remains in
            // metres because the post/PPP seed lanes consume solver states
            time: solution.time.timeadd(-solution.dtr[0] / CLIGHT),
            rr: [
                solution.rr[0],
                solution.rr[1],
                solution.rr[2],
                0.0,
                0.0,
                0.0,
            ],
            qr: solution.qr,
            stat: SOLQ_SINGLE,
            ns: solution.ns as i32,
            age: 0.0,
            ratio: 0.0,
        };
        true
    }

    /// fidelity: saveoutbuf — append as much solution text as fits in the
    /// output peek buffer; upstream silently truncates the tail when full
    fn saveoutbuf(&mut self, buff: &[u8], index: usize) {
        let used = self.nsb[index].max(0) as usize;
        let room = self.sbuf[index].len().saturating_sub(used);
        let n = buff.len().min(room);
        if n > 0 {
            self.sbuf[index][used..used + n].copy_from_slice(&buff[..n]);
            self.nsb[index] += n as i32;
        }
    }

    /// fidelity: writesol LLH lane — write both solution streams, mirror into
    /// their peek buffers and append the solution ring. SOLF_STAT/outsolexs are
    /// later output-format lanes; default rtkrcv LLH output is complete here.
    pub fn writesol(&mut self) {
        let text = outsol(&self.sol);
        for i in 0..2 {
            let stream_index = i + 3;
            strwrite(&mut self.stream[stream_index], text.as_bytes());
            self.saveoutbuf(text.as_bytes(), i);
        }
        if self.nsol < MAXSOLBUF as i32 {
            self.solbuf[self.nsol as usize] = self.sol;
            self.nsol += 1;
        }
    }

    /// fidelity: rover-epoch scheduling lane of rtksvrthread. For every newly
    /// decoded rover epoch, merge the newest base epoch, run the positioning
    /// engine, adjust the replay clock and write non-empty solutions. Returns
    /// the number of rover epochs counted by the CPU-overload guard. Upstream
    /// increments this counter but does not actually drop the remaining epochs.
    pub fn process_positioning(&mut self, fobs: [usize; 3], tick: u64) -> usize {
        let mut outage = 0usize;
        for i in 0..fobs[0] {
            if self.obs[i].n == 0 {
                continue;
            }
            let obs = self.merged_epoch(i);
            let solved = self.rtkpos_single(&obs);
            if solved && self.sol.stat != SOLQ_NONE {
                let tt = tickget().saturating_sub(tick) as f64 / 1000.0 + DTTOL;
                timeset(self.sol.time.timeadd(tt).gpst2utc());
                self.writesol();
            }
            /* upstream counts the remaining epochs as overload outages but,
            despite its comment, does not break out of the rover loop */
            if tickget().saturating_sub(tick) >= self.cycle.max(1) as u64 {
                outage += fobs[0] - i - 1;
            }
        }
        self.prcout += outage as i32;
        outage
    }

    /// fidelity: writesolhead for the two solution streams during rtksvrstart
    pub fn write_solution_headers(&mut self) {
        let head = solhead();
        for stream in self.stream.iter_mut().take(5).skip(3) {
            strwrite(stream, head.as_bytes());
        }
    }
}

/// solver state array shape used by mrtk-spp; exported for the server struct
/// without exposing the engine's internal indexing to callers
pub const SPP_NX: usize = NX;
