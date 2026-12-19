//! decisive experiment: feed upstream-captured y+Qb through the Rust LAMBDA —
//! if ratio reproduces upstream's 2.79, the search implementation is correct
//! and the difference is purely input generation
mod qbdata;
use mrtk_rtk::lambda::lambda;
use qbdata::{NB, QB, Y};

fn main() {
    let y: Vec<f64> = Y.to_vec();
    let mut qb: Vec<f64> = QB.to_vec();
    let mut f_out = vec![0.0f64; NB * 2];
    let mut s_out = vec![0.0f64; 2];
    let info = lambda(NB, 2, &y, &mut qb, &mut f_out, &mut s_out);
    let ratio = if s_out[0] > 0.0 {
        s_out[1] / s_out[0]
    } else {
        0.0
    };
    println!(
        "info={info} s0={:.4} s1={:.4} ratio={:.2}",
        s_out[0], s_out[1], ratio
    );
    println!("fixed ints: {:?}", &f_out[..NB]);
    println!(
        "fracs: {:?}",
        y.iter().map(|v| v - (v + 0.5).floor()).collect::<Vec<_>>()
    );
}
