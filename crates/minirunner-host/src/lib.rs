//! Host services with no window and no CLI parser.
//! The CLI and the Rune UI both call this crate.

pub mod env;
pub mod launch;
pub mod runtime;
pub mod tools;

pub use env::{collect_environment, install_colima, ColimaSetupResult};
pub use launch::{launch_agent_status, set_launch_agent};
pub use runtime::Host;
