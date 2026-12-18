use mrtk_core::coord::ecef2pos;
use mrtk_core::time::Gtime;
use mrtk_models::atmos::{ionmapf, ionmodel, tropmodel};

fn main() {
    let t = Gtime::from_epoch(&[2026.0, 5.0, 1.0, 0.0, 0.0, 0.0]).unwrap();
    let rr = [-3961912.6242, 3349002.1820, 3698221.9955];
    let pos = ecef2pos(&rr);
    let ion = [
        1.9558e-08,
        2.2352e-08,
        -1.1921e-07,
        -1.1921e-07,
        1.2083e+05,
        9.8304e+04,
        -1.9661e+05,
        -6.5536e+04,
    ];
    println!(
        "pos lat={:.8} lon={:.8} h={:.3}",
        pos[0].to_degrees(),
        pos[1].to_degrees(),
        pos[2]
    );
    let mut el = 90.0f64;
    while el >= 15.0 {
        let azel = [0.0, el.to_radians()];
        println!(
            "el={:.0} ion={:.4} trop={:.4} ionmapf={:.4}",
            el,
            ionmodel(t, &ion, &pos, &azel),
            tropmodel(&pos, &azel, 0.7),
            ionmapf(&pos, &azel)
        );
        el -= 15.0;
    }
}
