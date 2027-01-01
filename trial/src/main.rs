//! Ends while other threads ask for memory, in one of two ways: `trial exit` or `trial terminate`.
//! `trial many exit 2000` does it that often and counts the runs that are still there after 5 seconds.
use std::{io::Write, process::Command, thread, time::{Duration, Instant}};

#[cfg(windows)]
fn end(how: &str) -> ! {
    use windows_sys::Win32::System::{LibraryLoader::LoadLibraryA, Threading::{GetCurrentProcess, TerminateProcess}};
    unsafe { LoadLibraryA(c"crypt32.dll".as_ptr().cast()) };
    // Most of them are stopped in the middle of something when the program ends, as there are few cores.
    for seed in 1..=64usize {
        thread::spawn(move || {
            let mut kept: Vec<Vec<u8>> = (0..64).map(|_| Vec::new()).collect();
            let mut number = seed * 2_654_435_761;
            loop {
                number = number.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                kept[(number >> 20) % 64] = Vec::with_capacity(1 + (number >> 33) % 400);
            }
        });
    }
    thread::sleep(Duration::from_millis(20));
    print!("Done.");
    let _ = std::io::stdout().flush();
    if how == "terminate" { unsafe { TerminateProcess(GetCurrentProcess(), 7) }; }
    std::process::exit(7)
}
#[cfg(not(windows))]
fn end(_: &str) -> ! { std::process::exit(7) }

fn many(how: &str, times: usize) {
    let me = std::env::current_exe().unwrap();
    let workers: Vec<_> = (0..4).map(|_| {
        let (me, how) = (me.clone(), how.to_owned());
        thread::spawn(move || {
            let (mut hung, mut wrong) = (0, 0);
            for _ in 0..times / 4 {
                let mut child = Command::new(&me).arg(&how).stdout(std::process::Stdio::piped()).spawn().unwrap();
                let start = Instant::now();
                let status = loop {
                    if let Some(status) = child.try_wait().unwrap() { break Some(status); }
                    if start.elapsed() > Duration::from_secs(5) { break None; }
                    thread::sleep(Duration::from_millis(1));
                };
                match status {
                    None => { hung += 1; child.kill().unwrap(); }
                    Some(status) => {
                        let out = child.wait_with_output().unwrap().stdout;
                        if status.code() != Some(7) || out != b"Done." { wrong += 1; }
                    }
                }
            }
            (hung, wrong)
        })
    }).collect();
    let (hung, wrong) = workers.into_iter().map(|one| one.join().unwrap()).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    println!("TRIAL {how}: {hung} of {times} hung, {wrong} ended with another number or without all of their words");
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["many", how, times] => many(how, times.parse().unwrap()),
        [how] => end(how),
        _ => eprintln!("trial exit|terminate, or trial many exit|terminate <times>"),
    }
}
