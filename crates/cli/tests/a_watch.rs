//! Only for a look, never for main. On Windows all tests that run at one moment stand still together now and then. This
//! watches over them and tells where each program stands then, down to the function.
#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::undocumented_unsafe_blocks,
    reason = "only for a look"
)]

mod support;

use std::{
    collections::BTreeMap,
    fmt::Write as _,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

use blinkcode_testkit::Reply;
use support::*;
use tokio::io::{AsyncRead, AsyncReadExt};
use windows_sys::Win32::{
    Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::{
            Debug::{
                AddrModeFlat, CONTEXT, CONTEXT_FULL_AMD64, GetThreadContext, STACKFRAME64, SYMBOL_INFO,
                SYMOPT_DEFERRED_LOADS, SYMOPT_UNDNAME, StackWalk64, SymCleanup, SymFromAddr,
                SymFunctionTableAccess64, SymGetModuleBase64, SymInitializeW, SymSetOptions,
            },
            ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
            },
        },
        SystemInformation::IMAGE_FILE_MACHINE_AMD64,
        Threading::{
            GetProcessIoCounters, GetProcessTimes, IO_COUNTERS, OpenProcess, OpenThread, PROCESS_ALL_ACCESS,
            PROCESS_QUERY_LIMITED_INFORMATION, ResumeThread, SuspendThread, THREAD_GET_CONTEXT,
            THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME,
        },
    },
};

/// So long nothing comes or goes before it counts as a standstill.
const STANDS: Duration = Duration::from_secs(6);
/// A start that hasn't ended by then gets a picture, and a second one after the same time.
const SILENT: Duration = Duration::from_secs(6);
const GIVES_UP: Duration = Duration::from_secs(200);

fn clock() -> String {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs() % 86_400;
    format!("{:02}:{:02}:{:02}", now / 3600, now / 60 % 60, now % 60)
}

struct Seen {
    took: Duration,
    /// When it printed something beside the line about its log.
    first: Option<Duration>,
    ended: bool,
}

type Printed = Arc<Mutex<Vec<(Duration, &'static str, String)>>>;

async fn hear(mut pipe: impl AsyncRead + Unpin, name: &'static str, begun: Instant, printed: Printed) {
    let mut some = [0; 4096];
    while let Ok(count @ 1..) = pipe.read(&mut some).await {
        let text = String::from_utf8_lossy(&some[..count]).into_owned();
        printed.lock().unwrap().push((begun.elapsed(), name, text));
    }
}

/// One start of the released program, in a home of its own, with one question and one answer.
async fn start_of(released: &Path) -> Seen {
    let stage = Stage::new([Reply::text("Done.")]).await;
    // Each start has a new home, and would ask npm for a new version.
    let own = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("settings.json"), r#"{"updates": {"check": false}}"#).unwrap();
    let log = stage.home.path().join("debug.log");
    let like = stage.command(&["-p", "read", "--trust", "--debug-file", log.to_str().unwrap()]);
    let like = like.as_std();
    let mut program = tokio::process::Command::new(released);
    program.args(like.get_args()).current_dir(like.get_current_dir().unwrap()).env_clear();
    program.envs(like.get_envs().filter_map(|(name, value)| Some((name, value?))));
    program.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let begun = Instant::now();
    let mut child = program.spawn().unwrap();
    let started = begun.elapsed();
    let printed = Printed::default();
    let hearers = [
        tokio::spawn(hear(child.stdout.take().unwrap(), "out", begun, Arc::clone(&printed))),
        tokio::spawn(hear(child.stderr.take().unwrap(), "err", begun, Arc::clone(&printed))),
    ];
    let pid = child.id().unwrap();
    let (mut pictures, mut ended) = (0, true);
    while tokio::time::timeout(SILENT, child.wait()).await.is_err() {
        pictures += 1;
        if pictures <= 2 {
            let mut text = format!(
                "==== PICTURE {pictures} at {} of {:.1} s after the start (which took {:.1} s), asked {} times\n",
                clock(),
                begun.elapsed().as_secs_f32(),
                started.as_secs_f32(),
                stage.asked().len()
            );
            for (at, pipe, said) in printed.lock().unwrap().iter() {
                writeln!(text, "-- printed after {:.1} s on {pipe}: {}", at.as_secs_f32(), said.trim_end())
                    .unwrap();
            }
            let log = std::fs::read_to_string(&log).unwrap_or_else(|error| format!("no log: {error}"));
            writeln!(text, "-- its own log:\n{}", log.trim_end()).unwrap();
            text.push_str(&picture(pid));
            println!("{text}==== END OF PICTURE");
        }
        if begun.elapsed() > GIVES_UP {
            ended = false;
            child.kill().await.ok();
            break;
        }
    }
    let took = begun.elapsed();
    for hearer in hearers {
        tokio::time::timeout(Duration::from_secs(3), hearer).await.ok();
    }
    let first =
        printed.lock().unwrap().iter().find(|(_, _, text)| !text.contains("is written to")).map(|one| one.0);
    if took > Duration::from_secs(5) {
        println!(
            "SLOW at {}: {:.1} s, first word {:?}, by itself: {ended}",
            clock(),
            took.as_secs_f32(),
            first.map(|first| first.as_secs_f32())
        );
    }
    Seen { took, first, ended }
}

fn told(times: &[Seen]) -> String {
    let mut all: Vec<f32> = times.iter().map(|one| one.took.as_secs_f32()).collect();
    all.sort_by(f32::total_cmp);
    let at = |part: usize| all[(all.len() * part / 100).min(all.len() - 1)];
    let silent = times.iter().filter(|one| one.first.is_none_or(|first| first > SILENT)).count();
    let stuck = times.iter().filter(|one| !one.ended).count();
    format!(
        "{:5} starts, half below {:5.2} s, 95% below {:5.2} s, longest {:6.2} s, silent for 6 s: {silent}, never ended: {stuck}",
        all.len(),
        at(50),
        at(95),
        at(100)
    )
}

fn programs_in(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            programs_in(&path, found);
        } else if path.extension().is_some_and(|end| end == "exe") {
            found.push(path);
        }
    }
}

/// The program that people get from npm: one start after the other with nothing beside it, and then four at once.
#[tokio::test(flavor = "multi_thread")]
async fn the_released_one() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("released");
    std::fs::create_dir_all(&folder).unwrap();
    let npm = std::process::Command::new("cmd")
        .args([
            "/c",
            "npm",
            "install",
            "--no-audit",
            "--no-fund",
            "--prefix",
            folder.to_str().unwrap(),
            "blinkcode@0.1.9",
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    println!("npm: {} {}", String::from_utf8_lossy(&npm.stdout), String::from_utf8_lossy(&npm.stderr));
    let mut found = Vec::new();
    programs_in(&folder, &mut found);
    println!("programs: {found:?}");
    let released = found.into_iter().find(|path| path.to_str().unwrap().contains("blinkcode")).unwrap();
    let said = std::process::Command::new(&released).arg("--version").output().unwrap();
    println!(
        "RELEASED {} cores {:?}",
        String::from_utf8_lossy(&said.stdout).trim(),
        std::thread::available_parallelism()
    );
    for (at_once, minutes) in [(1, 30), (4, 25)] {
        let until = Instant::now() + Duration::from_secs(minutes * 60);
        let loops = (0..at_once).map(|_| {
            let released = released.clone();
            tokio::spawn(async move {
                let mut seen = Vec::new();
                while Instant::now() < until {
                    let from = clock();
                    seen.push((from, start_of(&released).await));
                }
                seen
            })
        });
        let mut all = Vec::new();
        for one in loops.collect::<Vec<_>>() {
            all.extend(one.await.unwrap());
        }
        all.sort_by(|one, other| other.1.took.cmp(&one.1.took));
        let longest: Vec<String> = all
            .iter()
            .take(40)
            .map(|(from, one)| format!("{:.2} s at {from}", one.took.as_secs_f32()))
            .collect();
        let times: Vec<Seen> = all.into_iter().map(|one| one.1).collect();
        println!("RESULT released, {at_once} at once: {}", told(&times));
        println!("LONGEST released, {at_once} at once: {}", longest.join(", "));
    }
}

/// Beside all the others: says when nothing has come or gone among the programs of the tests for a while, and where each
/// `blinkcode` stands then. It ends with the last of them.
#[test]
fn watches_over_the_others() {
    println!("cores: {:?}", std::thread::available_parallelism());
    let me = std::process::id();
    let runner = processes().iter().find(|one| one.pid == me).unwrap().parent;
    let over = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let probes = vec![
        probe("sleeping 50 ms", 1.0, &over, || std::thread::sleep(Duration::from_millis(50))),
        probe("cmd /c exit", 2.0, &over, || {
            std::process::Command::new("cmd").args(["/c", "exit"]).stdin(Stdio::null()).status().unwrap();
        }),
        probe("blinkcode --version", 2.0, &over, || {
            let mut program = std::process::Command::new(env!("CARGO_BIN_EXE_blinkcode"));
            program.arg("--version").stdin(Stdio::null()).stdout(Stdio::null()).status().unwrap();
        }),
        probe("writing 4 KB through to the disk", 1.0, &over, || {
            use std::io::Write as _;
            let mut file = tempfile::tempfile().unwrap();
            file.write_all(&[7; 4096]).unwrap();
            file.sync_all().unwrap();
        }),
        probe("reading 4 KB past the cache", 1.0, &over, reads_past_the_cache),
        probe("opening a connection to itself", 1.0, &over, || {
            let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            drop(std::net::TcpStream::connect(door.local_addr().unwrap()).unwrap());
        }),
        who_works(&over),
    ];
    let (mut last, mut since, mut told, mut alone) = (Vec::new(), Instant::now(), 0, 0);
    while alone < 40 && told < 14 {
        std::thread::sleep(Duration::from_millis(500));
        let all = processes();
        let tests: Vec<u32> =
            all.iter().filter(|one| one.parent == runner && one.pid != me).map(|one| one.pid).collect();
        alone = if tests.is_empty() { alone + 1 } else { 0 };
        let mut family = Vec::new();
        for test in &tests {
            family.extend(family_of(*test, &all));
        }
        family.sort_unstable();
        if family != last {
            (last, since) = (family, Instant::now());
            continue;
        }
        if tests.len() < 2 || since.elapsed() < STANDS {
            continue;
        }
        told += 1;
        let names = |pid: &u32| all.iter().find(|one| one.pid == *pid).map_or("?", |one| &one.name);
        let mut text = format!(
            "==== STANDSTILL {told} at {}: nothing came or went for {:.1} s\n",
            clock(),
            since.elapsed().as_secs_f32()
        );
        for test in &tests {
            let all: Vec<String> =
                family_of(*test, &all).iter().map(|pid| format!("{} {pid}", names(pid))).collect();
            writeln!(text, "-- {}", all.join(" > ")).unwrap();
        }
        for pid in last.iter().filter(|pid| names(pid) == "blinkcode.exe") {
            if !family_of(*pid, &all).is_empty() {
                text.push_str(&picture(*pid));
            }
        }
        println!("{text}==== END OF STANDSTILL at {}", clock());
        since = Instant::now() + Duration::from_secs(4);
    }
    over.store(true, std::sync::atomic::Ordering::Relaxed);
    probes.into_iter().for_each(|probe| probe.join().unwrap());
}

/// A process and all that it started, and what those started.
fn family_of(pid: u32, all: &[Process]) -> Vec<u32> {
    let (mut family, mut at) = (vec![pid], 0);
    while at < family.len() {
        let parent = family[at];
        family.extend(all.iter().filter(|one| one.parent == parent && one.pid != parent).map(|one| one.pid));
        at += 1;
    }
    family
}

type Over = Arc<std::sync::atomic::AtomicBool>;

/// Does one small thing again and again, and says when it took longer than it may.
fn probe(
    name: &'static str,
    may: f32,
    over: &Over,
    does: impl Fn() + Send + 'static,
) -> std::thread::JoinHandle<()> {
    let over = Arc::clone(over);
    std::thread::spawn(move || {
        let (mut times, mut all) = (0_u32, Duration::ZERO);
        while !over.load(std::sync::atomic::Ordering::Relaxed) {
            let (from, begun) = (clock(), Instant::now());
            does();
            let took = begun.elapsed();
            (times, all) = (times + 1, all + took);
            if took.as_secs_f32() > may {
                println!("PROBE {name}: {:.1} s from {from} to {}", took.as_secs_f32(), clock());
            }
            std::thread::sleep(Duration::from_millis(700));
        }
        println!("PROBE {name}: {times} times, {:.3} s each", all.as_secs_f32() / times.max(1) as f32);
    })
}

#[repr(C, align(4096))]
struct Page([u8; 4096]);

fn reads_past_the_cache() {
    use std::{
        io::{Read as _, Seek as _},
        os::windows::fs::OpenOptionsExt as _,
    };
    const NO_BUFFERING: u32 = 0x2000_0000;
    let program = env!("CARGO_BIN_EXE_blinkcode");
    let mut file = std::fs::OpenOptions::new().read(true).custom_flags(NO_BUFFERING).open(program).unwrap();
    let pages = file.metadata().unwrap().len() / 4096;
    let some = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_micros() as u64 % pages;
    file.seek(std::io::SeekFrom::Start(some * 4096)).unwrap();
    let mut page = Box::new(Page([0; 4096]));
    file.read(&mut page.0).unwrap();
}

/// A line every 4 seconds: which programs used the processor, and which read and wrote.
fn who_works(over: &Over) -> std::thread::JoinHandle<()> {
    let over = Arc::clone(over);
    std::thread::spawn(move || {
        let mut before: BTreeMap<u32, (f64, u64)> = BTreeMap::new();
        let mut last = Instant::now();
        while !over.load(std::sync::atomic::Ordering::Relaxed) {
            std::thread::sleep(Duration::from_secs(4));
            let passed = last.elapsed().as_secs_f64();
            last = Instant::now();
            let all = processes();
            let now: BTreeMap<u32, (f64, u64)> = all
                .iter()
                .filter_map(|one| Some((one.pid, (worked(one.pid)?, moved(one.pid).unwrap_or(0)))))
                .collect();
            let mut used: BTreeMap<&str, (f64, f64)> = BTreeMap::new();
            for one in &all {
                let Some((work, bytes)) = now.get(&one.pid) else { continue };
                let (old_work, old_bytes) = before.get(&one.pid).copied().unwrap_or((0.0, 0));
                let sum = used.entry(&one.name).or_default();
                sum.0 += (work - old_work).max(0.0) / passed;
                sum.1 += bytes.saturating_sub(old_bytes) as f64 / 1e6 / passed;
            }
            let mut line = format!("WORK {} after {passed:.1} s, {} processes;", clock(), all.len());
            let mut by: Vec<_> = used.iter().filter(|(name, _)| !name.contains("Idle")).collect();
            by.sort_by(|one, other| other.1.0.total_cmp(&one.1.0));
            for (name, (cores, _)) in by.iter().take(5).filter(|one| one.1.0 > 0.03) {
                write!(line, " {name} {cores:.2}").unwrap();
            }
            by.sort_by(|one, other| other.1.1.total_cmp(&one.1.1));
            line.push_str(" | MB/s:");
            for (name, (_, bytes)) in by.iter().take(3).filter(|one| one.1.1 > 0.5) {
                write!(line, " {name} {bytes:.0}").unwrap();
            }
            println!("{line}");
            before = now;
        }
    })
}

/// Bytes read and written.
fn moved(pid: u32) -> Option<u64> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut told: IO_COUNTERS = std::mem::zeroed();
        let fine = GetProcessIoCounters(process, &mut told) != 0;
        CloseHandle(process);
        fine.then_some(told.ReadTransferCount + told.WriteTransferCount)
    }
}

struct Process {
    pid: u32,
    parent: u32,
    name: String,
    threads: u32,
}

fn processes() -> Vec<Process> {
    let mut all = Vec::new();
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        let mut one: PROCESSENTRY32W = std::mem::zeroed();
        one.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = list != INVALID_HANDLE_VALUE && Process32FirstW(list, &mut one) != 0;
        while more {
            let end = one.szExeFile.iter().position(|letter| *letter == 0).unwrap_or(one.szExeFile.len());
            all.push(Process {
                pid: one.th32ProcessID,
                parent: one.th32ParentProcessID,
                name: String::from_utf16_lossy(&one.szExeFile[..end]),
                threads: one.cntThreads,
            });
            more = Process32NextW(list, &mut one) != 0;
        }
        CloseHandle(list);
    }
    all
}

/// Seconds of processor time.
fn worked(pid: u32) -> Option<f64> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut made, mut gone, mut kernel, mut user) = (zero, zero, zero, zero);
        let fine = GetProcessTimes(process, &mut made, &mut gone, &mut kernel, &mut user) != 0;
        CloseHandle(process);
        let of = |time: FILETIME| {
            (u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)) as f64 / 1e7
        };
        fine.then(|| of(kernel) + of(user))
    }
}

/// Who works now, and where the program and all that it started stand.
fn picture(pid: u32) -> String {
    let before: BTreeMap<u32, f64> =
        processes().iter().filter_map(|one| Some((one.pid, worked(one.pid)?))).collect();
    std::thread::sleep(Duration::from_secs(2));
    let all = processes();
    let mut text = String::new();
    let mut busy: Vec<(f64, &Process)> = all
        .iter()
        .filter_map(|one| {
            Some(((worked(one.pid)? - before.get(&one.pid).copied().unwrap_or(0.0)) / 2.0, one))
        })
        .collect();
    busy.sort_by(|one, other| other.0.total_cmp(&one.0));
    writeln!(text, "-- {} processes. Who worked in the last 2 s, in cores:", all.len()).unwrap();
    for (cores, one) in busy.iter().take(10).filter(|(cores, _)| *cores > 0.01) {
        writeln!(text, "   {cores:5.2} {} {}", one.pid, one.name).unwrap();
    }
    let mut family = vec![pid];
    let mut at = 0;
    while at < family.len() {
        let parent = family[at];
        family.extend(all.iter().filter(|one| one.parent == parent && one.pid != parent).map(|one| one.pid));
        at += 1;
    }
    for one in family {
        let Some(process) = all.iter().find(|process| process.pid == one) else {
            writeln!(text, "-- {one} is gone").unwrap();
            continue;
        };
        writeln!(
            text,
            "-- {} {} started by {}, {} threads, {:.2} s of work",
            process.pid,
            process.name,
            process.parent,
            process.threads,
            worked(one).unwrap_or(-1.0)
        )
        .unwrap();
        stacks(one, &mut text);
    }
    text
}

#[repr(C, align(16))]
struct Aligned(CONTEXT);

#[repr(C)]
struct Named {
    about: SYMBOL_INFO,
    more: [u8; 1024],
}

/// Every thread of a process, from where it stands outwards.
fn stacks(pid: u32, text: &mut String) {
    unsafe {
        let process = OpenProcess(PROCESS_ALL_ACCESS, 0, pid);
        if process.is_null() {
            writeln!(text, "   can't be looked into: {}", std::io::Error::last_os_error()).unwrap();
            return;
        }
        SymSetOptions(SYMOPT_UNDNAME | SYMOPT_DEFERRED_LOADS);
        let folder = Path::new(env!("CARGO_BIN_EXE_blinkcode")).parent().unwrap();
        let folder: Vec<u16> = folder.to_str().unwrap().encode_utf16().chain([0]).collect();
        SymInitializeW(process, folder.as_ptr(), 1);
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        let mut one: THREADENTRY32 = std::mem::zeroed();
        one.dwSize = size_of::<THREADENTRY32>() as u32;
        // Many threads stand at the same place.
        let mut places: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        let mut more = list != INVALID_HANDLE_VALUE && Thread32First(list, &mut one) != 0;
        while more {
            if one.th32OwnerProcessID == pid {
                places.entry(stack(process, one.th32ThreadID)).or_default().push(one.th32ThreadID);
            }
            more = Thread32Next(list, &mut one) != 0;
        }
        CloseHandle(list);
        SymCleanup(process);
        CloseHandle(process);
        for (place, threads) in places {
            writeln!(text, "   threads {threads:?}\n{place}").unwrap();
        }
    }
}

unsafe fn stack(process: HANDLE, id: u32) -> String {
    let mut text = String::new();
    unsafe {
        let thread = OpenThread(THREAD_GET_CONTEXT | THREAD_SUSPEND_RESUME | THREAD_QUERY_INFORMATION, 0, id);
        if thread.is_null() || SuspendThread(thread) == u32::MAX {
            return format!("      can't be stopped: {}", std::io::Error::last_os_error());
        }
        let mut context = Aligned(std::mem::zeroed());
        context.0.ContextFlags = CONTEXT_FULL_AMD64;
        if GetThreadContext(thread, &mut context.0) != 0 {
            let mut frame: STACKFRAME64 = std::mem::zeroed();
            for (place, value) in [
                (&mut frame.AddrPC, context.0.Rip),
                (&mut frame.AddrFrame, context.0.Rbp),
                (&mut frame.AddrStack, context.0.Rsp),
            ] {
                (place.Offset, place.Mode) = (value, AddrModeFlat);
            }
            for _ in 0..48 {
                let went = StackWalk64(
                    u32::from(IMAGE_FILE_MACHINE_AMD64),
                    process,
                    thread,
                    &mut frame,
                    (&raw mut context.0).cast(),
                    None,
                    Some(SymFunctionTableAccess64),
                    Some(SymGetModuleBase64),
                    None,
                );
                if went == 0 || frame.AddrPC.Offset == 0 {
                    break;
                }
                let mut named: Named = std::mem::zeroed();
                named.about.SizeOfStruct = size_of::<SYMBOL_INFO>() as u32;
                named.about.MaxNameLen = 1000;
                let mut past = 0;
                if SymFromAddr(process, frame.AddrPC.Offset, &mut past, &mut named.about) == 0 {
                    writeln!(text, "      {:#x}", frame.AddrPC.Offset).unwrap();
                    continue;
                }
                let letters = std::slice::from_raw_parts(
                    named.about.Name.as_ptr().cast::<u8>(),
                    named.about.NameLen as usize,
                );
                writeln!(text, "      {}+{past:#x}", String::from_utf8_lossy(letters)).unwrap();
            }
        }
        ResumeThread(thread);
        CloseHandle(thread);
    }
    text
}
