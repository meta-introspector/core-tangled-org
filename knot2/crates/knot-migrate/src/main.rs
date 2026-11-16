#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    knot_migrate::run()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("knot-migrate only runs on linux");
    std::process::exit(1);
}
