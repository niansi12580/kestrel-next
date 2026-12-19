//! Our implementation of the Xbox system API surface.
//!
//! A title imports from three kinds of DLLs, and each gets its own policy:
//!
//! | kind | examples | handled by |
//! |------|----------|------------|
//! | Windows API sets the console shares with PC | `api-ms-win-core-synch-*`, `ws2_32.dll` | host pass-through, overridden here where console behaviour differs (paths, memory) |
//! | console-only system APIs | `xgameruntime.dll`, `xmem.dll`, `d3d12_xs.dll` | implemented here, in [`modules`] |
//! | anything else | | an unimplemented-import stub from the loader |
//!
//! Resolution order for every import: an implementation in [`modules`],
//! then the host if [`HostPolicy`] allows that DLL, then `Missing`.

/// Asserts a struct's size and field offsets against the Xbox console ABI.
#[cfg(test)]
macro_rules! assert_layout {
    ($t:ty, $size:expr, { $($field:ident: $offset:expr),* $(,)? }) => {{
        assert_eq!(::core::mem::size_of::<$t>(), $size, "size of {}", stringify!($t));
        $(
            assert_eq!(
                ::core::mem::offset_of!($t, $field),
                $offset,
                "{}.{}",
                stringify!($t),
                stringify!($field)
            );
        )*
    }};
}

pub mod aimtarget;
pub mod arms;
pub mod firstperson;
pub mod fov;
mod host;
pub mod mapmouse;
pub mod modules;
pub mod mousehook;
pub mod population;
mod registry;
pub mod rainrange;
pub mod runtime;
pub mod screenfx;
pub mod settings;
pub mod story;
pub mod vehicle;

pub use host::HostPolicy;
pub use registry::{HleExport, HleModule, registry};
pub use kn_gpu::bvh;
pub use kn_gpu::cardmem;
pub use kn_gpu::cardzones;
pub use kn_gpu::dlss;
pub use kn_gpu::dlssfg;
pub use kn_gpu::vr;
pub use kn_gpu::ffx;
pub use kn_gpu::fsr;
pub use kn_gpu::sharpen;
pub use kn_gpu::console;
pub use kn_gpu::copyback;
pub use kn_gpu::descriptor::translate_as_host;
pub use kn_gpu::reflex;
pub use kn_gpu::antilag;
pub use modules::xmem::alias_pool_pages;
pub use kn_gpu::title_wc_heap;
pub use kn_gpu::wcdemand;
pub use kn_gpu::descriptor::view_slot_freed;
pub use kn_gpu::descriptor::view_slot_freeing;
pub use kn_gpu::heapfeed;
pub use kn_gpu::mips;
pub use kn_gpu::slotfree;
#[cfg(feature = "diagnostics")]
pub use kn_gpu::tableslots;
pub use kn_gpu::rootsize;
pub use kn_gpu::pager;
pub use kn_gpu::pieces;
pub use kn_gpu::streamed;
pub use kn_gpu::tablefill;
pub use kn_gpu::texevents;
pub use kn_gpu::wcheap;

use kn_loader::{ImportResolver, Provenance, Resolution};
use kn_pe::ImportSymbol;

/// Resolves a title's imports against our runtime and the host.
#[derive(Debug, Default)]
pub struct HleResolver {
    pub host: HostPolicy,
}

impl HleResolver {
    pub fn new(host: HostPolicy) -> Self {
        HleResolver { host }
    }

    /// Where an import would come from, without binding anything.
    pub fn classify(&self, dll: &str, symbol: &ImportSymbol) -> Option<Provenance> {
        match self.resolve(dll, symbol) {
            Resolution::Found { provenance, .. } => Some(provenance),
            Resolution::Missing => None,
        }
    }
}

impl ImportResolver for HleResolver {
    fn resolve(&self, dll: &str, symbol: &ImportSymbol) -> Resolution {
        // Ordinal imports look up `#n`.
        if let Some(address) = registry::lookup(dll, &symbol.to_string()) {
            return Resolution::Found {
                address,
                provenance: Provenance::Hle,
            };
        }
        match self.host.resolve(dll, symbol) {
            Some(address) => Resolution::Found {
                address,
                provenance: Provenance::Host,
            },
            None => Resolution::Missing,
        }
    }
}

/// Logs and aborts when an `after_stub` hook (`mapmouse`, `vehicle`, `mousehook`)
/// runs on a thread with no pending call frame recorded on its thread-local stack.
pub(crate) fn hook_return_lost(hook: &str) -> ! {
    let text = format!(
        "kestrel-next: {hook} returned on thread {} with no call of it pending (its return address is lost); ending",
        std::thread::current().name().unwrap_or("?")
    );
    tracing::error!("{text}");
    kn_loader::log_crash(&text);
    std::process::abort();
}
