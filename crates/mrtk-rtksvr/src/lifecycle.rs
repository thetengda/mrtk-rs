//! fidelity: rtksvrstart/rtksvrstop/rtksvrcleanup — lifecycle semantics.
//! the server thread of this lane exercises the state machine faithfully;
//! the input-decode/processing cycle (rtksvrthread internals) lands with the
//! rcvcmd_events/full-server lane (ledger-noted deferral)

use crate::svr::*;
use mrtk_opt::types::PrcOpt;
use mrtk_stream::stream::{strclose, stropen, strsync, STR_FILE, STR_MODE_R, STR_MODE_W};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;

pub const NFREQ: i32 = 5;

impl RtkSvr {
    /// server state — under the lifecycle the authoritative value is the
    /// shared atomic the thread also reads
    pub fn state(&self) -> i32 {
        match &self.state_shared {
            Some(s) => s.load(Ordering::SeqCst),
            None => self.state,
        }
    }

    /// fidelity: rtksvrstart — returns errmsg on failure (upstream out-param)
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        &mut self,
        cycle: i32,
        buffsize: i32,
        strs: &[i32; 8],
        paths: &[String; 8],
        formats: &[i32; 3],
        navsel: i32,
        nmeacycle: i32,
        nmeareq: i32,
        nmeapos: &[f64; 3],
        prcopt: &PrcOpt,
    ) -> Result<(), String> {
        /* per-frequency arrays are NFREQ long — reject before any processing */
        if !(1..=NFREQ).contains(&prcopt.nf) {
            return Err(format!(
                "number of frequencies {} is outside 1..{}",
                prcopt.nf, NFREQ
            ));
        }
        if self.state() != 0 {
            return Err("server already started".to_string());
        }
        self.cycle = if cycle > 1 { cycle } else { 1 };
        self.nmeacycle = if nmeacycle > 1000 { nmeacycle } else { 1000 };
        self.nmeareq = nmeareq;
        self.nmeapos = *nmeapos;
        self.buffsize = if buffsize > 4096 { buffsize } else { 4096 };
        self.format = *formats;
        self.navsel = navsel;
        self.nsbs = 0;
        self.nsol = 0;
        self.prcout = 0;
        self.prcopt = prcopt.clone();
        if prcopt.initrst != 0 {
            self.nave = 0;
            self.rb_ave = [0.0; 3];
        }
        self.nb = [0; 3];
        self.npb = [0; 3];
        self.nsb = [0; 2];
        /* input/log buffers */
        for i in 0..3 {
            self.buff[i] = vec![0u8; self.buffsize as usize];
            self.pbuf[i] = vec![0u8; self.buffsize as usize];
            self.nmsg[i] = [0; 12];
            for j in 0..crate::svr::MAXOBSBUF {
                self.obs[i * crate::svr::MAXOBSBUF + j].n = 0;
            }
            /* fidelity: init_raw/init_rtcm at every start — decoder state does
            not leak across an in-process restart */
            self.raw[i] = mrtk_rcv::sbf::Raw::default();
            mrtk_rtcm::rtcm::init_rtcm(&mut self.rtcm[i]);
        }
        for i in 0..2 {
            self.sbuf[i] = vec![0u8; self.buffsize as usize];
        }
        self.obsdata = vec![mrtk_rtcm::msm::Obsd::default(); crate::svr::MAXOBSBUF];
        /* open streams in order — first failure unwinds everything opened */
        for i in 0..8 {
            let mut rw = if i < 3 { STR_MODE_R } else { STR_MODE_W };
            if strs[i] != STR_FILE {
                rw |= STR_MODE_W;
            }
            if !stropen(&mut self.stream[i], strs[i], rw, &paths[i]) {
                let errmsg = format!("str{} open error path={}", i + 1, paths[i]);
                self.cleanup(i);
                return Err(errmsg);
            }
            if i < 3 {
                self.seed_input_time(i);
            }
        }
        /* fidelity: sync input streams — rover is the time-tag master and the
        base/correction files replay against its process-global master tick */
        let (rover, corr) = self.stream.split_at_mut(1);
        strsync(&mut rover[0], &mut corr[0]);
        strsync(&mut rover[0], &mut corr[1]);

        /* spawn the server thread — shared atomic is the authoritative state */
        let shared = Arc::new(AtomicI32::new(1));
        self.state_shared = Some(shared.clone());
        self.state = 1;
        let cyc = self.cycle as u64;
        self.thread = Some(std::thread::spawn(move || {
            /* fidelity: rtksvrthread state machine — the processing cycle of
            the full server lands with the decode lanes; the lifecycle
            contract (state visible as 1 while running, clean exit on 0)
            is complete here */
            while shared.load(Ordering::SeqCst) != 0 {
                std::thread::sleep(std::time::Duration::from_millis(cyc.max(1)));
            }
        }));
        Ok(())
    }

    /// fidelity: rtksvrcleanup — close the first nstream streams, zero the
    /// counters, release every runtime allocation
    pub fn cleanup(&mut self, nstream: usize) {
        for st in self.stream.iter_mut().take(nstream) {
            strclose(st);
        }
        self.nb = [0; 3];
        self.npb = [0; 3];
        self.nsb = [0; 2];
        for i in 0..3 {
            self.buff[i] = Vec::new();
            self.pbuf[i] = Vec::new();
        }
        for sb in self.sbuf.iter_mut() {
            *sb = Vec::new();
        }
        self.obsdata = Vec::new();
    }

    /// fidelity: rtksvrstop — idempotent; joins the server thread
    pub fn stop(&mut self) {
        if self.state() == 0 {
            return;
        }
        if let Some(shared) = &self.state_shared {
            shared.store(0, Ordering::SeqCst);
        }
        self.state = 0;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.state_shared = None;
    }
}
