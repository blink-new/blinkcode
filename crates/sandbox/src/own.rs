//! macOS shows the variables of every running program to every other one of the same person. No policy of a
//! sandbox covers that call: `kern.procargs2` answers whatever the rules for `sysctl` say, and shutting all of
//! `sysctl` stops Node, Go, Rust and `uname`. But the kernel leaves out the variables of a program that is
//! marked as protected, as those of the system are, and a program can mark itself.

#[cfg(any(target_os = "macos", all(test, unix)))]
use std::{
    ffi::{OsStr, OsString},
    os::unix::ffi::OsStrExt,
};

/// Before anything else. From then on nobody finds the keys that this program was started with. It isn't
/// handed on to the programs that we start.
pub fn hide_own_variables() {
    #[cfg(target_os = "macos")]
    macos::mark();
}

/// Whether a command in the sandbox could read them, for a hint to the person.
pub fn shows_own_variables() -> bool {
    #[cfg(target_os = "macos")]
    return !macos::is_marked() || macos::shows_all();
    #[cfg(not(target_os = "macos"))]
    false
}

/// The programs that Blink Code was started from, the nearest first, each with the names of its variables
/// that look like a key and that a command in the sandbox could read there. A starter of npm that stays, `npx`
/// or a shell that isn't one of the system has them for the whole session. Only macOS shows them.
pub fn parents_that_show_keys() -> Vec<(String, Vec<String>)> {
    #[cfg(target_os = "macos")]
    return macos::parents().filter_map(macos::shown_by).filter(|(_, keys)| !keys.is_empty()).collect();
    #[cfg(not(target_os = "macos"))]
    Vec::new()
}

#[cfg(target_os = "macos")]
mod macos {
    use std::{
        ffi::{c_int, c_uint, c_void},
        path::Path,
    };

    /// From `sys/codesign.h`, which has them since macOS 10.11.
    const CS_OPS_STATUS: c_uint = 0;
    const CS_OPS_MARKRESTRICT: c_uint = 8;
    const CS_RESTRICT: u32 = 0x800;
    /// From `sys/csr.h`.
    const CSR_ALLOW_UNRESTRICTED_DTRACE: u32 = 1 << 5;

    unsafe extern "C" {
        fn csops(process: libc::pid_t, what: c_uint, data: *mut c_void, size: usize) -> c_int;
        fn csr_check(what: u32) -> c_int;
    }

    /// A system that doesn't know it says no, and all goes on as before.
    pub fn mark() {
        // SAFETY: it takes no data, and changes only this process.
        unsafe { csops(0, CS_OPS_MARKRESTRICT, std::ptr::null_mut(), 0) };
    }

    pub fn is_marked() -> bool {
        let mut flags = 0_u32;
        // SAFETY: the system writes one number, which has room there.
        let done = unsafe { csops(0, CS_OPS_STATUS, (&raw mut flags).cast(), size_of_val(&flags)) };
        done == 0 && flags & CS_RESTRICT != 0
    }

    /// Where System Integrity Protection is off, the mark counts for nothing.
    pub fn shows_all() -> bool {
        // SAFETY: only asks for a setting of the system.
        unsafe { csr_check(CSR_ALLOW_UNRESTRICTED_DTRACE) == 0 }
    }

    /// Up to the first program of the system, which has no parent.
    pub fn parents() -> impl Iterator<Item = i32> {
        // SAFETY: only asks for a number.
        let first = Some(unsafe { libc::getppid() });
        std::iter::successors(first, |process| parent_of(*process)).take_while(|process| *process > 1)
    }

    fn parent_of(process: i32) -> Option<i32> {
        // SAFETY: numbers only, for which zero is a value.
        let mut about: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = size_of_val(&about) as i32;
        // SAFETY: the struct belongs to this question, and is as long as we say.
        let filled =
            unsafe { libc::proc_pidinfo(process, libc::PROC_PIDTBSDINFO, 0, (&raw mut about).cast(), size) };
        (filled == size).then(|| i32::try_from(about.pbi_ppid).ok())?
    }

    /// The name of a program, and of those of its variables that look like a key.
    pub fn shown_by(process: i32) -> Option<(String, Vec<String>)> {
        let mut what = [libc::CTL_KERN, libc::KERN_PROCARGS2, process];
        let mut all = vec![0_u8; 1 << 20];
        let mut size = all.len();
        // SAFETY: the system writes no more than there is room for, and says how much it was.
        let done = unsafe {
            libc::sysctl(
                what.as_mut_ptr(),
                3,
                all.as_mut_ptr().cast(),
                &raw mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        all.truncate(if done == 0 { size } else { 0 });
        let (program, variables) = super::read(&all)?;
        let name = Path::new(&program).file_name()?.to_string_lossy().into_owned();
        let keys = blinkcode_config::keys_among(&variables);
        Some((name, keys.into_iter().map(|key| key.to_string_lossy().into_owned()).collect()))
    }
}

/// The answer of the kernel: how many arguments there are, the program, some zeros, the arguments and the
/// variables, each with a zero at its end.
#[cfg(any(target_os = "macos", all(test, unix)))]
fn read(all: &[u8]) -> Option<(OsString, Vec<(OsString, OsString)>)> {
    let text = |bytes: &[u8]| OsStr::from_bytes(bytes).to_owned();
    let (count, rest) = all.split_first_chunk()?;
    let count = usize::try_from(i32::from_ne_bytes(*count)).ok()?;
    let end = rest.iter().position(|byte| *byte == 0)?;
    let (program, rest) = rest.split_at(end);
    let start = rest.iter().position(|byte| *byte != 0).unwrap_or(rest.len());
    let variables = rest[start..].split(|byte| *byte == 0).skip(count).take_while(|entry| !entry.is_empty());
    let pair = |entry: &[u8]| {
        let at = entry.iter().position(|byte| *byte == b'=')?;
        Some((text(&entry[..at]), text(&entry[at + 1..])))
    };
    Some((text(program), variables.filter_map(pair).collect()))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_answer_of_the_kernel_is_read() {
        let all = |count: i32, rest: &[u8]| [&count.to_ne_bytes(), rest].concat();
        let (program, variables) = read(&all(2, b"/bin/x\0\0\0\0x\0-e\0A=1\0B=2=3\0\0rest=1\0")).unwrap();
        assert_eq!(program, "/bin/x");
        assert_eq!(variables, [("A".into(), "1".into()), ("B".into(), "2=3".into())]);
        // What a protected program shows.
        assert_eq!(read(&all(1, b"/bin/zsh\0\0-zsh\0")).unwrap().1, []);
        for odd in [&b""[..], b"\0\0", &all(1, b""), &all(-1, b"x\0y\0"), &all(9, b"x"), &all(9, b"x\0y\0")] {
            assert!(read(odd).is_none_or(|(_, variables)| variables.is_empty()), "{odd:?}");
        }
    }
}
