// Hold just the binary build. The manifest harness only depends on service.
use std::path::Path;
use std::time::{Duration, Instant};

fn main() {
    println!("cargo:rerun-if-changed=src/main.rs");
    let hold = Path::new("../hold-api-build");
    if hold.exists() {
        std::fs::write("../api-compiling", std::process::id().to_string()).unwrap();
        let start = Instant::now();
        while hold.exists() {
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "API build was never released"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
