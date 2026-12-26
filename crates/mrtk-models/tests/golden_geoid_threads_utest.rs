//! fidelity: utest_geoid_threads.c — fixed concurrent queries are exact, and
//! queries during open/close cycling return either the file-grid value or the
//! embedded value, never garbage. Synthetic EGM96 grid: v(i,j)=3i+5j-4000 cm.

use mrtk_models::geoid::{closegeoid, geoidh, opengeoid, GEOID_EGM96_M150};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const NQUERY: usize = 4;
const NITER: usize = 20000;
const NCYCLE: usize = 2000;
const TOL: f64 = 1e-8;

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

fn fixture() -> ([[f64; 2]; NQUERY], [f64; NQUERY], [f64; NQUERY]) {
    let d2r = std::f64::consts::PI / 180.0;
    let indices: [[f64; 2]; NQUERY] = [
        [100.25, 200.75],
        [101.75, 201.25],
        [800.5, 400.25],
        [1200.25, 600.5],
    ];
    let mut pos = [[0.0; 2]; NQUERY];
    let mut expected = [0.0; NQUERY];
    let mut embedded = [0.0; NQUERY];
    for (k, idx) in indices.iter().enumerate() {
        pos[k] = [(90.0 - idx[1] * 0.25) * d2r, idx[0] * 0.25 * d2r];
        expected[k] = (3.0 * idx[0] + 5.0 * idx[1] - 4000.0) * 0.01;
        embedded[k] = geoidh(&pos[k]);
    }
    (pos, expected, embedded)
}

#[test]
fn golden_geoid_threads() {
    let dir = std::env::temp_dir().join(format!("geoidt_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("geoid.dac");
    let file_s = file.to_str().unwrap().to_string();
    assert!(write_grid(&file_s), "write synthetic grid");
    closegeoid();
    let (pos, expected, embedded) = fixture();

    // Phase 1: four fixed query threads must see the exact grid value every time.
    assert!(opengeoid(GEOID_EGM96_M150, &file_s), "open synthetic grid");
    let fixed_counts = Arc::new(Mutex::new((0usize, 0usize)));
    std::thread::scope(|scope| {
        for k in 0..NQUERY {
            let counts = fixed_counts.clone();
            scope.spawn(move || {
                for _ in 0..NITER {
                    let h = geoidh(&pos[k]);
                    let mut c = counts.lock().unwrap();
                    if (h - expected[k]).abs() <= TOL {
                        c.0 += 1;
                    } else {
                        c.1 += 1;
                    }
                }
            });
        }
    });
    let fixed = *fixed_counts.lock().unwrap();
    assert_eq!(fixed.1, 0, "fixed phase bad queries");
    assert_eq!(fixed.0, NQUERY * NITER, "fixed phase query count");
    closegeoid();

    // Phase 2: query threads overlap open/close replacement. Every result must
    // be either the file-grid value or the embedded model value, and both must occur.
    let start = Arc::new(AtomicBool::new(false));
    let readers = Arc::new(AtomicUsize::new(0));
    let grid_open = Arc::new(AtomicBool::new(false));
    let grid_read = Arc::new(AtomicBool::new(false));
    let cycled = Arc::new(AtomicBool::new(false));
    let counts = Arc::new(Mutex::new((0usize, 0usize, 0usize)));
    let cycle_failures = Arc::new(AtomicUsize::new(0));

    std::thread::scope(|scope| {
        for k in 0..NQUERY {
            let start = start.clone();
            let readers = readers.clone();
            let grid_open = grid_open.clone();
            let grid_read = grid_read.clone();
            let cycled = cycled.clone();
            let counts = counts.clone();
            scope.spawn(move || {
                while !start.load(Ordering::Relaxed) {
                    std::thread::yield_now();
                }
                let mut i = 0usize;
                while i < NITER || !cycled.load(Ordering::Relaxed) {
                    let was_open = grid_open.load(Ordering::Relaxed);
                    let h = geoidh(&pos[k]);
                    if was_open {
                        grid_read.store(true, Ordering::Relaxed);
                    }
                    if i == 0 {
                        readers.fetch_add(1, Ordering::Relaxed);
                    }
                    let mut c = counts.lock().unwrap();
                    if (h - expected[k]).abs() <= TOL {
                        c.0 += 1;
                    } else if (h - embedded[k]).abs() <= TOL {
                        c.1 += 1;
                    } else {
                        c.2 += 1;
                    }
                    i += 1;
                }
            });
        }

        let start_c = start.clone();
        let readers_c = readers.clone();
        let grid_open_c = grid_open.clone();
        let cycled_c = cycled.clone();
        let cycle_failures_c = cycle_failures.clone();
        let file_c = file_s.clone();
        scope.spawn(move || {
            while !start_c.load(Ordering::Relaxed) {
                std::thread::yield_now();
            }
            while readers_c.load(Ordering::Relaxed) < NQUERY {
                std::thread::yield_now();
            }
            for i in 0..NCYCLE {
                if !opengeoid(GEOID_EGM96_M150, &file_c) {
                    cycle_failures_c.fetch_add(1, Ordering::Relaxed);
                } else if i == 0 {
                    grid_open_c.store(true, Ordering::Relaxed);
                    while !grid_read.load(Ordering::Relaxed) {
                        std::thread::yield_now();
                    }
                    grid_open_c.store(false, Ordering::Relaxed);
                }
                std::thread::yield_now();
                closegeoid();
                std::thread::yield_now();
            }
            cycled_c.store(true, Ordering::Relaxed);
        });

        start.store(true, Ordering::Relaxed);
    });

    let c = *counts.lock().unwrap();
    assert_eq!(
        cycle_failures.load(Ordering::Relaxed),
        0,
        "opengeoid never fails"
    );
    assert_eq!(c.2, 0, "cycling produced neither file nor embedded value");
    assert!(c.0 > 0, "a query saw the file grid during replacement");
    assert!(c.1 > 0, "a query saw the embedded model during replacement");

    closegeoid();
    let _ = std::fs::remove_file(&file);
    let _ = std::fs::remove_dir(&dir);
}
