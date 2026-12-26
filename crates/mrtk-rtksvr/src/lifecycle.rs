//! fidelity: rtksvrstart/rtksvrstop/rtksvrcleanup — lifecycle semantics.
//! the server thread of this lane exercises the state machine faithfully;
//! the input-decode/processing cycle (rtksvrthread internals) lands with the
//! rcvcmd_events/full-server lane (ledger-noted deferral)

use crate::svr::*;
use mrtk_opt::types::PrcOpt;
use mrtk_rcv::{STRFMT_CLAS, STRFMT_DGS, STRFMT_L6E, STRFMT_QGC, STRFMT_SEPT, STRFMT_UBX};
use mrtk_stream::stream::{strclose, stropen, strsync, tickget, STR_FILE, STR_MODE_R, STR_MODE_W};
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

    /// fidelity: rtksvrstart raw/sigcfg propagation — configured signal
    /// selection is authoritative for receiver-native per-band code selection
    pub fn configure_raw_signal_options(&mut self, index: usize) {
        let prcopt = &self.prcopt;
        self.raw[index].sigcfg = prcopt.sigcfg;
        self.raw[index].sigcfg_set = prcopt.sigcfg_set != 0;
        if prcopt.sigplan.set {
            self.raw[index].sigplan.freq_num = prcopt.sigplan.freq_num;
            self.raw[index].sigplan.set = true;
            self.raw[index].sigplan_qzs_l1_claslib = prcopt.sigplan.qzs_l1_claslib;
        }
        self.raw[index].sigcfg_glo_g2_pref = if prcopt.sigcfg_set != 0 {
            prcopt.sigcfg[1]
                .sig
                .iter()
                .take(prcopt.sigcfg[1].nsig)
                .find(|e| {
                    mrtk_io::sigplan::band_to_freq_num(mrtk_io::sigplan::SYS_GLO, e.band) == 2
                })
                .map(|e| e.preferred_code)
                .unwrap_or(0)
        } else {
            0
        };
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
            self.l6e[i] = mrtk_rcv::mcssr::L6eInput::default();
            self.configure_raw_signal_options(i);
            mrtk_rtcm::rtcm::init_rtcm(&mut self.rtcm[i]);
            /* fidelity: rtksvrstart copies the run signal plan into every
            RTCM decoder (upstream rtcm[i].nav.sigplan). Without this an RTCM
            rover uses receiver-default slots while the PPP-RTK solver uses the
            CLAS layout, swapping QZSS L2/L5 and Galileo E5a/E5b rows or
            selecting receiver-native QZSS L1X instead of CLAS L1C. */
            if prcopt.sigplan.set {
                self.rtcm[i].sigplan.freq_num = prcopt.sigplan.freq_num;
                self.rtcm[i].sigplan.set = true;
                self.rtcm[i].sigplan.qzs_l1_claslib = prcopt.sigplan.qzs_l1_claslib;
            }
        }
        for i in 0..2 {
            self.sbuf[i] = vec![0u8; self.buffsize as usize];
        }
        self.sol = Default::default();
        self.spp_x = [0.0; crate::position::SPP_NX];
        self.spp_dtr = [0.0; mrtk_spp::spp::NT];
        self.obsdata = vec![mrtk_rtcm::msm::Obsd::default(); crate::svr::MAXOBSBUF];
        /* fidelity: rtksvrstart allocates the CLAS decoder context for raw
        STRFMT_CLAS inputs, and for L6-capable receiver containers in PPP-RTK
        mode. The demux router is part of that context and resets on restart. */
        let l6_container_input = formats.iter().any(|f| {
            matches!(
                *f,
                STRFMT_UBX | STRFMT_SEPT | STRFMT_DGS | STRFMT_QGC | STRFMT_L6E
            )
        });
        if formats.contains(&STRFMT_CLAS) || (prcopt.mode == 9 && l6_container_input) {
            self.init_clas();
        } else {
            self.clas = None;
        }
        self.clas_router = mrtk_clas::route::ClasRouter::new();
        self.mcssr_init = false;
        /* fidelity: rtksvrstart correction-service ownership. Stale HAS/B2B
        decoder state is dropped on every restart, then reallocated only for
        the selected correction source so one service cannot overwrite another. */
        self.has = None;
        self.b2b = None;
        if prcopt.correction == 4 {
            self.has = Some(mrtk_nav::has::Has::default());
        }
        if prcopt.correction == 5 {
            self.b2b = Some(mrtk_nav::b2b::B2b::default());
        }
        /* fidelity: rtksvrstart setseleph — B2B corrections reference B-CNAV1
        and SouthPAN PVS references Galileo F/NAV. Rust indexes eph_sel in
        upstream system order gps,glo,gal,qzs,cmp,irn. Receiver-decoder-side
        selection remains tied to the missing SBF CNAV/raw-B2B lane. */
        self.nav
            .setseleph(4, if prcopt.correction == 5 { 1 } else { 0 });
        self.nav
            .setseleph(2, if prcopt.correction == 7 { 1 } else { 0 });
        /* fidelity: rtksvrstart MADOCA iono allocation — stale decoder/store
        state is dropped on every restart, then reallocated only for
        CORR_QZS_MADOCA(3) + ionocorr + IONOOPT_EST(4). */
        self.mdciono = None;
        self.nav.pppiono = None;
        if prcopt.correction == 3 && prcopt.ionocorr != 0 && prcopt.ionoopt == 4 {
            self.init_madoca_iono();
        }
        if (6..=8).contains(&prcopt.mode) {
            // fidelity: rtksvrstart resets persistent PPP state on every start
            let mut ppp =
                mrtk_ppp::ppp::Ppp::new(crate::ppp_realtime::ppp_options_from_prcopt(prcopt));
            ppp.rcv_antdel = prcopt.antdel[0];
            ppp.rcv_pcv = self.rcv_pcv.clone();
            if !self.satpcv.is_empty() {
                ppp.satpcv = self.satpcv.clone();
            }
            self.ppp_engine = Some(ppp);
        } else {
            self.ppp_engine = None;
        }
        if prcopt.mode == 9 {
            // fidelity: rtksvrstart resets rtk engine state on every start;
            // CLAS PPP-RTK estimates STEC states, while trop state layout follows
            // the configured tropopt estimation mode
            self.ppprtk_engine = Some(mrtk_ppprtk::engine::PppRtkEngine::new_dyn(
                prcopt.nf.max(1) as usize,
                prcopt.dynamics != 0,
                true,
                if prcopt.tropopt == 3 {
                    1
                } else if prcopt.tropopt == 4 {
                    2
                } else {
                    0
                },
            ));
            self.meas_asm = mrtk_ppprtk::meas::MeasAssembler::default();
        } else {
            self.ppprtk_engine = None;
        }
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
        self.write_solution_headers();

        /* spawn the server thread. Rust ownership adaptation: the configured
        server object moves into an Arc<Mutex<_>> owned jointly by this control
        facade and the thread; there is no C-style shared mutable raw pointer.
        The worker object is moved back into the facade by stop(). */
        let shared = Arc::new(AtomicI32::new(1));
        self.state_shared = Some(shared.clone());
        self.state = 1;
        let cyc = self.cycle as u64;
        let configured = std::mem::replace(self, RtkSvr::control_placeholder());
        let worker = Arc::new(std::sync::Mutex::new(configured));
        self.worker = Some(worker.clone());
        self.state_shared = Some(shared.clone());
        self.state = 1;
        let thread_worker = worker.clone();
        let control = shared.clone();
        self.thread = Some(std::thread::spawn(move || {
            {
                let mut svr = thread_worker.lock().unwrap();
                svr.tick = tickget() as u32;
            }
            while control.load(Ordering::SeqCst) != 0 {
                let cycle_start = std::time::Instant::now();
                {
                    let mut svr = thread_worker.lock().unwrap();
                    let tick = tickget();
                    let fobs = svr.process_inputs_once();
                    svr.process_positioning(fobs, tick);
                    let cputime = cycle_start.elapsed().as_millis() as i32;
                    if cputime > 0 {
                        svr.cputime = cputime;
                    }
                }
                let elapsed = cycle_start.elapsed().as_millis() as u64;
                if elapsed < cyc.max(1) {
                    std::thread::sleep(std::time::Duration::from_millis(cyc.max(1) - elapsed));
                }
            }
            /* fidelity: rtksvrthread exit — the server thread itself closes
            every stream and releases the input/output runtime buffers */
            let mut svr = thread_worker.lock().unwrap();
            svr.cleanup(MAXSTRRTK);
        }));
        Ok(())
    }

    /// inspect the live worker while the server is running. Returns None when
    /// no worker exists (before start or after stop); stopped servers are
    /// inspected through the facade fields directly because the worker has
    /// been moved back.
    pub fn with_worker<R>(&self, f: impl FnOnce(&RtkSvr) -> R) -> Option<R> {
        self.worker
            .as_ref()
            .map(|worker| f(&worker.lock().unwrap()))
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

    /// fidelity: rtksvrstop — idempotent; joins the server thread and moves
    /// its terminal state back into this facade for inspection/restart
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
        if let Some(worker) = self.worker.take() {
            if let Ok(mutex) = Arc::try_unwrap(worker) {
                let mut inner = mutex.into_inner().unwrap_or_else(|p| p.into_inner());
                inner.state = 0;
                inner.state_shared = None;
                inner.thread = None;
                inner.worker = None;
                *self = inner;
            }
        }
    }
}
