use std::path::Path;

use anyhow::Result;
use victory_core::launcher::{HostFacts, RuntimeManifest};

pub(crate) fn check(path: &Path) -> Result<()> {
    let manifest = RuntimeManifest::load(path)?;
    let host = HostFacts::current();

    #[cfg(target_os = "macos")]
    let metal_device_available = if host.os == "macos" && host.architecture == "aarch64" {
        match victory_gpu::metal::MetalBackend::new() {
            Ok(_backend) => {
                println!("metal probe    default device and command queue acquired");
                Some(true)
            }
            Err(error) => {
                println!("metal probe    unavailable: {error:#}");
                Some(false)
            }
        }
    } else {
        None
    };

    #[cfg(not(target_os = "macos"))]
    let metal_device_available = None;

    let report = manifest.preflight(&host, metal_device_available);

    println!(
        "runtime        {} {}",
        manifest.runtime.id, manifest.runtime.version
    );
    println!(
        "guest          {} / {} / {}",
        manifest.guest.platform, manifest.guest.architecture, manifest.guest.console
    );
    println!(
        "required host  {} / {} / {}",
        manifest.host.os, manifest.host.architecture, manifest.host.graphics
    );
    println!("current host   {} / {}", host.os, host.architecture);
    println!(
        "host match     {}",
        if report.host_matches { "yes" } else { "no" }
    );
    println!(
        "metal device   {}",
        match report.metal_device_available {
            Some(true) => "available",
            Some(false) => "unavailable",
            None => "not probed",
        }
    );
    println!(
        "launch status  {}",
        if report.native_execution_ready {
            "ready"
        } else {
            "blocked"
        }
    );
    for blocker in report.blockers {
        println!("  blocker      {blocker}");
    }
    println!("no installation, download, or guest execution was attempted");
    Ok(())
}
