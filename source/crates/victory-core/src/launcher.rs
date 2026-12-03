//! Platform-neutral launcher metadata and conservative host preflight.
//!
//! This module deliberately does not install title payloads, download binaries,
//! or start guest code. It validates a source-owned runtime manifest and
//! reports the native execution blockers that remain.

use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

/// Versioned metadata for a native macOS runtime profile.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeManifest {
    pub schema_version: u32,
    pub runtime: RuntimeIdentity,
    pub host: HostRequirement,
    pub guest: GuestProfile,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeIdentity {
    pub id: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostRequirement {
    pub os: String,
    pub architecture: String,
    pub graphics: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuestProfile {
    pub platform: String,
    pub architecture: String,
    pub console: String,
}

/// Facts known from the process target. Metal device capability is not
/// inferred from the target triple and must be queried by a future host layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostFacts {
    pub os: String,
    pub architecture: String,
}

impl HostFacts {
    pub fn current() -> Self {
        Self {
            os: std::env::consts::OS.to_owned(),
            architecture: std::env::consts::ARCH.to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreflightReport {
    pub host_matches: bool,
    pub metal_device_available: Option<bool>,
    pub native_execution_ready: bool,
    pub blockers: Vec<&'static str>,
}

impl RuntimeManifest {
    pub fn load(path: &Path) -> Result<Self> {
        let source = std::fs::read_to_string(path)
            .with_context(|| format!("reading runtime manifest {}", path.display()))?;
        Self::parse(&source).with_context(|| format!("parsing runtime manifest {}", path.display()))
    }

    pub fn parse(source: &str) -> Result<Self> {
        let manifest: Self = toml::from_str(source).context("invalid runtime manifest TOML")?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<()> {
        anyhow::ensure!(
            self.schema_version == 1,
            "unsupported manifest schema version {}",
            self.schema_version
        );
        anyhow::ensure!(
            !self.runtime.id.trim().is_empty(),
            "runtime.id must not be empty"
        );
        anyhow::ensure!(
            !self.runtime.version.trim().is_empty(),
            "runtime.version must not be empty"
        );
        anyhow::ensure!(self.host.os == "macos", "host.os must be macos");
        anyhow::ensure!(
            self.host.architecture == "aarch64",
            "host.architecture must be aarch64"
        );
        anyhow::ensure!(self.host.graphics == "metal", "host.graphics must be metal");
        anyhow::ensure!(
            self.guest.platform == "xbox-series",
            "guest.platform must be xbox-series"
        );
        anyhow::ensure!(
            self.guest.architecture == "x86_64",
            "guest.architecture must be x86_64"
        );
        anyhow::ensure!(
            matches!(self.guest.console.as_str(), "series-x" | "series-s"),
            "guest.console must be series-x or series-s"
        );
        Ok(())
    }

    pub fn preflight(
        &self,
        host: &HostFacts,
        metal_device_available: Option<bool>,
    ) -> PreflightReport {
        let host_matches = self.host.os == host.os
            && self.host.architecture == host.architecture
            && self.host.graphics == "metal";
        let mut blockers = Vec::new();
        if !host_matches {
            blockers.push(
                "The current host does not match the manifest's macOS/aarch64/Metal requirement.",
            );
        }
        match metal_device_available {
            Some(true) => {}
            Some(false) => {
                blockers.push("No default Metal device and command queue could be created.")
            }
            None => blockers.push("A Metal device probe was not run on this host."),
        }
        blockers.push(
            "The ARM64 guest execution dispatcher is not connected to a native process lifecycle.",
        );
        blockers.push(
            "Xbox HLE services and D3D12.X-to-Metal execution are not wired into native launch.",
        );
        PreflightReport {
            host_matches,
            metal_device_available,
            native_execution_ready: false,
            blockers,
        }
    }
}

/// Stable vocabulary for a future launcher UI/progress stream. These are
/// reporting stages only; no stage currently starts or installs a runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchStage {
    ValidateManifest,
    CheckHost,
    PrepareRuntime,
    InitializeMetal,
    StartGuest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageEvent {
    pub sequence: u64,
    pub stage: LaunchStage,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r#"
schema_version = 1

[runtime]
id = "victory-native-macos"
version = "0.1.0"

[host]
os = "macos"
architecture = "aarch64"
graphics = "metal"

[guest]
platform = "xbox-series"
architecture = "x86_64"
console = "series-x"
"#;

    #[test]
    fn parses_native_macos_xbox_profile() {
        let manifest = RuntimeManifest::parse(VALID).unwrap();
        assert_eq!(manifest.runtime.id, "victory-native-macos");
        assert_eq!(manifest.guest.console, "series-x");
    }

    #[test]
    fn rejects_unknown_fields_instead_of_silently_ignoring_them() {
        let source = VALID.replace(
            "version = \"0.1.0\"",
            "version = \"0.1.0\"\ninstaller_url = \"https://example.invalid\"",
        );
        assert!(RuntimeManifest::parse(&source).is_err());
    }

    #[test]
    fn rejects_windows_host_profiles() {
        let source = VALID.replace("os = \"macos\"", "os = \"windows\"");
        assert!(RuntimeManifest::parse(&source).is_err());
    }

    #[test]
    fn preflight_never_claims_native_execution_is_ready() {
        let manifest = RuntimeManifest::parse(VALID).unwrap();
        let host = HostFacts {
            os: "macos".into(),
            architecture: "aarch64".into(),
        };
        let report = manifest.preflight(&host, Some(true));
        assert!(report.host_matches);
        assert_eq!(report.metal_device_available, Some(true));
        assert!(!report.native_execution_ready);
        assert_eq!(report.blockers.len(), 2);
    }

    #[test]
    fn reports_host_mismatch() {
        let manifest = RuntimeManifest::parse(VALID).unwrap();
        let host = HostFacts {
            os: "windows".into(),
            architecture: "x86_64".into(),
        };
        assert!(!manifest.preflight(&host, None).host_matches);
    }
}
