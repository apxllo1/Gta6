//! First execution milestone for Apple silicon: lower a self-contained guest
//! leaf to a host `fn() -> u64`. This is deliberately not an x86 function ABI:
//! there is no guest stack, memory, flag state, or control flow besides return.

use anyhow::{Context, Result, bail, ensure};

const MAX_LEAF_BYTES: usize = 256;
const RET: u32 = 0xd65f_03c0;
const ADD_X0_X0_X9: u32 = 0x8b09_0000;
const SUB_X0_X0_X9: u32 = 0xcb09_0000;

/// Lower `mov rax, imm64`, `add/sub rax, imm32`, and a final `ret`.
/// Arithmetic is modulo 2^64. The only observable output of this leaf is RAX;
/// arithmetic flags cannot be read or carried out of this interface.
/// Reject every unsupported opcode and require an initialized RAX at return.
pub fn lower_leaf(guest: &[u8]) -> Result<Vec<u32>> {
    ensure!(guest.len() <= MAX_LEAF_BYTES, "guest leaf exceeds {MAX_LEAF_BYTES} bytes");
    let mut tail = guest;
    let mut initialized = false;
    let mut host = Vec::new();
    while let Some((&opcode, rest)) = tail.split_first() {
        let offset = guest.len() - tail.len();
        tail = rest;
        match (opcode, tail.first().copied()) {
            (0x48, Some(0xb8)) => {
                tail = &tail[1..];
                let imm = u64::from_le_bytes(take(&mut tail, offset)?);
                constant(&mut host, 0, imm);
                initialized = true;
            }
            (0x48, Some(arithmetic @ (0x05 | 0x2d))) => {
                tail = &tail[1..];
                let imm = i32::from_le_bytes(take(&mut tail, offset)?) as i64 as u64;
                ensure!(initialized, "uninitialized RAX read at guest offset {offset:#x}");
                constant(&mut host, 9, imm);
                host.push(if arithmetic == 0x05 { ADD_X0_X0_X9 } else { SUB_X0_X0_X9 });
            }
            (0xc3, _) => {
                ensure!(tail.is_empty(), "unexpected bytes after guest return at {offset:#x}");
                ensure!(initialized, "guest leaf returned without initializing RAX");
                host.push(RET);
                return Ok(host);
            }
            _ => bail!("unsupported guest instruction at guest offset {offset:#x} (first byte {opcode:#04x})"),
        }
    }
    bail!("guest leaf has no return")
}

fn take<const N: usize>(tail: &mut &[u8], offset: usize) -> Result<[u8; N]> {
    let (bytes, rest) = tail.split_first_chunk::<N>()
        .with_context(|| format!("truncated immediate at guest offset {offset:#x}"))?;
    *tail = rest;
    Ok(*bytes)
}

fn constant(out: &mut Vec<u32>, register: u32, value: u64) {
    // MOVZ sets the low halfword and clears the rest; MOVK replaces each
    // additional halfword without disturbing the ones already set.
    for halfword in 0..4 {
        let bits = ((value >> (halfword * 16)) & 0xffff) as u32;
        let opcode = if halfword == 0 { 0xd280_0000 } else { 0xf280_0000 };
        out.push(opcode | (halfword << 21) | (bits << 5) | register);
    }
}

#[cfg(test)]
mod tests;
