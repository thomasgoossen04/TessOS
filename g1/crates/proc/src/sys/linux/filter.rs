//! Classic BPF syscall allowlist with a native audit architecture check.

use super::{check, prctl};
use std::io;

#[repr(C)]
struct Instruction(u16, u8, u8, u32);

#[repr(C)]
struct Program {
    len: u16,
    code: *const Instruction,
}

pub(super) struct Filter(Vec<Instruction>);

impl Filter {
    pub(super) fn new(numbers: Vec<u32>) -> io::Result<Self> {
        let (arch, required) = if cfg!(target_arch = "x86_64") {
            (0xc000003e, [1, 59, 231])
        } else if cfg!(target_arch = "aarch64") {
            (0xc00000b7, [64, 221, 94])
        } else if cfg!(target_arch = "riscv64") {
            (0xc00000f3, [64, 221, 94])
        } else {
            return Err(io::ErrorKind::Unsupported.into());
        };
        if numbers.len() > 2045 || !required.iter().all(|n| numbers.contains(n)) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        const LOAD: u16 = 0x20;
        const EQUAL: u16 = 0x15;
        const RETURN: u16 = 0x06;
        const KILL: u32 = 0x80000000;
        const ALLOW: u32 = 0x7fff0000;
        const EPERM: u32 = 0x50001;
        let mut code = vec![
            Instruction(LOAD, 0, 0, 4),
            Instruction(EQUAL, 1, 0, arch),
            Instruction(RETURN, 0, 0, KILL),
            Instruction(LOAD, 0, 0, 0),
        ];
        for number in numbers {
            code.push(Instruction(EQUAL, 0, 1, number));
            code.push(Instruction(RETURN, 0, 0, ALLOW));
        }
        code.push(Instruction(RETURN, 0, 0, EPERM));
        Ok(Self(code))
    }

    pub(super) fn apply(&self) -> io::Result<()> {
        let program = Program {
            len: self.0.len() as u16,
            code: self.0.as_ptr(),
        };
        // SAFETY: The bounded instruction array and sock_fprog live until prctl copies them.
        check(unsafe { prctl(22, 2usize, &program as *const Program, 0usize, 0usize) })
    }
}
