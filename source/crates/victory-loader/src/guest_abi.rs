//! Data-only model of the scalar Windows x64 guest call layout.
//!
//! This does not emit a trampoline, execute a call, preserve a CPU context, or
//! translate pointers. It is deliberately limited to scalar integer and f64
//! arguments so the positional register and stack rules can be tested before
//! an executable ARM64 bridge exists.

use anyhow::{Context, Result, ensure};

/// One supported scalar argument in the guest Windows x64 ABI subset.
///
/// Floating-point values are represented by their raw IEEE-754 bits so this
/// type does not depend on host floating-point conversions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestScalarArg {
    Integer(u64),
    F64Bits(u64),
}

/// The four positional integer argument registers in the Windows x64 ABI.
pub const INTEGER_ARGUMENT_REGISTERS: [&str; 4] = ["RCX", "RDX", "R8", "R9"];

/// One outgoing Windows x64 scalar call frame, represented as data.
///
/// Register arrays are indexed by the argument's original position. A float
/// in position 1 occupies XMM1; it does not shift a later integer into RDX.
/// stack_bytes begins at the caller's pre-call RSP and includes the 32-byte
/// home/shadow area. The return address pushed by CALL is not included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestCallFrame {
    /// Integer arguments in positions 0 through 3, otherwise None.
    pub integer_registers: [Option<u64>; 4],
    /// Floating-point arguments in positions 0 through 3, otherwise None.
    pub float_registers: [Option<u64>; 4],
    /// Home space followed by stack arguments, all little-endian.
    pub stack_bytes: Vec<u8>,
    /// Total caller stack allocation, rounded up to a 16-byte multiple.
    pub stack_allocation_bytes: usize,
    /// Number of arguments placed in memory after the first four positions.
    pub stack_argument_count: usize,
}

/// Maximum scalar argument count accepted by this testable ABI model.
pub const MAX_SCALAR_ARGUMENTS: usize = 64;
const HOME_SPACE_BYTES: usize = 32;
const STACK_SLOT_BYTES: usize = 8;
const STACK_ALIGNMENT: usize = 16;

/// Marshal scalar arguments according to the positional Windows x64 ABI.
///
/// This models the guest call layout only. It does not make the frame
/// executable or adapt it to the ARM64 host ABI. Arguments after position 3
/// occupy eight-byte slots after the 32-byte home area. The allocation size
/// is rounded up to 16 bytes; the execution backend remains responsible for
/// arranging the actual guest stack and return address.
pub fn marshal_windows_x64(args: &[GuestScalarArg]) -> Result<GuestCallFrame> {
    ensure!(
        args.len() <= MAX_SCALAR_ARGUMENTS,
        "guest call has {} arguments; maximum is {}",
        args.len(),
        MAX_SCALAR_ARGUMENTS
    );

    let stack_argument_count = args.len().saturating_sub(4);
    let used_stack_bytes = HOME_SPACE_BYTES
        .checked_add(
            stack_argument_count
                .checked_mul(STACK_SLOT_BYTES)
                .context("guest stack argument size overflows")?,
        )
        .context("guest call stack size overflows")?;
    let stack_allocation_bytes = used_stack_bytes
        .checked_add(STACK_ALIGNMENT - 1)
        .context("guest stack alignment overflows")?
        / STACK_ALIGNMENT
        * STACK_ALIGNMENT;

    let mut stack_bytes = Vec::new();
    stack_bytes
        .try_reserve_exact(stack_allocation_bytes)
        .context("allocating guest call frame")?;
    stack_bytes.resize(stack_allocation_bytes, 0);

    let mut integer_registers = [None; 4];
    let mut float_registers = [None; 4];

    for (position, argument) in args.iter().copied().enumerate() {
        if position < 4 {
            match argument {
                GuestScalarArg::Integer(bits) => integer_registers[position] = Some(bits),
                GuestScalarArg::F64Bits(bits) => float_registers[position] = Some(bits),
            }
        } else {
            let offset = HOME_SPACE_BYTES
                .checked_add((position - 4) * STACK_SLOT_BYTES)
                .context("guest stack argument offset overflows")?;
            let bits = match argument {
                GuestScalarArg::Integer(bits) | GuestScalarArg::F64Bits(bits) => bits,
            };
            stack_bytes[offset..offset + STACK_SLOT_BYTES]
                .copy_from_slice(&bits.to_le_bytes());
        }
    }

    Ok(GuestCallFrame {
        integer_registers,
        float_registers,
        stack_bytes,
        stack_allocation_bytes,
        stack_argument_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_positional_registers_without_compacting_mixed_arguments() {
        let frame = marshal_windows_x64(&[
            GuestScalarArg::Integer(0x11),
            GuestScalarArg::F64Bits(0x4009_21fb_5444_2d18),
            GuestScalarArg::Integer(0x33),
            GuestScalarArg::F64Bits(0x3ff0_0000_0000_0000),
        ])
        .unwrap();

        assert_eq!(frame.integer_registers, [Some(0x11), None, Some(0x33), None]);
        assert_eq!(
            frame.float_registers,
            [None, Some(0x4009_21fb_5444_2d18), None, Some(0x3ff0_0000_0000_0000)]
        );
        assert_eq!(frame.stack_argument_count, 0);
        assert_eq!(frame.stack_allocation_bytes, 32);
        assert_eq!(frame.stack_bytes, [0; 32]);
    }

    #[test]
    fn places_fifth_and_later_arguments_after_home_space() {
        let frame = marshal_windows_x64(&[
            GuestScalarArg::Integer(1),
            GuestScalarArg::Integer(2),
            GuestScalarArg::Integer(3),
            GuestScalarArg::Integer(4),
            GuestScalarArg::Integer(5),
            GuestScalarArg::F64Bits(0x4009_21fb_5444_2d18),
        ])
        .unwrap();

        assert_eq!(frame.stack_argument_count, 2);
        assert_eq!(frame.stack_allocation_bytes, 48);
        assert_eq!(&frame.stack_bytes[..32], &[0; 32]);
        assert_eq!(
            u64::from_le_bytes(frame.stack_bytes[32..40].try_into().unwrap()),
            5
        );
        assert_eq!(
            u64::from_le_bytes(frame.stack_bytes[40..48].try_into().unwrap()),
            0x4009_21fb_5444_2d18
        );
    }

    #[test]
    fn rounds_stack_allocation_to_sixteen_bytes() {
        for (count, expected) in [(4, 32), (5, 48), (6, 48), (7, 64), (8, 64)] {
            let args = vec![GuestScalarArg::Integer(7); count];
            let frame = marshal_windows_x64(&args).unwrap();
            assert_eq!(frame.stack_allocation_bytes, expected);
            assert_eq!(frame.stack_allocation_bytes % 16, 0);
            assert_eq!(frame.stack_bytes.len(), expected);
        }
    }

    #[test]
    fn rejects_argument_lists_outside_the_test_contract() {
        let args = vec![GuestScalarArg::Integer(0); MAX_SCALAR_ARGUMENTS + 1];
        assert!(marshal_windows_x64(&args)
            .unwrap_err()
            .to_string()
            .contains("maximum is 64"));
    }
}
