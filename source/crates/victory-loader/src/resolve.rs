//! How imports get their addresses.

use victory_pe::ImportSymbol;

/// Who provides a bound import.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Provenance {
    /// Our implementation of the console API.
    Hle,
    /// The host's own implementation (e.g. Windows API sets that behave the
    /// same on console and PC).
    Host,
    /// A DLL the title ships, mapped like the executable.
    Title,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    Found {
        address: usize,
        provenance: Provenance,
    },
    /// Nobody implements it; the loader installs a reporting stub.
    Missing,
}

/// Supplies a callable target for each `dll!symbol` the title imports.
///
/// The returned address is written into the guest image's IAT. It must be
/// callable through the execution backend's guest-call boundary: a native
/// host function pointer is valid only when its ABI matches the guest call
/// ABI. In particular, an ARM64 macOS backend must return an ARM64 bridge
/// thunk that translates the guest x86-64 register, stack, argument, return,
/// and preserved-register conventions. Returning an arbitrary host function
/// address does not create that bridge. `GuestImage::bind_imports` stores the
/// address but does not validate or invoke it.
///
/// `dll` is passed exactly as written in the image; implementations should
/// compare case-insensitively.
pub trait ImportResolver {
    fn resolve(&self, dll: &str, symbol: &ImportSymbol) -> Resolution;
}
