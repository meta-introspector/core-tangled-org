#[cfg(target_os = "linux")]
fn main() {
    shuttle::run()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("shuttle only runs on linux");
    std::process::exit(1);
}
