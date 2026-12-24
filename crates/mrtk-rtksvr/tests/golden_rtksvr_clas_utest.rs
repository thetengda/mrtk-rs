//! fidelity: rtksvr decoderaw CLAS correction-arrival lane. Raw STRFMT_CLAS
//! bytes feed the two-channel CSSR machine using rover time as the GPS week
//! reference; when decoded L6 time runs more than 60 s ahead of the rover,
//! unconsumed bytes stay queued exactly as upstream decoderaw does.

use mrtk_clas::bytestream::{getbitu, setbitu};
use mrtk_core::time::Gtime;
use mrtk_rcv::STRFMT_CLAS;
use mrtk_rtksvr::svr::RtkSvr;

fn l6_fixture() -> Vec<u8> {
    std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clas_l6_first5.l6"),
    )
    .unwrap()
}

fn prepare(bytes: &[u8]) -> Box<RtkSvr> {
    let mut svr = RtkSvr::new();
    svr.prcopt.mode = 9; // PMODE_PPP_RTK
    svr.format = [0, 0, STRFMT_CLAS];
    // 2019239Q starts at GPS week 2068, tow 230400 s
    let rover_time = Gtime::gpst(2068, 230400.0);
    svr.raw[0].time = rover_time;
    svr.rtcm[0].time = rover_time;
    svr.init_clas();
    svr.buff[2] = vec![0u8; bytes.len().max(8192)];
    svr.buff[2][..bytes.len()].copy_from_slice(bytes);
    svr.nb[2] = bytes.len() as i32;
    svr
}

const WEEK: i32 = 2068;
const IOD: u64 = 3;

struct W {
    sb: Vec<u8>,
    n: usize,
}

impl W {
    fn new() -> Self {
        W {
            sb: vec![0u8; 1695 * 5 / 8 + 1],
            n: 0,
        }
    }
    fn put(&mut self, nbit: usize, v: u64) {
        setbitu(&mut self.sb, self.n, nbit, v);
        self.n += nbit;
    }
}

fn put_mask(w: &mut W, tow: u64) {
    w.put(12, 4073);
    w.put(4, 1);
    w.put(20, tow);
    w.put(4, 0);
    w.put(1, 1);
    w.put(4, IOD);
    w.put(4, 1);
    w.put(4, 0);
    w.put(8, 0x80);
    w.put(32, 0);
    w.put(16, 0x8000);
    w.put(1, 0);
}

fn put_clock(w: &mut W, hourly: u64) {
    w.put(12, 4073);
    w.put(4, 3);
    w.put(12, hourly);
    w.put(4, 0);
    w.put(1, 0);
    w.put(4, IOD);
    w.put(15, 100);
}

fn subframe_stream(sb: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for n in 0..5usize {
        let mut fr = [0u8; 250];
        fr[0] = 0x1A;
        fr[1] = 0xCF;
        fr[2] = 0xFC;
        fr[3] = 0x1D;
        fr[4] = 193;
        fr[5] = if n == 0 { 0xA1 } else { 0xA0 };
        fr[6] = getbitu(sb, 1695 * n, 7) as u8;
        for i in 0..211 {
            fr[7 + i] = getbitu(sb, 1695 * n + 7 + 8 * i, 8) as u8;
        }
        out.extend_from_slice(&fr);
    }
    out
}

fn feed_input(svr: &mut RtkSvr, index: usize, bytes: &[u8]) {
    if svr.buff[index].len() < bytes.len() {
        svr.buff[index] = vec![0u8; bytes.len()];
    }
    svr.buff[index][..bytes.len()].copy_from_slice(bytes);
    svr.nb[index] = bytes.len() as i32;
    svr.decoderaw(index);
}

fn set_rover(svr: &mut RtkSvr, week: i32, tow: f64) {
    let t = Gtime::gpst(week, tow);
    svr.raw[0].time = t;
    svr.rtcm[0].time = t;
}

#[test]
fn golden_rtksvr_clas_week_ref_once_init_cross_channel_anchor() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let mut svr = RtkSvr::new();
            svr.prcopt.mode = 9;
            svr.format = [0, STRFMT_CLAS, STRFMT_CLAS];
            set_rover(&mut svr, WEEK, 604760.0);

            /* index2/ch0 crosses the week rollover. */
            let mut w = W::new();
            put_mask(&mut w, 604770);
            put_clock(&mut w, 3575);
            feed_input(&mut svr, 2, &subframe_stream(&w.sb));
            set_rover(&mut svr, WEEK + 1, 20.0);
            let mut w = W::new();
            put_mask(&mut w, 30);
            put_clock(&mut w, 35);
            feed_input(&mut svr, 2, &subframe_stream(&w.sb));

            /* index1/ch1 first appears after that rollover, but its first ST1
            is still at the end of the old week. Upstream borrows ch0's week
            reference and half-week-adjusts it backwards; it must not reinitialize
            the shared base to rover week+1. */
            let mut w = W::new();
            put_mask(&mut w, 604790);
            put_clock(&mut w, 3595);
            feed_input(&mut svr, 1, &subframe_stream(&w.sb));

            let time = svr.clas.as_ref().expect("clas state")[1].l6.time;
            let week0 = ((time - 315964800.0) / 604800.0).floor() as i32;
            let tow = time - 315964800.0 - week0 as f64 * 604800.0;
            assert!(
                week0 == WEEK && (tow - 604795.0).abs() < 1e-9,
                "late first ST1 must stay in the old week (got week {week0} TOW {tow})"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_clas_raw_decode_nonppp_mode() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let bytes = l6_fixture();
            let mut svr = prepare(&bytes);
            // upstream allocates raw STRFMT_CLAS regardless of positioning mode
            // and decoderaw consumes it whenever that context exists.
            svr.prcopt.mode = 0;
            assert_eq!(svr.decoderaw(2), 0);

            let ch = &svr.clas.as_ref().expect("clas state")[0];
            assert!(
                ch.nmsg[1] > 0 && ch.nmsg[2] > 0 && ch.nmsg[3] > 0,
                "raw CLAS must decode outside PPP-RTK mode (mask={} orbit={} clock={})",
                ch.nmsg[1],
                ch.nmsg[2],
                ch.nmsg[3]
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_clas_correction_arrival_decode() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let bytes = l6_fixture();
            let mut svr = prepare(&bytes);
            assert_eq!(
                svr.decoderaw(2),
                0,
                "correction stream emits no rover epochs"
            );
            assert_eq!(svr.nb[2], 0, "in-window correction bytes consumed");

            // inpstr3 (index 2) is upstream channel 0
            let ch = &svr.clas.as_ref().expect("clas state")[0];
            assert_eq!(ch.nmsg[1], 1, "mask subtype decoded");
            assert_eq!(ch.nmsg[2], 1, "orbit subtype decoded");
            assert_eq!(ch.nmsg[3], 1, "clock subtype decoded");
            assert_eq!(ch.nmsg[4], 1, "code-bias subtype decoded");
            assert_eq!(ch.nmsg[11], 1, "combined-correction subtype decoded");
            assert!(
                ch.bank.orbits.iter().any(|e| e.in_use),
                "orbit correction persisted in channel bank"
            );
            assert!(
                ch.bank.clocks.iter().any(|e| e.in_use),
                "clock correction persisted in channel bank"
            );
            assert!(
                ch.bank.bias.iter().any(|e| e.in_use),
                "bias correction persisted in channel bank"
            );
            assert!(
                ch.bank.trop.iter().any(|e| e.in_use),
                "atmospheric correction persisted in channel bank"
            );
            assert_eq!(ch.l6.time, 1_566_921_600.0);
            let corr_net2 = mrtk_clas::corr::bank_get_close_realtime(&ch.bank, ch.l6.time, 2, true)
                .expect("realtime network-2 correction snapshot");
            assert_eq!(corr_net2.gridnum, 11);
            assert_eq!(
                corr_net2
                    .stec
                    .iter()
                    .take(11)
                    .map(|g| g.data.len())
                    .sum::<usize>(),
                110,
                "network-2 STEC grid entries assembled"
            );
            assert_eq!(
                corr_net2
                    .zwd
                    .iter()
                    .filter(|z| z.data.as_ref().map(|d| d.valid).unwrap_or(0) == 1)
                    .count(),
                11,
                "network-2 ZWD grid entries assembled"
            );

            let ch0 = &svr.nav_ssr_ch[..mrtk_rtksvr::svr::MAXSAT];
            assert_eq!(ch0.iter().filter(|s| s.update != 0).count(), 14);
            assert_eq!(ch0.iter().filter(|s| s.t0[0].sec != 0).count(), 14);
            assert_eq!(ch0.iter().filter(|s| s.t0[1].sec != 0).count(), 14);
            assert_eq!(ch0.iter().filter(|s| s.t0[4].sec != 0).count(), 13);
            let s14 = &ch0[13];
            assert_eq!(s14.t0[0].sec, 1_566_921_600);
            assert!((s14.deph[0] + 0.3104).abs() < 1e-12);
            assert!((s14.deph[1] - 0.6976).abs() < 1e-12);
            assert!((s14.deph[2] - 0.3968).abs() < 1e-12);
            assert!((s14.dclk[0] + 0.1536).abs() < 1e-12);
            assert!((s14.pbias[0] + 6.189).abs() < 1e-12);
            assert!(
                svr.nmsg[2][7] >= 1,
                "correction-epoch completion advanced upstream SSR counter"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_clas_rate_limit_drops_unconsumed_tail() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let bytes = l6_fixture();
            let mut svr = prepare(&bytes[..250]);
            assert_eq!(svr.decoderaw(2), 0);
            let ch0time = svr.clas.as_ref().unwrap()[0].l6.time;
            assert_eq!(ch0time, 1_566_921_600.0);
            let nmsg11_first = svr.clas.as_ref().unwrap()[0].nmsg[11];

            // move the rover 100 s behind decoded L6 time. Upstream performs a
            // memmove for the unconsumed tail but then unconditionally clears
            // nb[index] at decoderaw exit, so the bytes are observably dropped.
            let late_rover_time = Gtime::gpst(2068, 230300.0);
            svr.raw[0].time = late_rover_time;
            svr.rtcm[0].time = late_rover_time;
            let next = &bytes[250..500];
            svr.buff[2][..next.len()].copy_from_slice(next);
            svr.nb[2] = next.len() as i32;
            svr.decoderaw(2);
            assert_eq!(
                svr.nb[2], 0,
                "60 s rate-limit tail is dropped with the rest of the input chunk"
            );
            assert_eq!(
                svr.clas.as_ref().unwrap()[0].nmsg[11],
                nmsg11_first,
                "no later correction subtype decoded while rate-limited"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_clas_grid_selection_after_realtime_decode() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let bytes = std::fs::read(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/data/clas_l6_first70.l6"),
            )
            .unwrap();
            let grid_text = std::fs::read_to_string(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clas_grid.def"),
            )
            .unwrap();
            let grid_pos = mrtk_clas::griddef::read_grid_def(&grid_text).unwrap();
            let mut svr = prepare(&bytes);
            /* this selection fixture intentionally decodes a longer window in
            one shot; move the rover reference ahead so the upstream 60 s input
            rate-limit (tested separately) does not truncate the fixture */
            let rover_time = Gtime::gpst(2068, 230500.0);
            svr.raw[0].time = rover_time;
            svr.rtcm[0].time = rover_time;
            svr.set_clas_grid_def(grid_pos);
            assert_eq!(svr.decoderaw(2), 0);
            assert_eq!(svr.nb[2], 0);
            let channels = svr.clas.as_ref().unwrap();
            assert_eq!(
                channels[0].grid_stat[7].iter().filter(|&&x| x != 0).count(),
                22,
                "network-7 gridpoints became valid from realtime snapshots"
            );
            assert_eq!(
                channels[0].grid_stat[8].iter().filter(|&&x| x != 0).count(),
                20,
                "network-8 gridpoints became valid from realtime snapshots"
            );
            assert_eq!(
                channels[0].grid_stat[2].iter().filter(|&&x| x != 0).count(),
                11,
                "network-2 compact-grid status is tracked independently"
            );

            let pos = [36.068749578f64.to_radians(), 140.128344322f64.to_radians()];
            let n = svr.select_clas_grid(0, pos, 0);
            let grid = svr.clas.as_ref().unwrap()[0].grid;
            assert_eq!(n, 4, "MALIB position selects a four-point grid cell");
            assert_eq!(grid.network, 7);
            assert_eq!(grid.index, [16, 17, 19, 20]);
            let want_w = [
                0.38705337710126225,
                0.2722097267042057,
                0.17875946710763027,
                0.16197742908690183,
            ];
            for (got, want) in grid.weight.iter().zip(want_w) {
                assert!((got - want).abs() < 1e-12, "inverse-distance weight");
            }
            assert!((grid.emat[0] - 0.218749578).abs() < 1e-9);
            assert!((grid.emat[1] - 0.098344322).abs() < 1e-9);
            assert!(grid.gmat.iter().flatten().any(|v| v.abs() > 0.0));

            /* upstream network selection is sticky: even when a more northern
            network-8 grid is closer, a resolved network-7 state does not hop */
            let n2 = svr.select_clas_grid(0, [37.0f64.to_radians(), 140.0f64.to_radians()], 0);
            assert!(n2 > 0);
            assert_eq!(svr.clas.as_ref().unwrap()[0].grid.network, 7);

            let t = svr.clas.as_ref().unwrap()[0].l6.time;
            assert!(
                svr.prepare_clas_correction(0, pos, t),
                "network snapshot fetch succeeds at the rover epoch"
            );
            {
                let ch = &svr.clas.as_ref().unwrap()[0];
                assert!(ch.current.in_use);
                assert_eq!(ch.current.network, 7);
                assert_eq!(ch.current.gridnum, 22);
                assert_eq!(ch.current.orbit_time, 1_566_921_660.0);
                assert_eq!(ch.current.clock_time, 1_566_921_665.0);
                assert_eq!(ch.current.trop_time, 1_566_921_645.0);
                assert_eq!(ch.current.facility, 0);
                assert!(ch.backup.in_use);
                assert!(!ch.bank.fastfix[7]);
                assert_eq!(ch.bank.facility, 0);
            }

            /* gap bridge: with every gridpoint invalid the epoch cannot select
            a new grid, but the 180 s backup lane restores the last good snapshot */
            {
                let ch = &mut svr.clas.as_mut().unwrap()[0];
                for row in ch.grid_stat.iter_mut() {
                    row.fill(0);
                }
            }
            assert!(svr.prepare_clas_correction(0, pos, t));
            {
                let ch = &svr.clas.as_ref().unwrap()[0];
                assert!(ch.current.in_use);
                assert_eq!(ch.current.network, 7);
                assert_eq!(ch.current.clock_time, 1_566_921_665.0);
                assert_eq!(ch.grid.network, 7);
            }
            {
                let ch = &mut svr.clas.as_mut().unwrap()[0];
                ch.backup.in_use = false;
            }
            assert!(
                !svr.prepare_clas_correction(0, pos, t),
                "without grid or usable backup the epoch is not correctable"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

fn prepare_dual_first70() -> Box<RtkSvr> {
    let bytes = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clas_l6_first70.l6"),
    )
    .unwrap();
    let grid_text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/clas_grid.def"),
    )
    .unwrap();
    let grid_pos = mrtk_clas::griddef::read_grid_def(&grid_text).unwrap();
    let mut ch0 = mrtk_clas::dispatch::ChannelState::default();
    let mut ch1 = mrtk_clas::dispatch::ChannelState::default();
    for &byte in &bytes {
        mrtk_clas::dispatch::feed_byte(&mut ch0, byte, WEEK);
        mrtk_clas::dispatch::feed_byte(&mut ch1, byte, WEEK);
    }
    for ch in [&mut ch0, &mut ch1] {
        if !ch.bank.in_use {
            continue;
        }
        for net in 1..mrtk_clas::griddef::CLAS_MAX_NETWORK as i32 {
            let fastfix = ch.bank.fastfix.get(net as usize).copied().unwrap_or(false);
            let corr = mrtk_clas::corr::bank_get_close_realtime(&ch.bank, ch.l6.time, net, fastfix);
            if let Some(corr) = corr {
                mrtk_clas::dispatch::check_grid_status(ch, &corr);
            }
        }
    }
    let mut svr = RtkSvr::new();
    svr.clas = Some(vec![ch0, ch1]);
    svr.set_clas_grid_def(grid_pos);
    svr
}

fn malib_pos() -> [f64; 2] {
    [36.068749578f64.to_radians(), 140.128344322f64.to_radians()]
}

#[test]
fn golden_rtksvr_clas_merge_skips_silent_channel_and_clears_stale_current() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let mut svr = prepare_dual_first70();
            let pos = malib_pos();
            let t = svr.clas.as_ref().unwrap()[0].l6.time;
            assert!(
                svr.prepare_clas_corrections(pos, t, 2, true),
                "both duplicated channels initially retrieve the realtime snapshot"
            );
            assert!(svr.clas.as_ref().unwrap()[0].current.in_use);
            assert!(svr.clas.as_ref().unwrap()[1].current.in_use);
            assert_eq!(
                svr.clas_correction_snapshot(1)
                    .map(|(_, grid)| grid.network),
                Some(7),
                "positioning consumes the shared grid selection for both channels"
            );
            assert_eq!(
                svr.clas.as_ref().unwrap()[1].grid.network,
                0,
                "the decoder-owned channel-1 grid is not overwritten by positioning"
            );

            let sec = t.floor() as i64;
            let now = Gtime {
                sec,
                frac: t - sec as f64,
            };
            svr.clas_router.l6delivery = [193, 195];
            svr.clas_router.l6lock_time = [
                now,
                Gtime {
                    sec: now.sec - 20,
                    frac: now.frac,
                },
            ];
            assert!(
                svr.prepare_clas_corrections(pos, t, 2, true),
                "the live channel alone satisfies upstream OR retrieval"
            );
            let channels = svr.clas.as_ref().unwrap();
            assert!(channels[0].current.in_use, "live channel remains usable");
            assert!(
                !channels[1].current.in_use,
                "silent channel is skipped and its stale current snapshot is cleared"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_clas_merge_bank_failure_uses_live_channel_and_backs_up_stale_snapshot() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let mut svr = prepare_dual_first70();
            let pos = malib_pos();
            let t = svr.clas.as_ref().unwrap()[0].l6.time;
            assert!(svr.prepare_clas_corrections(pos, t, 2, true));
            {
                let ch1 = &mut svr.clas.as_mut().unwrap()[1];
                ch1.backup.in_use = false;
                for entry in ch1.bank.orbits.iter_mut() {
                    *entry = Default::default();
                }
                for entry in ch1.bank.clocks.iter_mut() {
                    *entry = Default::default();
                }
                for entry in ch1.bank.bias.iter_mut() {
                    *entry = Default::default();
                }
                for entry in ch1.bank.trop.iter_mut() {
                    *entry = Default::default();
                }
            }
            assert!(
                svr.prepare_clas_corrections(pos, t, 2, true),
                "channel 0 alone satisfies retrieval when channel 1's bank lookup fails"
            );
            let channels = svr.clas.as_ref().unwrap();
            assert!(channels[0].current.in_use);
            assert!(
                channels[1].backup.in_use,
                "upstream backs up the failed channel's stale current before clearing it"
            );
            assert!(!channels[1].current.in_use);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_clas_merge_backup_restores_only_usable_channels() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let mut svr = prepare_dual_first70();
            let pos = malib_pos();
            let t = svr.clas.as_ref().unwrap()[0].l6.time;
            assert!(svr.prepare_clas_corrections(pos, t, 2, true));
            assert!(svr.clas.as_ref().unwrap()[0].backup.in_use);
            assert!(svr.clas.as_ref().unwrap()[1].backup.in_use);

            {
                let channels = svr.clas.as_mut().unwrap();
                channels[1].backup.in_use = false;
                for ch in channels.iter_mut() {
                    for entry in ch.bank.orbits.iter_mut() {
                        *entry = Default::default();
                    }
                    for entry in ch.bank.clocks.iter_mut() {
                        *entry = Default::default();
                    }
                    for entry in ch.bank.bias.iter_mut() {
                        *entry = Default::default();
                    }
                    for entry in ch.bank.trop.iter_mut() {
                        *entry = Default::default();
                    }
                }
            }
            assert!(
                svr.prepare_clas_corrections(pos, t, 2, true),
                "one usable backup is enough for the all-channel failure bridge"
            );
            let channels = svr.clas.as_ref().unwrap();
            assert!(
                channels[0].current.in_use,
                "valid backup restores channel 0"
            );
            assert!(
                !channels[1].current.in_use,
                "channel 1 has no usable backup and is cleared instead of keeping a stale snapshot"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn golden_rtksvr_config_loads_clas_grid_after_start() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
            let grid = root.join("clas_grid.def");
            let l6 = root.join("clas_l6_first5.l6");
            let ant = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../mrtk-models/tests/antenna_grid.atx");
            let blq = root.join("clas_grid_small.blq");
            let isb_path =
                std::env::temp_dir().join(format!("mrtk-rtksvr-isb-{}.tbl", std::process::id()));
            std::fs::write(
                &isb_path,
                "Trimble NetR9        CLAS                 J 1 P            -4.369897330\n",
            )
            .unwrap();
            let text = format!(
                r##"
[positioning]
mode = "ppp-rtk"

[positioning.clas]
receiver_type = "Trimble NetR9"

[positioning.clas.ambiguities]
isb = "table"

[antenna.rover]
type = "TEST-RECEIVER"

[files]
cssr_grid = "{}"
receiver_atx = "{}"
isb_table = "{}"
ocean_loading = "{}"

[streams.input.rover]
type = "off"
path = ""
format = "sbf"

[streams.input.base]
type = "off"
path = ""
format = "rtcm3"

[streams.input.correction]
type = "file"
path = "{}"
format = "clas"

[streams.output.stream1]
type = "off"
path = ""
format = "llh"

[streams.output.stream2]
type = "off"
path = ""
format = "llh"
"##,
                grid.display(),
                ant.display(),
                isb_path.display(),
                blq.display(),
                l6.display()
            );
            let cfg = mrtk_rtksvr::config::load_config_str(&text, true).unwrap();
            assert_eq!(cfg.sys.prcopt.mode, 9);
            assert_eq!(cfg.sys.filopt.grid, grid.display().to_string());
            let mut svr = RtkSvr::new();
            svr.start_with_config(&cfg).expect("ppp-rtk server start");
            let loaded = svr
                .with_worker(|w| {
                    let ch = &w.clas.as_ref().expect("clas state")[0];
                    (
                        ch.grid_pos.gridsel,
                        ch.grid_pos.pos[7][16],
                        ch.grid_pos.pos[7][17],
                        w.rcv_pcv.is_some(),
                        w.isb
                            .as_ref()
                            .map(|t| t.bias('J', 1, 'P') != 0.0)
                            .unwrap_or(false),
                        (w.oloads[6].gridnum, w.oloads[6].odisp[16][0]),
                    )
                })
                .expect("worker");
            svr.stop();
            mrtk_core::time::timereset();
            assert_eq!(loaded.0, 3, "compact grid definition format");
            assert!(loaded.3, "receiver antenna PCV loaded after start");
            assert!(loaded.4, "receiver ISB table loaded after start");
            assert_eq!((loaded.5).0, 4, "four network-7 grid OTL records");
            assert!(((loaded.5).1 - 0.00799).abs() < 1e-12);
            assert!((loaded.1[0] - 35.85).abs() < 1e-9);
            assert!((loaded.1[1] - 140.03).abs() < 1e-9);
            assert!((loaded.2[0] - 36.39).abs() < 1e-9);
            assert!((loaded.2[1] - 140.03).abs() < 1e-9);
        })
        .unwrap()
        .join()
        .unwrap();
}
