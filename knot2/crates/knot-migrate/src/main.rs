#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    knot_migrate::run()
}

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    use std::io::Write;

    let _ = writeln!(std::io::stderr(), "knot-migrate only runs on linux");
    std::process::ExitCode::FAILURE
}
