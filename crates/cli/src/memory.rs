//! The memory of the program for Linux that npm has. Everywhere else the one of the system is good, and nothing here does
//! anything.
//!
//! What musl has for it serves one thread after the other, and 50 agents took twice as long with it. So the program has
//! mimalloc: naming a function of it links it, and then its `malloc` is the one that our code and all C code use. The
//! crate `mimalloc` isn't needed for that: it copies a part of itself to every place that asks for memory, 1 MB in all.

use std::time::Duration;

/// So long nothing has to happen until what is free goes back to the system. `/undo` and agents never leave such a gap.
pub const QUIET: Duration = Duration::from_secs(1);

/// Before anything else in `main`.
pub fn begin() {
    #[cfg(target_env = "musl")]
    ours::begin();
}

/// Gives back what is free, when nobody waits. Each thread has free memory of its own, so each of the runtime does it.
pub fn give_back() {
    #[cfg(target_env = "musl")]
    for _ in 0..tokio::runtime::Handle::current().metrics().num_workers() {
        tokio::spawn(async {
            ours::collect();
            // Else the same thread takes the next one, too.
            std::thread::sleep(Duration::from_micros(300));
        });
    }
}

#[cfg(target_env = "musl")]
mod ours {
    use std::ffi::{c_int, c_void};

    use libmimalloc_sys::{
        mi_collect, mi_option_arena_purge_min_size, mi_option_purge_delay, mi_option_set, mi_register_error,
    };

    pub fn begin() {
        // SAFETY: they only keep numbers and the address of a function, and no other thread runs yet.
        unsafe {
            // In milliseconds. At once, `/undo` of 50,000 files took more than twice as long.
            mi_option_set(mi_option_purge_delay, 10);
            // In KB. By itself it gives back only whole pieces of 2 MB, so that large pages stay whole.
            mi_option_set(mi_option_arena_purge_min_size, 64);
            mi_register_error(Some(end_at_a_double_free), std::ptr::null_mut());
        }
    }

    pub fn collect() {
        // SAFETY: any thread may call it at any time.
        unsafe { mi_collect(true) };
    }

    /// With musl it ends the program. mimalloc notices it too, and would go on. A damaged list it ends by itself.
    unsafe extern "C" fn end_at_a_double_free(error: c_int, _: *mut c_void) {
        // Its number for that and for nothing else.
        if error == rustix::io::Errno::AGAIN.raw_os_error() {
            std::process::abort();
        }
    }
}

#[cfg(all(test, target_env = "musl"))]
#[allow(clippy::unwrap_used, reason = "only tests use this")]
mod tests {
    use std::{os::unix::process::ExitStatusExt, process::Command};

    use libmimalloc_sys::{mi_any_heap_contains, mi_free, mi_malloc};

    /// Else the linker has taken the one of musl, and nothing but the time would say so.
    #[test]
    fn memory_is_the_one_we_link() {
        let ours = Box::new([0_u8; 64]);
        // SAFETY: only asks whose the address is.
        assert!(unsafe { mi_any_heap_contains(ours.as_ptr().cast()) });
    }

    /// Four threads had 125 MB, and some of it is still in use. It lies between the rest, as in real work: never 2 MB in
    /// one piece are free.
    #[test]
    fn what_is_free_goes_back_when_nobody_waits() {
        const PIECE: usize = 40 << 10;
        super::begin();
        let resident = || -> usize {
            let pages = std::fs::read_to_string("/proc/self/statm").unwrap();
            pages.split(' ').nth(1).unwrap().parse::<usize>().unwrap() * 4 / 1024
        };
        let runtime =
            tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap();
        runtime.block_on(async {
            let work = (0..4).map(|_| {
                tokio::spawn(async {
                    let all: Vec<Vec<u8>> = (0..800).map(|_| vec![1; PIECE]).collect();
                    all.into_iter().step_by(40).collect::<Vec<_>>()
                })
            });
            let mut in_use = Vec::new();
            for one in work.collect::<Vec<_>>() {
                in_use.push(one.await.unwrap());
            }
            super::give_back();
            tokio::time::sleep(super::QUIET / 4).await;
            let left = resident();
            assert!(left < 70, "{left} MB");
            drop(in_use);
        });
    }

    #[test]
    fn a_double_free_ends_the_program() {
        let itself = std::env::current_exe().unwrap();
        let args = ["--exact", "memory::tests::frees_twice", "--ignored"];
        let ended = Command::new(itself).args(args).output().unwrap();
        assert_eq!(ended.status.signal(), Some(6), "{ended:?}");
    }

    #[test]
    #[ignore = "the program that the test above starts"]
    fn frees_twice() {
        super::begin();
        // SAFETY: this is the mistake itself. mimalloc notices it before anything else uses the block.
        unsafe {
            let block = mi_malloc(64);
            mi_free(block);
            mi_free(block);
        }
    }
}
