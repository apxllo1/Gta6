//! Portable PE preparation and guest-image mapping primitives.
//!
//! The crate contains a Windows-only native loader path as well as portable
//! models used by the macOS compatibility runtime. The portable path can parse,
//! relocate, bind, and copy PE32+ images into a checked guest address-space
//! model; it does not make guest pages executable, invoke guest entry points,
//! provide Xbox system services, or by itself run a title.
//!
//! On Windows, the existing host loader can:
//! 1. prepare a lightly patched image for the Windows loader;
//! 2. load the image as a real Windows module and register its runtime metadata;
//! 3. map adjacent title DLLs;
//! 4. bind imports through the runtime, host, or title modules;
//! 5. initialize modules and run their TLS callbacks and entry points.
//!
//! These Windows module-loading and execution facilities are behind
//! `cfg(windows)`. The macOS runtime must provide its own guest memory backend,
//! x86-64 execution transition, guest-callable import thunks, and Xbox HLE
//! services before it can start an unmodified title image.

#[cfg(windows)]
mod console_insn;
#[cfg(windows)]
mod crash;
#[cfg(windows)]
pub mod descriptor_sites;
pub mod frame_rate;
pub mod guest_abi;
pub mod guest_call;
pub mod guest_cpu;
pub mod guest_image;
pub mod import_inventory;
pub mod guest_memory;
pub mod module_registry;
pub mod prepare;
pub(crate) mod publish;
pub mod resolution;
pub mod resolve;
#[cfg(all(windows, feature = "diagnostics"))]
mod profile;
#[cfg(all(windows, feature = "diagnostics"))]
mod stacks;
#[cfg(windows)]
mod threads;
#[cfg(windows)]
mod thunks;
#[cfg(windows)]
mod tls;
#[cfg(windows)]
pub mod write_sites;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub use crash::{
    locate, log_crash, log_crashes_to, note_title_output, report_crashes, report_unhandled,
};
#[cfg(all(windows, feature = "diagnostics"))]
pub use crash::save_on_crash;
pub use guest_call::{
    GuestCallAbi, GuestCallContract, GuestCallSignature, GuestReturnKind, GuestScalarKind,
    PreparedGuestCall,
};
pub use import_inventory::{
    GuestCallTargetBinding, GuestCallTargetCandidate, GuestCallTargetPlan, GuestExportModule,
    GuestHleExport, GuestHleModule, GuestImportBinding, GuestImportBindingPlan,
    GuestImportProvider, GuestVirtualAddress, plan_import_bindings,
};
pub use module_registry::{
    GuestDependencyPlan, GuestExternalDependency, GuestModuleDependency, GuestModuleId,
    GuestModuleInfo, GuestModuleRegistry, GuestUnresolvedDependency,
};
pub use prepare::{PrepareError, PreparedImage, prepare};
pub use resolve::{ImportResolver, Provenance, Resolution};
#[cfg(all(windows, feature = "diagnostics"))]
pub use stacks::{dump_stacks, dump_stacks_on_schedule};
#[cfg(all(windows, feature = "diagnostics"))]
pub use profile::profile_on_schedule;
#[cfg(windows)]
pub use threads::{disable_thread_calls, set_before_thread_shutdown};
#[cfg(windows)]
pub use thunks::{UnimplementedPolicy, unimplemented_call_count};
#[cfg(windows)]
pub use windows::{
    BindReport, LoadedImage, MissingImport, WithTitleDlls, load, load_title_dll, load_title_dlls,
};

/// `DLL_PROCESS_ATTACH`, for TLS callbacks.
pub const DLL_PROCESS_ATTACH: u32 = 1;
/// `DLL_PROCESS_DETACH`.
pub const DLL_PROCESS_DETACH: u32 = 0;
