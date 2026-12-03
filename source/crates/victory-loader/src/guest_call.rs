//! Explicit, non-executing contracts for guest import calls.
//!
//! PE imports do not contain enough information to infer a callable signature.
//! Call contracts must therefore be supplied by a trusted title/HLE interface
//! description. This module validates scalar arguments and prepares the
//! existing Windows x64 data-only frame model; it never calls guest or host code.

use anyhow::{ensure, Result};

use crate::guest_abi::{marshal_windows_x64, GuestCallFrame, GuestScalarArg};
use crate::import_inventory::{GuestCallTargetBinding, GuestCallTargetCandidate};

/// Calling convention selected by an explicit interface contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestCallAbi {
    WindowsX64,
}

/// Scalar argument class declared by an interface contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestScalarKind {
    Integer,
    F64,
}

/// Return register class declared by an interface contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestReturnKind {
    Void,
    Integer,
    F64,
}

/// Explicit signature metadata; it is never inferred from a PE import name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestCallSignature {
    pub arguments: Vec<GuestScalarKind>,
    pub return_kind: GuestReturnKind,
}

/// One resolved import paired with an explicit ABI/signature declaration.
///
/// Constructing a contract does not make the target executable or callable.
/// Delay-load imports must first pass through the runtime's delay-load
/// resolution path rather than being treated as eagerly callable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestCallContract {
    pub binding: GuestCallTargetBinding,
    pub abi: GuestCallAbi,
    pub signature: GuestCallSignature,
}

/// Validated scalar frame plus the identity of the target it is intended for.
///
/// This is a preparation result only. It contains no host function pointer,
/// executable thunk, or CPU transition state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedGuestCall {
    pub binding: GuestCallTargetBinding,
    pub frame: GuestCallFrame,
    pub return_kind: GuestReturnKind,
}

impl GuestCallContract {
    /// Create a contract only for a resolved, non-delay import.
    pub fn new(
        binding: GuestCallTargetBinding,
        abi: GuestCallAbi,
        signature: GuestCallSignature,
    ) -> Result<Self> {
        ensure!(
            !matches!(&binding.target, GuestCallTargetCandidate::Unresolved),
            "cannot create a call contract for an unresolved import"
        );
        ensure!(
            !binding.delay_load,
            "delay-load imports require runtime resolution before call-contract creation"
        );
        Ok(Self {
            binding,
            abi,
            signature,
        })
    }

    /// Validate scalar kinds and prepare the Windows x64 argument frame.
    ///
    /// This does not allocate/write a guest stack, enter guest code, or invoke
    /// an HLE implementation.
    pub fn prepare(&self, arguments: &[GuestScalarArg]) -> Result<PreparedGuestCall> {
        ensure!(
            arguments.len() == self.signature.arguments.len(),
            "guest call argument count does not match its declared signature"
        );
        for (index, (argument, expected)) in arguments
            .iter()
            .zip(&self.signature.arguments)
            .enumerate()
        {
            let matches = matches!(
                (argument, expected),
                (GuestScalarArg::Integer(_), GuestScalarKind::Integer)
                    | (GuestScalarArg::F64Bits(_), GuestScalarKind::F64)
            );
            ensure!(
                matches,
                "guest call argument {index} does not match its declared scalar kind"
            );
        }

        // Only the currently modelled Windows x64 ABI is supported.
        let frame = match self.abi {
            GuestCallAbi::WindowsX64 => marshal_windows_x64(arguments)?,
        };
        Ok(PreparedGuestCall {
            binding: self.binding.clone(),
            frame,
            return_kind: self.signature.return_kind,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import_inventory::{GuestVirtualAddress, GuestCallTargetCandidate};
    use crate::GuestModuleId;
    use victory_pe::ImportSymbol;

    fn binding(target: GuestCallTargetCandidate, delay_load: bool) -> GuestCallTargetBinding {
        GuestCallTargetBinding {
            importer: GuestModuleId::from_raw(2),
            dll: "console-api.dll".into(),
            symbol: ImportSymbol::Ordinal(7),
            iat_slot_rva: 0x2040,
            delay_load,
            target,
        }
    }

    fn resolved_binding() -> GuestCallTargetBinding {
        binding(
            GuestCallTargetCandidate::TitleExport {
                module_id: GuestModuleId::from_raw(1),
                address: GuestVirtualAddress::from_raw(0x1000),
            },
            false,
        )
    }

    #[test]
    fn prepares_only_explicitly_typed_scalar_arguments() {
        let contract = GuestCallContract::new(
            resolved_binding(),
            GuestCallAbi::WindowsX64,
            GuestCallSignature {
                arguments: vec![GuestScalarKind::Integer, GuestScalarKind::F64],
                return_kind: GuestReturnKind::Integer,
            },
        )
        .unwrap();

        let prepared = contract
            .prepare(&[
                GuestScalarArg::Integer(0x1234),
                GuestScalarArg::F64Bits(0x4009_21fb_5444_2d18),
            ])
            .unwrap();

        assert_eq!(prepared.binding.iat_slot_rva, 0x2040);
        assert_eq!(prepared.frame.integer_registers[0], Some(0x1234));
        assert_eq!(
            prepared.frame.float_registers[1],
            Some(0x4009_21fb_5444_2d18)
        );
        assert_eq!(prepared.return_kind, GuestReturnKind::Integer);
    }

    #[test]
    fn rejects_argument_count_and_kind_mismatches() {
        let contract = GuestCallContract::new(
            resolved_binding(),
            GuestCallAbi::WindowsX64,
            GuestCallSignature {
                arguments: vec![GuestScalarKind::Integer],
                return_kind: GuestReturnKind::Void,
            },
        )
        .unwrap();

        assert!(contract.prepare(&[]).is_err());
        assert!(contract
            .prepare(&[GuestScalarArg::F64Bits(0x3ff0_0000_0000_0000)])
            .is_err());
    }

    #[test]
    fn rejects_unresolved_and_delay_load_targets() {
        let signature = GuestCallSignature {
            arguments: Vec::new(),
            return_kind: GuestReturnKind::Void,
        };
        assert!(GuestCallContract::new(
            binding(GuestCallTargetCandidate::Unresolved, false),
            GuestCallAbi::WindowsX64,
            signature.clone(),
        )
        .is_err());
        assert!(GuestCallContract::new(
            binding(
                GuestCallTargetCandidate::HleExport {
                    module_name: "console-api.dll".into(),
                    symbol: ImportSymbol::Ordinal(7),
                },
                true,
            ),
            GuestCallAbi::WindowsX64,
            signature,
        )
        .is_err());
    }
}
