//! Data-only model of the scalar Windows x64 guest call layout.
//!
//! This does not emit a trampoline, execute a call, capture a live CPU
//! context, or translate pointers. It is deliberately limited to scalar
//! integer and f64 arguments for call marshalling; register preservation and
//! call transitions are represented as ordinary data for tests before an
//! executable ARM64 bridge exists.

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


/// Scalar return value supported by the current data-only ABI model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestScalarReturn {
    Integer(u64),
    F64Bits(u64),
}

/// Windows x64 scalar return registers after a guest call.
///
/// Integer results use RAX; f64 results use XMM0. This is descriptive state
/// only and does not perform a host call or convert a host return value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GuestReturnRegisters {
    pub rax: Option<u64>,
    pub xmm0: Option<u64>,
}

impl GuestReturnRegisters {
    /// Represent one supported scalar result in its guest return register.
    pub fn from_scalar(value: GuestScalarReturn) -> Self {
        match value {
            GuestScalarReturn::Integer(bits) => Self {
                rax: Some(bits),
                xmm0: None,
            },
            GuestScalarReturn::F64Bits(bits) => Self {
                rax: None,
                xmm0: Some(bits),
            },
        }
    }
}

/// Address-level description of a caller stack prepared for one guest call.
///
/// caller_rsp is the 16-byte-aligned RSP after the caller has reserved the
/// outgoing area and immediately before CALL. CALL then places the return
/// address at callee_entry_rsp = caller_rsp - 8. At callee entry, the home
/// area starts at [RSP + 8], and the fifth argument starts at [RSP + 40].
/// Addresses are checked for overflow; this type does not read or write them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuestStackLayout {
    pub caller_rsp: u64,
    pub callee_entry_rsp: u64,
    pub return_address_slot: u64,
    pub home_space_start: u64,
    pub first_stack_argument: Option<u64>,
    pub stack_argument_count: usize,
    pub allocation_bytes: usize,
}

impl GuestStackLayout {
    /// Describe the guest stack addresses for a previously marshalled frame.
    ///
    /// The caller's RSP must be 16-byte aligned immediately before CALL.
    /// This validates address arithmetic only; it does not allocate guest
    /// memory, store a return address, or modify CPU state.
    pub fn for_call(caller_rsp: u64, frame: &GuestCallFrame) -> Result<Self> {
        ensure!(
            caller_rsp % STACK_ALIGNMENT as u64 == 0,
            "guest caller RSP must be 16-byte aligned"
        );
        let stack_argument_bytes = frame
            .stack_argument_count
            .checked_mul(STACK_SLOT_BYTES)
            .context("guest stack argument size overflows")?;
        let required_bytes = HOME_SPACE_BYTES
            .checked_add(stack_argument_bytes)
            .context("guest call stack size overflows")?;
        ensure!(
            frame.stack_allocation_bytes >= required_bytes
                && frame.stack_allocation_bytes % STACK_ALIGNMENT == 0
                && frame.stack_bytes.len() == frame.stack_allocation_bytes,
            "guest call frame has an invalid stack allocation"
        );
        let callee_entry_rsp = caller_rsp
            .checked_sub(8)
            .context("guest caller RSP cannot hold a return-address slot")?;
        let first_stack_argument = if frame.stack_argument_count == 0 {
            None
        } else {
            Some(
                caller_rsp
                    .checked_add(HOME_SPACE_BYTES as u64)
                    .context("guest first stack argument address overflows")?,
            )
        };
        if frame.stack_argument_count > 0 {
            let final_argument_bytes = (frame.stack_argument_count - 1)
                .checked_mul(STACK_SLOT_BYTES)
                .context("guest final stack argument offset overflows")?;
            let final_offset = HOME_SPACE_BYTES
                .checked_add(final_argument_bytes)
                .context("guest final stack argument offset overflows")?;
            caller_rsp
                .checked_add(final_offset as u64)
                .context("guest final stack argument address overflows")?;
        }

        Ok(Self {
            caller_rsp,
            callee_entry_rsp,
            return_address_slot: callee_entry_rsp,
            home_space_start: caller_rsp,
            first_stack_argument,
            stack_argument_count: frame.stack_argument_count,
            allocation_bytes: frame.stack_allocation_bytes,
        })
    }
}

#[cfg(test)]
mod return_and_stack_tests {
    use super::*;

    #[test]
    fn scalar_return_values_use_the_expected_guest_register() {
        assert_eq!(
            GuestReturnRegisters::from_scalar(GuestScalarReturn::Integer(0x1234)),
            GuestReturnRegisters {
                rax: Some(0x1234),
                xmm0: None,
            }
        );
        assert_eq!(
            GuestReturnRegisters::from_scalar(GuestScalarReturn::F64Bits(0x3ff0_0000_0000_0000)),
            GuestReturnRegisters {
                rax: None,
                xmm0: Some(0x3ff0_0000_0000_0000),
            }
        );
    }

    #[test]
    fn describes_aligned_caller_and_callee_stack_addresses() {
        let frame = marshal_windows_x64(&[
            GuestScalarArg::Integer(1),
            GuestScalarArg::Integer(2),
            GuestScalarArg::Integer(3),
            GuestScalarArg::Integer(4),
            GuestScalarArg::Integer(5),
            GuestScalarArg::Integer(6),
        ])
        .unwrap();
        let layout = GuestStackLayout::for_call(0x1_0000, &frame).unwrap();

        assert_eq!(layout.caller_rsp, 0x1_0000);
        assert_eq!(layout.callee_entry_rsp, 0x0fff8);
        assert_eq!(layout.return_address_slot, 0x0fff8);
        assert_eq!(layout.home_space_start, 0x1_0000);
        assert_eq!(layout.first_stack_argument, Some(0x1_0020));
        assert_eq!(layout.stack_argument_count, 2);
        assert_eq!(layout.allocation_bytes, 48);
        assert_eq!(layout.callee_entry_rsp + 8, layout.home_space_start);
    }

    #[test]
    fn rejects_misaligned_or_overflowing_stack_addresses() {
        let frame = marshal_windows_x64(&[GuestScalarArg::Integer(1)]).unwrap();
        assert!(GuestStackLayout::for_call(0x1008, &frame)
            .unwrap_err()
            .to_string()
            .contains("16-byte aligned"));
        assert!(GuestStackLayout::for_call(0, &frame).is_err());

        let stack_args = marshal_windows_x64(&[
            GuestScalarArg::Integer(1),
            GuestScalarArg::Integer(2),
            GuestScalarArg::Integer(3),
            GuestScalarArg::Integer(4),
            GuestScalarArg::Integer(5),
        ])
        .unwrap();
        assert!(GuestStackLayout::for_call(u64::MAX - 15, &stack_args).is_err());

        let mut malformed = stack_args;
        malformed.stack_argument_count = usize::MAX;
        assert!(GuestStackLayout::for_call(0x1_0000, &malformed).is_err());
    }
}


/// Indexes in the x86-64 general-purpose register file used by this model.
#[repr(usize)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestGpr {
    Rax = 0,
    Rcx = 1,
    Rdx = 2,
    Rbx = 3,
    Rsp = 4,
    Rbp = 5,
    Rsi = 6,
    Rdi = 7,
    R8 = 8,
    R9 = 9,
    R10 = 10,
    R11 = 11,
    R12 = 12,
    R13 = 13,
    R14 = 14,
    R15 = 15,
}

/// Complete register storage used by the data-only call-boundary tests.
///
/// XMM registers are stored as raw 128-bit byte arrays so snapshots preserve
/// exact bits. This is not a live CPU context and is not connected to a JIT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestRegisterState {
    pub gpr: [u64; 16],
    pub xmm: [[u8; 16]; 16],
    pub rip: u64,
    pub rflags: u64,
}

impl Default for GuestRegisterState {
    fn default() -> Self {
        Self {
            gpr: [0; 16],
            xmm: [[0; 16]; 16],
            rip: 0,
            rflags: 2,
        }
    }
}

/// Windows x64 nonvolatile registers that a callee must preserve.
///
/// The GPR order is RBX, RBP, RSI, RDI, RSP, and R12-R15. XMM6-XMM15 are
/// nonvolatile across Windows x64 calls. Only the low 128 bits are represented
/// because this model does not include AVX upper-vector state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestNonVolatileSnapshot {
    pub gpr: [u64; 9],
    pub xmm: [[u8; 16]; 10],
}

impl GuestRegisterState {
    /// Capture the Windows x64 callee-preserved register subset.
    pub fn snapshot_nonvolatile(&self) -> GuestNonVolatileSnapshot {
        let gpr_indices = [
            GuestGpr::Rbx as usize,
            GuestGpr::Rbp as usize,
            GuestGpr::Rsi as usize,
            GuestGpr::Rdi as usize,
            GuestGpr::Rsp as usize,
            GuestGpr::R12 as usize,
            GuestGpr::R13 as usize,
            GuestGpr::R14 as usize,
            GuestGpr::R15 as usize,
        ];
        let mut gpr = [0; 9];
        for (saved, index) in gpr.iter_mut().zip(gpr_indices) {
            *saved = self.gpr[index];
        }

        let mut xmm = [[0; 16]; 10];
        xmm.copy_from_slice(&self.xmm[6..16]);
        GuestNonVolatileSnapshot { gpr, xmm }
    }

    /// Restore only the Windows x64 callee-preserved subset.
    ///
    /// Volatile registers, RIP, and RFLAGS are deliberately left untouched;
    /// their call semantics are handled by a future execution dispatcher.
    pub fn restore_nonvolatile(&mut self, snapshot: &GuestNonVolatileSnapshot) {
        let gpr_indices = [
            GuestGpr::Rbx as usize,
            GuestGpr::Rbp as usize,
            GuestGpr::Rsi as usize,
            GuestGpr::Rdi as usize,
            GuestGpr::Rsp as usize,
            GuestGpr::R12 as usize,
            GuestGpr::R13 as usize,
            GuestGpr::R14 as usize,
            GuestGpr::R15 as usize,
        ];
        for (index, saved) in gpr_indices.into_iter().zip(snapshot.gpr) {
            self.gpr[index] = saved;
        }
        self.xmm[6..16].copy_from_slice(&snapshot.xmm);
    }
}

#[cfg(test)]
mod preservation_tests {
    use super::*;

    #[test]
    fn snapshot_and_restore_preserves_windows_nonvolatile_registers() {
        let mut caller = GuestRegisterState::default();
        for (index, value) in caller.gpr.iter_mut().enumerate() {
            *value = 0x1000 + index as u64;
        }
        for (register, bytes) in caller.xmm.iter_mut().enumerate() {
            for (lane, byte) in bytes.iter_mut().enumerate() {
                *byte = (register * 16 + lane) as u8;
            }
        }
        let saved = caller.snapshot_nonvolatile();

        let mut after_call = caller.clone();
        after_call.gpr.fill(0xdead);
        after_call.xmm.fill([0xad; 16]);
        after_call.rip = 0xfeed;
        after_call.rflags = 0x246;

        after_call.restore_nonvolatile(&saved);

        for register in [
            GuestGpr::Rbx,
            GuestGpr::Rbp,
            GuestGpr::Rsi,
            GuestGpr::Rdi,
            GuestGpr::Rsp,
            GuestGpr::R12,
            GuestGpr::R13,
            GuestGpr::R14,
            GuestGpr::R15,
        ] {
            assert_eq!(
                after_call.gpr[register as usize],
                caller.gpr[register as usize]
            );
        }
        assert_eq!(&after_call.xmm[6..16], &caller.xmm[6..16]);
    }

    #[test]
    fn restore_leaves_volatile_registers_and_control_state_untouched() {
        let caller = GuestRegisterState::default();
        let saved = caller.snapshot_nonvolatile();
        let mut after_call = GuestRegisterState::default();
        after_call.gpr[GuestGpr::Rax as usize] = 0x1234;
        after_call.gpr[GuestGpr::Rcx as usize] = 0x5678;
        after_call.gpr[GuestGpr::R11 as usize] = 0x9abc;
        after_call.xmm[0] = [0x11; 16];
        after_call.xmm[5] = [0x55; 16];
        after_call.rip = 0xfeed;
        after_call.rflags = 0x246;

        after_call.restore_nonvolatile(&saved);

        assert_eq!(after_call.gpr[GuestGpr::Rax as usize], 0x1234);
        assert_eq!(after_call.gpr[GuestGpr::Rcx as usize], 0x5678);
        assert_eq!(after_call.gpr[GuestGpr::R11 as usize], 0x9abc);
        assert_eq!(after_call.xmm[0], [0x11; 16]);
        assert_eq!(after_call.xmm[5], [0x55; 16]);
        assert_eq!(after_call.rip, 0xfeed);
        assert_eq!(after_call.rflags, 0x246);
    }
}


/// Data-only description of one guest call/return transition.
///
/// This records the caller's preserved registers and the synthetic return
/// address. It does not write the return address to guest memory, execute CALL
/// or RET, or transfer control to either address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestCallTransition {
    pub stack: GuestStackLayout,
    pub callee_entry: u64,
    pub return_address: u64,
    preserved: GuestNonVolatileSnapshot,
}

impl GuestCallTransition {
    /// Prepare a call transition from the caller's current register state.
    ///
    /// The caller's RSP must match a valid pre-CALL stack layout. The callee
    /// and return addresses are recorded as guest virtual addresses only.
    pub fn begin(
        caller: &GuestRegisterState,
        frame: &GuestCallFrame,
        callee_entry: u64,
        return_address: u64,
    ) -> Result<Self> {
        let caller_rsp = caller.gpr[GuestGpr::Rsp as usize];
        let stack = GuestStackLayout::for_call(caller_rsp, frame)?;
        Ok(Self {
            stack,
            callee_entry,
            return_address,
            preserved: caller.snapshot_nonvolatile(),
        })
    }

    /// Represent entering the callee by updating RIP and RSP in the model.
    ///
    /// The return-address slot is described by stack, but guest memory is
    /// not modified and the callee is not executed.
    pub fn enter_callee(&self, registers: &mut GuestRegisterState) {
        registers.gpr[GuestGpr::Rsp as usize] = self.stack.callee_entry_rsp;
        registers.rip = self.callee_entry;
    }

    /// Represent RET by restoring nonvolatile registers and the continuation.
    ///
    /// Volatile registers, including RAX and XMM0 return values, are left as
    /// supplied by the modeled callee. RFLAGS is also left untouched.
    pub fn return_from_callee(&self, registers: &mut GuestRegisterState) {
        registers.restore_nonvolatile(&self.preserved);
        registers.rip = self.return_address;
    }
}

#[cfg(test)]
mod call_transition_tests {
    use super::*;

    #[test]
    fn models_callee_entry_and_return_without_clobbering_return_values() {
        let frame = marshal_windows_x64(&[
            GuestScalarArg::Integer(1),
            GuestScalarArg::Integer(2),
            GuestScalarArg::Integer(3),
            GuestScalarArg::Integer(4),
            GuestScalarArg::Integer(5),
        ])
        .unwrap();
        let mut caller = GuestRegisterState::default();
        caller.gpr[GuestGpr::Rsp as usize] = 0x20_000;
        caller.gpr[GuestGpr::Rbx as usize] = 0xaaaa;
        caller.gpr[GuestGpr::R15 as usize] = 0xbbbb;
        caller.xmm[6] = [0x66; 16];

        let transition =
            GuestCallTransition::begin(&caller, &frame, 0x40_000, 0x30_000).unwrap();
        assert_eq!(transition.stack.callee_entry_rsp, 0x1_fff8);

        let mut callee = caller.clone();
        transition.enter_callee(&mut callee);
        assert_eq!(callee.rip, 0x40_000);
        assert_eq!(callee.gpr[GuestGpr::Rsp as usize], 0x1_fff8);

        // Model a callee that changes preserved and volatile state and returns
        // an integer in RAX plus an f64 bit pattern in XMM0.
        callee.gpr[GuestGpr::Rbx as usize] = 0xdead;
        callee.gpr[GuestGpr::R15 as usize] = 0xbeef;
        callee.xmm[6] = [0xad; 16];
        callee.gpr[GuestGpr::Rax as usize] = 0x1234;
        callee.xmm[0] = [0x42; 16];
        callee.rflags = 0x246;

        transition.return_from_callee(&mut callee);

        assert_eq!(callee.rip, 0x30_000);
        assert_eq!(callee.gpr[GuestGpr::Rsp as usize], 0x20_000);
        assert_eq!(callee.gpr[GuestGpr::Rbx as usize], 0xaaaa);
        assert_eq!(callee.gpr[GuestGpr::R15 as usize], 0xbbbb);
        assert_eq!(callee.xmm[6], [0x66; 16]);
        assert_eq!(callee.gpr[GuestGpr::Rax as usize], 0x1234);
        assert_eq!(callee.xmm[0], [0x42; 16]);
        assert_eq!(callee.rflags, 0x246);
    }

    #[test]
    fn rejects_a_caller_stack_pointer_that_does_not_match_the_layout() {
        let frame = marshal_windows_x64(&[]).unwrap();
        let mut caller = GuestRegisterState::default();
        caller.gpr[GuestGpr::Rsp as usize] = 0x20_008;
        assert!(GuestCallTransition::begin(&caller, &frame, 0x40_000, 0x30_000).is_err());
    }
}


/// Bounded guest stack memory backed by the shared guest address-space model.
///
/// The stack grows toward lower addresses. Its region is mapped read/write
/// in an owned GuestAddressSpace; it is never executable guest or host memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestStack {
    base: u64,
    top: u64,
    space: crate::guest_memory::GuestAddressSpace,
    rsp: u64,
}

impl GuestStack {
    /// Allocate a zero-filled guest stack whose base and upper bound are
    /// 16-byte aligned.
    pub fn new(base: u64, size: usize) -> Result<Self> {
        ensure!(size > 0, "guest stack size must be nonzero");
        ensure!(
            base % STACK_ALIGNMENT as u64 == 0,
            "guest stack base must be 16-byte aligned"
        );
        let size_u64 = u64::try_from(size).context("guest stack size exceeds address width")?;
        let top = base
            .checked_add(size_u64)
            .context("guest stack upper bound overflows")?;
        ensure!(
            top % STACK_ALIGNMENT as u64 == 0,
            "guest stack upper bound must be 16-byte aligned"
        );

        let mut space = crate::guest_memory::GuestAddressSpace::new();
        space.map_zeroed(
            base,
            size,
            crate::guest_memory::GuestMemoryPermissions::READ_WRITE,
        )?;
        Ok(Self { base, top, space, rsp: top })
    }

    pub fn base(&self) -> u64 { self.base }

    pub fn top(&self) -> u64 { self.top }

    pub fn rsp(&self) -> u64 { self.rsp }

    /// Borrow the complete address space that backs this stack.
    ///
    /// Other guest regions, such as a mapped image, can be added to this same
    /// address space as long as their virtual ranges do not overlap.
    pub fn address_space(&self) -> &crate::guest_memory::GuestAddressSpace {
        &self.space
    }

    /// Mutably borrow the address space that backs this stack.
    pub fn address_space_mut(&mut self) -> &mut crate::guest_memory::GuestAddressSpace {
        &mut self.space
    }

    pub fn read_guest(&self, address: u64, length: usize) -> Result<&[u8]> {
        self.space.read(address, length)
    }

    pub fn write_guest(&mut self, address: u64, data: &[u8]) -> Result<()> {
        self.space.write(address, data)
    }

    /// Reserve an outgoing call area, write its arguments and return address,
    /// and move RSP to the modeled callee-entry position.
    ///
    /// The caller's current RSP must be 16-byte aligned. The call frame is
    /// written at the caller RSP after reserving its outgoing area; CALL's
    /// return address is written eight bytes below that. On success, RSP is
    /// the callee-entry RSP (eight modulo sixteen).
    pub fn push_call(
        &mut self,
        frame: &GuestCallFrame,
        return_address: u64,
    ) -> Result<GuestStackLayout> {
        ensure!(
            self.rsp % STACK_ALIGNMENT as u64 == 0,
            "guest caller RSP must be 16-byte aligned before CALL"
        );
        let allocation = u64::try_from(frame.stack_allocation_bytes)
            .context("guest call allocation exceeds address width")?;
        let caller_rsp = self
            .rsp
            .checked_sub(allocation)
            .context("guest stack underflows while reserving call frame")?;
        let layout = GuestStackLayout::for_call(caller_rsp, frame)?;

        // Validate both ranges before mutating either, so a malformed frame
        // cannot leave a partially written call record.
        let frame_end = caller_rsp
            .checked_add(frame.stack_bytes.len() as u64)
            .context("guest call frame range overflows")?;
        let return_end = layout.return_address_slot
            .checked_add(8)
            .context("guest return-address range overflows")?;
        ensure!(caller_rsp >= self.base && frame_end <= self.top, "guest call frame exceeds stack bounds");
        ensure!(layout.return_address_slot >= self.base && return_end <= self.top, "guest return address exceeds stack bounds");

        self.space.write(caller_rsp, &frame.stack_bytes)?;
        self.space.write(layout.return_address_slot, &return_address.to_le_bytes())?;
        self.rsp = layout.callee_entry_rsp;
        Ok(layout)
    }

    /// Read the return address at callee-entry RSP and model the RET pop.
    pub fn return_from_call(&mut self) -> Result<u64> {
        ensure!(
            self.rsp % STACK_ALIGNMENT as u64 == 8,
            "guest RSP is not at a Windows x64 callee-entry position"
        );
        let mut bytes = [0; 8];
        bytes.copy_from_slice(self.space.read(self.rsp, 8)?);
        let return_address = u64::from_le_bytes(bytes);
        self.rsp = self
            .rsp
            .checked_add(8)
            .context("guest RSP overflows while returning from call")?;
        Ok(return_address)
    }
}

#[cfg(test)]
mod guest_stack_tests {
    use super::*;

    #[test]
    fn writes_call_frame_and_return_address_into_bounded_guest_stack() {
        let frame = marshal_windows_x64(&[
            GuestScalarArg::Integer(1),
            GuestScalarArg::Integer(2),
            GuestScalarArg::Integer(3),
            GuestScalarArg::Integer(4),
            GuestScalarArg::Integer(5),
            GuestScalarArg::Integer(6),
        ])
        .unwrap();
        let mut stack = GuestStack::new(0x1000, 0x1000).unwrap();
        let layout = stack.push_call(&frame, 0xfeed_beef).unwrap();

        assert_eq!(layout.caller_rsp, 0x1fd0);
        assert_eq!(layout.callee_entry_rsp, 0x1fc8);
        assert_eq!(stack.rsp(), 0x1fc8);
        assert_eq!(
            u64::from_le_bytes(stack.read_guest(0x1fc8, 8).unwrap().try_into().unwrap()),
            0xfeed_beef
        );
        assert_eq!(
            u64::from_le_bytes(stack.read_guest(0x1ff0, 8).unwrap().try_into().unwrap()),
            5
        );
        assert_eq!(
            u64::from_le_bytes(stack.read_guest(0x1ff8, 8).unwrap().try_into().unwrap()),
            6
        );

        assert_eq!(stack.return_from_call().unwrap(), 0xfeed_beef);
        assert_eq!(stack.rsp(), 0x1fd0);
    }

    #[test]
    fn rejects_stack_underflow_and_out_of_range_memory_access() {
        let frame = marshal_windows_x64(&[]).unwrap();
        let mut too_small = GuestStack::new(0x1000, 0x20).unwrap();
        assert!(too_small.push_call(&frame, 0x1234).is_err());

        let mut stack = GuestStack::new(0x2000, 0x100).unwrap();
        assert!(stack.return_from_call().is_err());
        assert!(stack.read_guest(0x1fff, 1).is_err());
        assert!(stack.read_guest(0x2100, 1).is_err());
        assert!(stack.write_guest(0x20ff, &[1, 2]).is_err());
    }

    #[test]
    fn requires_aligned_stack_bounds() {
        assert!(GuestStack::new(0x1001, 0x100).is_err());
        assert!(GuestStack::new(0x1000, 0x101).is_err());
        assert!(GuestStack::new(0x1000, 0).is_err());
        assert!(GuestStack::new(u64::MAX - 15, 0x20).is_err());
    }
}
