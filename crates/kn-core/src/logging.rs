//! One tracing setup for every binary.
//!
//! Filter with `KN_LOG` (falls back to `LARP_LOG`, then `RUST_LOG`), e.g.
//! `KN_LOG=kn_loader=trace,info`. A plain release build logs info
//! and above whatever the filter asks for; a build with the `diagnostics`
//! feature can log every level and by default logs the layer's own debug
//! lines too.

use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// The most verbose level this build can log.
const CAP: LevelFilter = if cfg!(feature = "diagnostics") {
    LevelFilter::TRACE
} else {
    LevelFilter::INFO
};

/// The filter without `KN_LOG`: info, and in a diagnostics build the
/// debug lines of the layer's own crates (`kn_*` and `kestrel_next`).
const DEFAULT: &str = if cfg!(feature = "diagnostics") {
    "info,kn=debug,kestrel_next=debug"
} else {
    "info"
};

pub fn init() {
    let filter = crate::env::var("KN_LOG")
        .or_else(|_| std::env::var("RUST_LOG"))
        .ok()
        .and_then(|v| EnvFilter::try_new(v).ok())
        .unwrap_or_else(|| EnvFilter::new(DEFAULT));
    let _ = tracing_subscriber::registry()
        .with(CAP)
        .with(filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(true)
                .with_writer(std::io::stderr),
        )
        .try_init();
}
