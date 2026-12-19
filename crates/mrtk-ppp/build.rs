fn main() {
    if std::env::var("CARGO_FEATURE_LAPACK_FFI").is_ok() {
        println!("cargo:rustc-link-lib=dylib=lapack");
        println!("cargo:rustc-link-lib=dylib=blas");
        println!("cargo:rustc-link-lib=dylib=gfortran");
    }
}
