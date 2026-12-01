use super::*;

fn load_rax(value: u64) -> Vec<u8> {
    let mut guest = vec![0x48, 0xb8];
    guest.extend(value.to_le_bytes());
    guest
}

#[test]
fn emits_apple_silicon_return_value_and_a_real_return() {
    let mut guest = load_rax(0x0004_0003_0002_0001);
    guest.push(0xc3);
    assert_eq!(
        lower_leaf(&guest).unwrap(),
        [0xd280_0020, 0xf2a0_0040, 0xf2c0_0060, 0xf2e0_0080, 0xd65f_03c0]
    );
}

#[test]
fn arithmetic_sign_extends_the_x86_immediate() {
    let mut guest = load_rax(0);
    guest.extend([0x48, 0x05, 0xff, 0xff, 0xff, 0xff]);
    guest.push(0xc3);
    let host = lower_leaf(&guest).unwrap();
    assert_eq!(&host[4..], &[0xd29f_ffe9, 0xf2bf_ffe9, 0xf2df_ffe9, 0xf2ff_ffe9, ADD_X0_X0_X9, RET]);
}

#[test]
fn refuses_anything_outside_the_leaf_contract() {
    assert!(lower_leaf(&[]).unwrap_err().to_string().contains("no return"));
    assert!(lower_leaf(&[0xc3]).unwrap_err().to_string().contains("initializing RAX"));
    assert!(lower_leaf(&[0x48, 0xb8, 1]).unwrap_err().to_string().contains("truncated immediate"));
    assert!(lower_leaf(&[0x48, 0x05, 1, 0, 0, 0, 0xc3]).unwrap_err().to_string().contains("uninitialized RAX"));
    let mut guest = load_rax(0);
    guest.push(0x90);
    let unsupported = lower_leaf(&guest).unwrap_err();
    let message = format!("{unsupported:#}");
    assert!(
        message.contains("unsupported guest instruction") && message.contains("0xa"),
        "unexpected unsupported-instruction error: {message}"
    );
    guest[10] = 0xc3;
    guest.push(0xc3);
    assert!(lower_leaf(&guest).unwrap_err().to_string().contains("bytes after guest return"));
    assert!(lower_leaf(&[0; MAX_LEAF_BYTES + 1]).unwrap_err().to_string().contains("exceeds"));
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod apple_silicon {
    use super::*;
    use std::ffi::{c_int, c_void};
    use std::ptr;

    const PROT_READ: c_int = 0x01;
    const PROT_WRITE: c_int = 0x02;
    const PROT_EXEC: c_int = 0x04;
    const MAP_PRIVATE: c_int = 0x0002;
    const MAP_JIT: c_int = 0x0800;
    const MAP_ANON: c_int = 0x1000;

    unsafe extern "C" {
        fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: i64) -> *mut c_void;
        fn munmap(addr: *mut c_void, len: usize) -> c_int;
        fn pthread_jit_write_protect_supported_np() -> c_int;
        fn pthread_jit_write_protect_np(enabled: c_int);
        fn sys_icache_invalidate(addr: *mut c_void, len: usize);
    }

    #[test]
    fn executes_translated_guest_code() -> Result<()> {
        let mut guest = load_rax(u64::MAX - 1);
        guest.extend([0x48, 0x05, 44, 0, 0, 0]); // wraps to 42
        guest.extend([0x48, 0x2d, 0xff, 0xff, 0xff, 0xff]); // subtract -1
        guest.push(0xc3);
        let words = lower_leaf(&guest)?;
        assert_eq!(words[13], SUB_X0_X0_X9);
        let len = std::mem::size_of_val(words.as_slice());

        // Some Apple Silicon CI environments expose MAP_JIT but do not
        // support the optional per-thread write-protection API. In that
        // case the runtime execution check cannot safely toggle JIT access;
        // the portable emitter tests above still validate the translation.
        let jit_write_protection = unsafe { pthread_jit_write_protect_supported_np() != 0 };
        if !jit_write_protection {
            eprintln!("skipping native JIT execution: thread-local JIT write protection is unavailable");
            return Ok(());
        }

        // SAFETY: Only the synthetic leaf above is run. The emitter uses
        // caller-saved X0/X9, never touches the stack, and ends with RET.
        // MAP_JIT gives this thread mutually exclusive write/execute access.
        let value = unsafe {
            let memory = mmap(ptr::null_mut(), len, PROT_READ | PROT_WRITE | PROT_EXEC,
                MAP_PRIVATE | MAP_ANON | MAP_JIT, -1, 0);
            if memory as isize == -1 {
                return Err(std::io::Error::last_os_error()).context("mapping Apple silicon JIT memory");
            }
            pthread_jit_write_protect_np(0);
            ptr::copy_nonoverlapping(words.as_ptr(), memory.cast::<u32>(), words.len());
            pthread_jit_write_protect_np(1);
            sys_icache_invalidate(memory, len);
            let entry: extern "C" fn() -> u64 = std::mem::transmute(memory);
            let result = entry();
            if munmap(memory, len) != 0 {
                return Err(std::io::Error::last_os_error()).context("unmapping Apple silicon JIT memory");
            }
            result
        };
        assert_eq!(value, 43);
        Ok(())
    }
}
