#[cfg(target_os = "linux")]
fn main() {
    shuttle::run()
}

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    use std::io::Write;

    let _ = writeln!(std::io::stderr(), "shuttle only runs on linux");
    std::process::ExitCode::FAILURE
}
