use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/jd/loopback.c");
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("loopback.so");
    let status = Command::new(env::var_os("CC").unwrap_or_else(|| "cc".into()))
        .args(["-shared", "-fPIC", "-O2", "src/jd/loopback.c", "-ldl", "-o"])
        .arg(output)
        .status()
        .expect("C compiler for the Linux loopback guard");
    assert!(status.success());
}
