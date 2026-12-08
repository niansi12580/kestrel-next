//! Shared plumbing for every Kestrel-Next crate and tool.
//!
//! * [`config`]: where the user's files live (never inside the repository).
//! * [`env`]: `KN_*` environment lookups with seamless `LARP_*` fallback.
//! * [`policy`]: the runtime half of rule #1, refusing to write
//!   game-derived data into the source tree.
//! * [`logging`]: one tracing setup for all binaries.
//! * [`pacing`]: the frame rate asked for (`KN_FRAME_RATE`), one parser.

pub mod config;
pub mod env;
pub mod i18n;
pub mod logging;
pub mod pacing;
pub mod pad;
pub mod policy;

pub use config::Config;
pub use env::{var as env_var, var_os as env_os};
pub use policy::{PolicyError, ensure_outside_repo};
