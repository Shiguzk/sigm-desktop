pub mod geodesy;
pub mod hash;
pub mod legal;
pub mod time;
pub mod types;

pub const APP_NAME: &str = "SIGM Desktop";

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
