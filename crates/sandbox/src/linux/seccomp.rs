//! The system calls a command in the sandbox can't use. Adapted from `seccomp.rs` of
//! codex-linux-sandbox (Apache-2.0, see NOTICE); the list and the program are our own.

use libc::c_long;

#[cfg(target_arch = "x86_64")]
const MACHINE: u32 = 0xC000_003E;
#[cfg(target_arch = "aarch64")]
const MACHINE: u32 = 0xC000_00B7;
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
compile_error!("the sandbox needs the audit number of this processor");

/// Where the kernel puts what the filter looks at.
const NUMBER: u32 = 0;
const ARCH: u32 = 4;
const fn argument(index: u32) -> u32 {
    16 + 8 * index
}

const LOAD: u16 = 0x20;
const EQUAL: u16 = 0x15;
const AT_LEAST: u16 = 0x35;
const HAS_BIT: u16 = 0x45;
const END: u16 = 0x06;

const ALLOW: u32 = 0x7fff_0000;
const KILL_PROCESS: u32 = 0x8000_0000;
const fn error(number: i32) -> u32 {
    0x0005_0000 | number as u32
}

/// New namespaces bring back powers, and with them large parts of the kernel, that a command
/// doesn't have.
const NEW_NAMESPACES: u32 = (libc::CLONE_NEWUSER
    | libc::CLONE_NEWNS
    | libc::CLONE_NEWPID
    | libc::CLONE_NEWNET
    | libc::CLONE_NEWIPC
    | libc::CLONE_NEWUTS
    | libc::CLONE_NEWCGROUP) as u32;

/// `libc` leaves this one out for ARM with musl. The number belongs to the processor, not to the C
/// library, and `libc` has it for ARM with glibc.
#[cfg(all(target_arch = "aarch64", target_env = "musl"))]
const KEXEC_FILE_LOAD: c_long = 294;
#[cfg(not(all(target_arch = "aarch64", target_env = "musl")))]
const KEXEC_FILE_LOAD: c_long = libc::SYS_kexec_file_load;

const REFUSED: &[c_long] = &[
    // The keys of the session, and programs of the system that fetch some.
    libc::SYS_add_key,
    libc::SYS_keyctl,
    libc::SYS_request_key,
    // Parts of the kernel that only its administrators need.
    libc::SYS_acct,
    libc::SYS_bpf,
    libc::SYS_delete_module,
    libc::SYS_finit_module,
    libc::SYS_init_module,
    KEXEC_FILE_LOAD,
    libc::SYS_kexec_load,
    libc::SYS_perf_event_open,
    libc::SYS_quotactl,
    libc::SYS_reboot,
    libc::SYS_swapoff,
    libc::SYS_swapon,
    libc::SYS_syslog,
    libc::SYS_userfaultfd,
    // The mounts the sandbox is made of.
    libc::SYS_fsconfig,
    libc::SYS_fsmount,
    libc::SYS_fsopen,
    libc::SYS_fspick,
    libc::SYS_mount,
    libc::SYS_mount_setattr,
    libc::SYS_move_mount,
    libc::SYS_open_by_handle_at,
    libc::SYS_open_tree,
    libc::SYS_pivot_root,
    libc::SYS_setns,
    libc::SYS_umount2,
];

/// Programs try something else when the kernel doesn't know a call, and give up when it refuses
/// one. `clone3` keeps its flags where no filter can see them, and the C library then uses
/// `clone`. `io_uring` does other calls for a program without asking any filter.
const UNKNOWN: &[c_long] =
    &[libc::SYS_clone3, libc::SYS_io_uring_enter, libc::SYS_io_uring_register, libc::SYS_io_uring_setup];

/// Kinds of sockets that stay inside the network namespace, or lead to files the mounts have
/// hidden. Others, such as those to the host of a virtual machine, lead out of it.
const SOCKETS: &[i32] = &[libc::AF_UNIX, libc::AF_INET, libc::AF_INET6, libc::AF_NETLINK];

struct Program(Vec<u8>);

impl Program {
    /// `yes` and `no` are how many steps to leave out after a comparison.
    fn step(&mut self, code: u16, yes: u8, no: u8, value: u32) {
        self.0.extend_from_slice(&code.to_ne_bytes());
        self.0.extend_from_slice(&[yes, no]);
        self.0.extend_from_slice(&value.to_ne_bytes());
    }

    fn refuse(&mut self, call: c_long, errno: i32) {
        self.step(EQUAL, 0, 1, call as u32);
        self.step(END, 0, 0, error(errno));
    }

    fn refuse_with_bits(&mut self, call: c_long, bits: u32) {
        self.step(EQUAL, 0, 4, call as u32);
        self.step(LOAD, 0, 0, argument(0));
        self.step(HAS_BIT, 0, 1, bits);
        self.step(END, 0, 0, error(libc::EPERM));
        self.step(LOAD, 0, 0, NUMBER);
    }

    fn refuse_other_sockets(&mut self, call: c_long) {
        let kinds = SOCKETS.len() as u8;
        self.step(EQUAL, 0, kinds + 3, call as u32);
        self.step(LOAD, 0, 0, argument(0));
        for (index, kind) in SOCKETS.iter().enumerate() {
            self.step(EQUAL, kinds - index as u8, 0, *kind as u32);
        }
        self.step(END, 0, 0, error(libc::EAFNOSUPPORT));
        self.step(LOAD, 0, 0, NUMBER);
    }
}

/// The filter as bubblewrap reads it.
pub fn filter() -> Vec<u8> {
    let mut program = Program(Vec::new());
    // The same number means another call when a program talks to the kernel as a 32-bit one.
    program.step(LOAD, 0, 0, ARCH);
    program.step(EQUAL, 1, 0, MACHINE);
    program.step(END, 0, 0, KILL_PROCESS);
    program.step(LOAD, 0, 0, NUMBER);
    if cfg!(target_arch = "x86_64") {
        // "x32" has the number of this machine, and the numbers of its calls start here.
        program.step(AT_LEAST, 0, 1, 0x4000_0000);
        program.step(END, 0, 0, error(libc::ENOSYS));
    }
    REFUSED.iter().for_each(|call| program.refuse(*call, libc::EPERM));
    UNKNOWN.iter().for_each(|call| program.refuse(*call, libc::ENOSYS));
    program.refuse_with_bits(libc::SYS_clone, NEW_NAMESPACES);
    program.refuse_with_bits(libc::SYS_unshare, NEW_NAMESPACES);
    program.refuse_other_sockets(libc::SYS_socket);
    program.refuse_other_sockets(libc::SYS_socketpair);
    program.step(END, 0, 0, ALLOW);
    program.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the filter the way the kernel does, on a call made up for it.
    fn verdict(arch: u32, call: c_long, argument: u32) -> u32 {
        let program = filter();
        let steps: Vec<(u16, u8, u8, u32)> = program
            .as_chunks::<8>()
            .0
            .iter()
            .map(|s| {
                let value = u32::from_ne_bytes([s[4], s[5], s[6], s[7]]);
                (u16::from_ne_bytes([s[0], s[1]]), s[2], s[3], value)
            })
            .collect();
        let (mut at, mut loaded) = (0, 0);
        loop {
            let (code, yes, no, value) = steps[at];
            at += 1;
            let holds = match code {
                LOAD => {
                    loaded = match value {
                        NUMBER => call as u32,
                        ARCH => arch,
                        16 => argument,
                        other => panic!("reads at {other}"),
                    };
                    continue;
                }
                END => return value,
                EQUAL => loaded == value,
                AT_LEAST => loaded >= value,
                HAS_BIT => loaded & value != 0,
                other => panic!("unknown step {other}"),
            };
            at += usize::from(if holds { yes } else { no });
        }
    }

    #[test]
    fn each_call_gets_its_answer() {
        let answer = |call, argument| verdict(MACHINE, call, argument);
        assert_eq!(answer(libc::SYS_read, 0), ALLOW);
        assert_eq!(answer(libc::SYS_connect, 0), ALLOW);
        assert_eq!(answer(libc::SYS_ptrace, 0), ALLOW);
        for call in REFUSED {
            assert_eq!(answer(*call, 0), error(libc::EPERM), "{call}");
        }
        for call in UNKNOWN {
            assert_eq!(answer(*call, 0), error(libc::ENOSYS), "{call}");
        }
        let thread = (libc::CLONE_VM | libc::CLONE_THREAD | libc::CLONE_SIGHAND) as u32;
        assert_eq!(answer(libc::SYS_clone, thread), ALLOW);
        assert_eq!(answer(libc::SYS_clone, libc::CLONE_NEWUSER as u32 | 17), error(libc::EPERM));
        assert_eq!(answer(libc::SYS_unshare, libc::CLONE_FILES as u32), ALLOW);
        assert_eq!(answer(libc::SYS_unshare, libc::CLONE_NEWNET as u32), error(libc::EPERM));
        for call in [libc::SYS_socket, libc::SYS_socketpair] {
            for kind in SOCKETS {
                assert_eq!(answer(call, *kind as u32), ALLOW, "{kind}");
            }
            for kind in [libc::AF_VSOCK, libc::AF_PACKET, libc::AF_ALG, libc::AF_BLUETOOTH] {
                assert_eq!(answer(call, kind as u32), error(libc::EAFNOSUPPORT), "{kind}");
            }
        }
        assert_eq!(verdict(0x4000_0003, libc::SYS_read, 0), KILL_PROCESS, "a 32-bit program");
        #[cfg(target_arch = "x86_64")]
        assert_eq!(answer(0x4000_0000 | libc::SYS_mount, 0), error(libc::ENOSYS));
    }
}
