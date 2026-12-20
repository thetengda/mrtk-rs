//! fidelity: utest_geoid_threads.c — concurrent queries during open/close
//! cycling return either the file-grid value or the embedded value, never
//! garbage. Synthetic EGM96 grid: v(i,j) = 3i+5j-4000 centimetres.

use mrtk_models::geoid::{closegeoid, geoidh, opengeoid, GEOID_EGM96_M150};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

const NQUERY: usize = 4;
const NITER: usize = 20000;
const NCYCLE: usize = 2000;
const TOL: f64 = 1e-9;

fn write_grid(path: &str) -> bool {
    let mut buf = Vec::with_capacity(721 * 1440 * 2);
    for j in 0..721u32 {
        for i in 0..1440u32 {
            let v = (3 * i + 5 * j).wrapping_sub(4000) as u16;
            buf.push((v >> 8) as u8);
            buf.push(v as u8);
        }
    }
    std::fs::write(path, buf).is_ok()
}

struct Shared {
    start: AtomicBool,
    readers: AtomicUsize,
    grid_open: AtomicBool,
    grid_read: AtomicBool,
    cycled: AtomicBool,
}

#[test]
fn golden_geoid_threads() {
    let d2r = std::f64::consts::PI / 180.0;
    let indices: [[f64; 2]; NQUERY] = [
        [100.25, 200.75],
        [101.75, 201.25],
        [800.5, 400.25],
        [1200.25, 600.5],
    ];
    let dir = std::env::temp_dir().join(format!("geoidt_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("geoid.dac");
    let file_s = file.to_str().unwrap().to_string();
    assert!(write_grid(&file_s), "write synthetic grid");

    closegeoid();
    /* expected/embedded per query thread */
    let mut pos = [[0.0; 2]; NQUERY];
    let mut expected = [0.0; NQUERY];
    let mut embedded = [0.0; NQUERY];
    for (k, idx) in indices.iter().enumerate() {
        pos[k] = [(90.0 - idx[1] * 0.25) * d2r, idx[0] * 0.25 * d2r];
        expected[k] = (3.0 * idx[0] + 5.0 * idx[1] - 4000.0) * 0.01;
        embedded[k] = geoidh(&pos[k]);
    }
    assert!(opengeoid(GEOID_EGM96_M150, &file_s), "open synthetic grid");

    let sh = Arc::new(Shared {
        start: AtomicBool::new(false),
        readers: AtomicUsize::new(0),
        grid_open: AtomicBool::new(false),
        grid_read: AtomicBool::new(false),
        cycled: AtomicBool::new(false),
    });

    /* query threads */
    let mut handles = Vec::new();
    let results: Vec<Arc<std::sync::Mutex<(usize, usize, usize)>>> = (0..NQUERY)
        .map(|_| Arc::new(std::sync::Mutex::new((0, 0, 0))))
        .collect();
    for k in 0..NQUERY {
        let sh = sh.clone();
        let res = results[k].clone();
        let (p, exp, emb) = (pos[k], expected[k], embedded[k]);
        handles.push(std::thread::spawn(move || {
            while !sh.start.load(Ordering::Relaxed) {
                std::thread::yield_now();
            }
            let mut i = 0;
            /* fidelity: NITER iterations minimum, then keep querying until the
            replacement cycling ends so that both overlap */
            while i < NITER || !sh.cycled.load(Ordering::Relaxed) {
                let was_open = sh.grid_open.load(Ordering::Relaxed);
                let h = geoidh(&p);
                if was_open {
                    sh.grid_read.store(true, Ordering::Relaxed);
                }
                if i == 0 {
                    sh.readers.fetch_add(1, Ordering::Relaxed);
                }
                let mut g = res.lock().unwrap();
                if (h - exp).abs() <= TOL {
                    g.0 += 1;
                } else if (h - emb).abs() <= TOL {
                    g.1 += 1;
                } else {
                    g.2 += 1;
                }
                i += 1;
            }
        }));
    }
    /* cycle thread */
    let shc = sh.clone();
    let file_c = file_s.clone();
    let cycler = std::thread::spawn(move || {
        while !shc.start.load(Ordering::Relaxed) {
            std::thread::yield_now();
        }
        while shc.readers.load(Ordering::Relaxed) < NQUERY {
            std::thread::yield_now();
        }
        let mut cycle_failures = 0;
        for i in 0..NCYCLE {
            if !opengeoid(GEOID_EGM96_M150, &file_c) {
                cycle_failures += 1;
            } else if i == 0 {
                shc.grid_open.store(true, Ordering::Relaxed);
                while !shc.grid_read.load(Ordering::Relaxed) {
                    std::thread::yield_now();
                }
                shc.grid_open.store(false, Ordering::Relaxed);
            }
            std::thread::yield_now();
            closegeoid();
            std::thread::yield_now();
        }
        shc.cycled.store(true, Ordering::Relaxed);
        cycle_failures
    });

    sh.start.store(true, Ordering::Relaxed);
    for h in handles {
        h.join().unwrap();
    }
    let cycle_failures = cycler.join().unwrap();
    assert_eq!(cycle_failures, 0, "opengeoid never fails in the cycle");
    for (k, res) in results.iter().enumerate() {
        let g = res.lock().unwrap();
        assert_eq!(g.2, 0, "query {k}: every result is the file grid or the embedded value (file {} embedded {} bad {})", g.0, g.1, g.2);
        assert!(g.0 + g.1 > 0, "query {k}: queries ran");
    }
    closegeoid();
}
