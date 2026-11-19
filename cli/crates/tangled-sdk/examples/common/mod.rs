#![allow(dead_code)]

use std::env;

pub fn client() -> tangled::Result<std::sync::Arc<tangled::Tangled>> {
    let mut builder = tangled::Tangled::builder();
    if let Ok(appview) = env::var("TANGLED_APPVIEW") {
        builder = builder.appview(appview)?;
    }
    Ok(tangled::initialise(builder.build()))
}

pub fn arg(index: usize, name: &str) -> String {
    env::args()
        .nth(index)
        .unwrap_or_else(|| panic!("pass {name} as argument {index}"))
}

pub fn var(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}
