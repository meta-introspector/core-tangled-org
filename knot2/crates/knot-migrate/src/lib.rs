#![cfg(target_os = "linux")]

pub mod adopt;
pub mod casbin;
pub mod emit;
pub mod envfile;
pub mod mapping;
pub mod rehearse;
pub mod report;
pub mod source;

mod cli;
pub use cli::main as run;
