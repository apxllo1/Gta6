use std::path::Path;

use anyhow::Result;
use victory_core::launcher::{HostFacts, RuntimeManifest};

pub(crate) fn check(path: &Path) -> Result<()> {
    let manifest = RuntimeManifest::load(path)?;
    let host = HostFacts::current();
    let report = manifest.preflight(&host);

    println!("runtime        {} {}", manifest.runtime.id, manifest.runtime.version);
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
