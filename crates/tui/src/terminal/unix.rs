//! The terminal on macOS and Linux.
//!
//! One thread reads the keyboard and the signals, for all sessions one after the other. [`restore`] is the way
//! back: it uses only calls that are safe in a signal handler, and it works once.

use std::{
    ffi::CString,
    io,
    os::{fd::RawFd, unix::ffi::OsStrExt},
    path::Path,
    ptr,
    sync::{
        Condvar, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicI32, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use super::{
    inbox::{Inbox, Message},
    modes::{self, Kind},
};

/// The settings the shell had. Written once, before anything is changed.
static BEFORE: OnceLock<libc::termios> = OnceLock::new();
/// Our modes are on.
static ACTIVE: AtomicBool = AtomicBool::new(false);
static INPUT: AtomicI32 = AtomicI32::new(-1);
/// Held by the reader from the terminal to the inbox, so that a key is always in one of the two.
static IN_HAND: Mutex<()> = Mutex::new(());
static OUTPUT: AtomicI32 = AtomicI32::new(-1);
/// The person's standard error, while ours goes to the log.
static ERRORS: AtomicI32 = AtomicI32::new(-1);
/// Signals and orders for the reader come through here, one byte each. The other end is the reader's.
static WAKE: AtomicI32 = AtomicI32::new(-1);
static WOKEN: AtomicI32 = AtomicI32::new(-1);
/// Who gets the keys and the signals now.
static NOW: Mutex<Option<Inbox>> = Mutex::new(None);
static HAS_READER: AtomicBool = AtomicBool::new(false);
/// The reader has let go of the keyboard.
static PAUSED: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// A terminal answers within the time of its link. One that never does costs this much.
const LAST_WORD: Duration = Duration::from_millis(500);

const PAUSE: u8 = 201;
const RESUME: u8 = 202;
const SIGNALS: [i32; 7] =
    [libc::SIGWINCH, libc::SIGTERM, libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTSTP, libc::SIGCONT];

pub struct System {
    kind: Kind,
    /// Who had the keys and the signals before.
    before: Option<Inbox>,
}

fn now() -> MutexGuard<'static, Option<Inbox>> {
    NOW.lock().unwrap_or_else(PoisonError::into_inner)
}

/// For whoever has the terminal.
fn tell(message: Message) {
    if let Some(inbox) = now().as_ref() {
        inbox.system(message);
    }
}

fn set_paused(is_paused: bool) {
    *PAUSED.0.lock().unwrap_or_else(PoisonError::into_inner) = is_paused;
    PAUSED.1.notify_all();
}

fn check(result: i32) -> io::Result<i32> {
    if result == -1 { Err(io::Error::last_os_error()) } else { Ok(result) }
}

impl System {
    /// Take the terminal. Whatever the person has typed so far stays in its buffer.
    pub fn open(kind: Kind, log: Option<&Path>, inbox: &Inbox) -> io::Result<Self> {
        // SAFETY: plain calls on descriptors this process owns; pointers are to live values.
        unsafe {
            let known = INPUT.load(Ordering::SeqCst);
            let input = if libc::isatty(0) == 1 {
                0
            } else if known > 0 {
                known
            } else {
                // Standard input is a pipe with something to read; the keyboard is still there.
                // It is opened by its own name: macOS can't wait for keys on `/dev/tty`.
                let mut name = [0; 256];
                if libc::ttyname_r(1, name.as_mut_ptr(), name.len()) != 0 {
                    return Err(io::Error::other("the output is not a terminal"));
                }
                check(libc::open(name.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOCTTY))?
            };
            if libc::isatty(1) != 1 {
                return Err(io::Error::other("the output is not a terminal"));
            }
            let mut before = std::mem::zeroed::<libc::termios>();
            check(libc::tcgetattr(input, &raw mut before))?;
            BEFORE.get_or_init(|| before);
            INPUT.store(input, Ordering::SeqCst);
            OUTPUT.store(1, Ordering::SeqCst);

            if WAKE.load(Ordering::SeqCst) == -1 {
                let mut pipe = [0; 2];
                check(libc::pipe(pipe.as_mut_ptr()))?;
                for end in pipe {
                    check(libc::fcntl(end, libc::F_SETFD, libc::FD_CLOEXEC))?;
                }
                // A handler must never wait, not even for a full pipe.
                check(libc::fcntl(pipe[1], libc::F_SETFL, libc::O_NONBLOCK))?;
                WOKEN.store(pipe[0], Ordering::SeqCst);
                WAKE.store(pipe[1], Ordering::SeqCst);
            }
            // From here on it is given back when this is dropped, also by an error on the way.
            let system = Self { kind, before: now().replace(inbox.clone()) };
            system.enter()?;
            system.redirect_errors(log)?;
            for signal in SIGNALS {
                handle(signal, on_signal as *const () as libc::sighandler_t)?;
            }
            system.read()?;
            Ok(system)
        }
    }

    /// Keys are read from now on. The one before left the reader paused, or there is none yet.
    fn read(&self) -> io::Result<()> {
        set_paused(false);
        wake(RESUME);
        if HAS_READER.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let reader = thread::Builder::new().name("keyboard".into()).spawn(|| {
            read_keys();
            HAS_READER.store(false, Ordering::SeqCst);
        });
        reader.map(drop).inspect_err(|_| HAS_READER.store(false, Ordering::SeqCst))
    }

    /// Libraries that print to standard error would print over the screen.
    fn redirect_errors(&self, log: Option<&Path>) -> io::Result<()> {
        // SAFETY: as in `open`.
        unsafe {
            if libc::isatty(2) != 1 {
                return Ok(());
            }
            let path = log.map_or(Path::new("/dev/null"), |path| path);
            let path = CString::new(path.as_os_str().as_bytes())?;
            let flags = libc::O_WRONLY | libc::O_APPEND | libc::O_CREAT | libc::O_CLOEXEC;
            let open = |path: &std::ffi::CStr| check(libc::open(path.as_ptr(), flags, 0o600 as libc::c_uint));
            // The log is for us, so nobody is kept from their work without it.
            let log = open(&path).or_else(|_| open(c"/dev/null"))?;
            let errors = check(libc::fcntl(2, libc::F_DUPFD_CLOEXEC, 3))?;
            check(libc::dup2(log, 2))?;
            libc::close(log);
            ERRORS.store(errors, Ordering::SeqCst);
        }
        Ok(())
    }

    /// Raw mode, then our modes.
    pub fn enter(&self) -> io::Result<()> {
        let Some(before) = BEFORE.get() else { return Ok(()) };
        let mut raw = *before;
        // SAFETY: `raw` is a valid copy.
        unsafe {
            libc::cfmakeraw(&raw mut raw);
            check(libc::tcsetattr(INPUT.load(Ordering::SeqCst), libc::TCSANOW, &raw const raw))?;
        }
        self.kind.set_current();
        ACTIVE.store(true, Ordering::SeqCst);
        write_all(&self.kind.enter())
    }

    /// Give the terminal back. For good, key reports under way are thrown away, or the shell would show them.
    /// With `goes_on` another session takes it next: then what was typed meanwhile comes back from here, or
    /// stays where that one will read it.
    pub fn close(&self, inbox: &Inbox, goes_on: bool) -> Vec<u8> {
        if !ACTIVE.swap(false, Ordering::SeqCst) {
            return Vec::new();
        }
        let typed = self.leave(inbox);
        if !goes_on {
            // SAFETY: a plain call on our own descriptor.
            unsafe { libc::tcflush(INPUT.load(Ordering::SeqCst), libc::TCIFLUSH) };
        }
        set_before();
        typed
    }

    /// Switch our modes off, and stop reading once the terminal has answered: whatever it still sent in our way
    /// is here then. Gives what was typed meanwhile.
    fn leave(&self, inbox: &Inbox) -> Vec<u8> {
        write_leave();
        let mut typed = Vec::new();
        if self.kind.is_modern() {
            // Nothing can be done about a terminal that is gone.
            let _ = write_all(modes::LAST_QUESTION);
            typed = inbox.wait_for_last_answer(LAST_WORD);
        }
        self.pause();
        typed.extend(inbox.take_bytes());
        typed
    }

    /// Give the terminal to another program until [`Self::resume`]. A key report that comes later would be typed
    /// into that one, and in a shell it would stand in front of the next command.
    pub fn lend(&self, inbox: &Inbox) {
        if ACTIVE.swap(false, Ordering::SeqCst) {
            self.leave(inbox);
            set_before();
        }
    }

    /// After [`Self::close`]: signals and orders go to whoever had the terminal before. With nobody there, a
    /// signal ends the program again.
    pub fn hand_back(mut self) {
        let before = self.before.take();
        if before.is_none() {
            // One that can't be set back stays as it is, and is heard by nobody.
            SIGNALS.iter().for_each(|signal| drop(handle(*signal, libc::SIG_DFL)));
        }
        *now() = before;
    }

    /// Something was pressed that the screen hasn't taken yet.
    pub fn has_input(&self, inbox: &Inbox) -> bool {
        let _in_hand = IN_HAND.lock().unwrap_or_else(PoisonError::into_inner);
        let mut ready = libc::pollfd { fd: INPUT.load(Ordering::SeqCst), events: libc::POLLIN, revents: 0 };
        // SAFETY: a pointer to one live structure, and no waiting.
        unsafe { libc::poll(&raw mut ready, 1, 0) == 1 || inbox.has_bytes() }
    }

    /// Stop reading keys, so that another program can.
    pub fn pause(&self) {
        wake(PAUSE);
        // A reader that has ended reads nothing either.
        let is_paused = PAUSED.0.lock().unwrap_or_else(PoisonError::into_inner);
        drop(PAUSED.1.wait_timeout_while(is_paused, Duration::from_millis(200), |is_paused| !*is_paused));
    }

    pub fn resume(&self) -> io::Result<()> {
        self.enter()?;
        self.read()
    }

    /// Stop like any other job, and come back when the shell says so. False when nobody
    /// could wake us up again.
    pub fn suspend(&self, inbox: &Inbox) -> io::Result<bool> {
        // SAFETY: plain calls without pointers.
        unsafe {
            if libc::getsid(0) == libc::getpid() {
                return Ok(false);
            }
            self.lend(inbox);
            handle(libc::SIGTSTP, libc::SIG_DFL)?;
            check(libc::kill(0, libc::SIGTSTP))?;
            // Here we are again, maybe in the background: then the terminal is the shell's.
            handle(libc::SIGTSTP, on_signal as *const () as libc::sighandler_t)?;
            while libc::tcgetpgrp(INPUT.load(Ordering::SeqCst)) != libc::getpgrp() {
                thread::sleep(Duration::from_millis(100));
            }
        }
        self.resume()?;
        Ok(true)
    }

    pub fn size(&self) -> (usize, usize) {
        size_of(OUTPUT.load(Ordering::SeqCst))
    }
}

fn size_of(output: libc::c_int) -> (usize, usize) {
    super::or_default_size(measured(output))
}

fn measured(output: libc::c_int) -> Option<(usize, usize)> {
    // SAFETY: the pointer is to a live value of the type this request fills.
    unsafe {
        let mut size = std::mem::zeroed::<libc::winsize>();
        let result = libc::ioctl(output, libc::TIOCGWINSZ, &raw mut size);
        (result == 0).then_some((usize::from(size.ws_col), usize::from(size.ws_row)))
    }
}

/// Columns and rows, when there is a window.
pub fn window() -> Option<(usize, usize)> {
    measured(OUTPUT.load(Ordering::SeqCst))
}

/// How wide the terminal is that plain lines go to.
pub fn columns() -> usize {
    size_of(libc::STDOUT_FILENO).0
}

/// Whoever closed it has given it back already, and then this does nothing. An error on the way leaves without that.
impl Drop for System {
    fn drop(&mut self) {
        restore();
    }
}

/// Safe in a signal handler: a load, a write.
extern "C" fn on_signal(signal: i32) {
    wake(signal as u8);
}

fn wake(byte: u8) {
    // SAFETY: one byte from a live value; a full pipe is an error we can do without.
    unsafe {
        let saved = *errno();
        libc::write(WAKE.load(Ordering::SeqCst), (&raw const byte).cast(), 1);
        *errno() = saved;
    }
}

fn errno() -> *mut i32 {
    // SAFETY: always returns the address of this thread's value.
    #[cfg(target_os = "linux")]
    unsafe {
        libc::__errno_location()
    }
    #[cfg(not(target_os = "linux"))]
    unsafe {
        libc::__error()
    }
}

fn handle(signal: i32, handler: libc::sighandler_t) -> io::Result<()> {
    // SAFETY: a zeroed `sigaction` is valid, and the handler only does what is allowed in one.
    unsafe {
        let mut action = std::mem::zeroed::<libc::sigaction>();
        action.sa_sigaction = handler;
        action.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&raw mut action.sa_mask);
        check(libc::sigaction(signal, &raw const action, ptr::null_mut()))?;
    }
    Ok(())
}

/// Put the terminal back as it was. Does nothing the second time.
pub fn restore() {
    if ACTIVE.swap(false, Ordering::SeqCst) {
        write_leave();
        set_before();
    }
}

fn write_leave() {
    write_now(modes::leave_cursor());
    write_now(Kind::current().leave());
}

fn write_now(mut bytes: &'static [u8]) {
    let deadline = Instant::now() + Duration::from_millis(200);
    // SAFETY: the bytes are constant, and `write` may be called anywhere.
    unsafe {
        while !bytes.is_empty() && Instant::now() < deadline {
            let output = OUTPUT.load(Ordering::SeqCst);
            let mut ready = libc::pollfd { fd: output, events: libc::POLLOUT, revents: 0 };
            if libc::poll(&raw mut ready, 1, 50) == 1 {
                let written = libc::write(output, bytes.as_ptr().cast(), bytes.len());
                if written <= 0 && *errno() != libc::EAGAIN && *errno() != libc::EINTR {
                    break;
                }
                bytes = &bytes[usize::try_from(written).unwrap_or(0)..];
            }
        }
    }
}

fn set_before() {
    // SAFETY: descriptors of ours; `BEFORE` is never written again.
    unsafe {
        if let Some(before) = BEFORE.get() {
            libc::tcsetattr(INPUT.load(Ordering::SeqCst), libc::TCSANOW, before);
        }
        let errors = ERRORS.swap(-1, Ordering::SeqCst);
        if errors != -1 {
            libc::dup2(errors, 2);
            libc::close(errors);
        }
    }
}

pub fn is_active() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}

/// Write everything, however slowly the terminal takes it.
pub fn write_all(mut bytes: &[u8]) -> io::Result<()> {
    let output = OUTPUT.load(Ordering::SeqCst);
    while !bytes.is_empty() {
        // SAFETY: the slice is live, and its length is the one given.
        let written = unsafe { libc::write(output, bytes.as_ptr().cast(), bytes.len()) };
        if let Ok(written) = usize::try_from(written) {
            bytes = &bytes[written..];
            continue;
        }
        let error = io::Error::last_os_error();
        match error.kind() {
            io::ErrorKind::Interrupted => {}
            // A child may have made the shared terminal non-blocking.
            io::ErrorKind::WouldBlock => {
                let mut ready = libc::pollfd { fd: output, events: libc::POLLOUT, revents: 0 };
                // SAFETY: a pointer to one live structure.
                unsafe { libc::poll(&raw mut ready, 1, 1_000) };
            }
            _ => return Err(error),
        }
    }
    Ok(())
}

/// Until the terminal is gone.
fn read_keys() {
    let mut buffer = vec![0; 64 * 1024];
    let mut is_paused = false;
    let woken = WOKEN.load(Ordering::SeqCst);
    loop {
        let input = INPUT.load(Ordering::SeqCst);
        let mut ready = [
            libc::pollfd { fd: woken, events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: input, events: libc::POLLIN, revents: 0 },
        ];
        let count = if is_paused { 1 } else { 2 };
        // SAFETY: `count` is at most the length of the array.
        if unsafe { libc::poll(ready.as_mut_ptr(), count, -1) } < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return tell(Message::Gone);
        }
        if ready[0].revents != 0 {
            for order in read(woken, &mut buffer).unwrap_or(&[]).to_vec() {
                match order {
                    PAUSE | RESUME => {
                        is_paused = order == PAUSE;
                        set_paused(is_paused);
                    }
                    signal => hear(i32::from(signal)),
                }
            }
            continue;
        }
        if ready[1].revents != 0 {
            let _in_hand = IN_HAND.lock().unwrap_or_else(PoisonError::into_inner);
            match read(input, &mut buffer) {
                Some([]) | None => return tell(Message::Gone),
                Some(bytes) => {
                    if let Some(inbox) = now().as_ref() {
                        inbox.bytes(bytes);
                    }
                }
            }
        }
    }
}

fn read(from: RawFd, buffer: &mut [u8]) -> Option<&[u8]> {
    loop {
        // SAFETY: the buffer is live and its length is the one given.
        let count = unsafe { libc::read(from, buffer.as_mut_ptr().cast(), buffer.len()) };
        if let Ok(count) = usize::try_from(count) {
            return Some(&buffer[..count]);
        }
        match io::Error::last_os_error().kind() {
            io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock => {}
            _ => return None,
        }
    }
}

fn hear(signal: i32) {
    match signal {
        libc::SIGWINCH => tell(Message::Resized),
        libc::SIGCONT => tell(Message::Continued),
        libc::SIGTSTP => tell(Message::Suspend),
        _ => {
            // First the terminal, then a moment for the program to save and end by itself.
            restore();
            tell(Message::Signal(signal));
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(2));
                end_by(signal);
            });
        }
    }
}

pub fn end_now(code: i32) -> ! {
    std::process::exit(code)
}

/// End the way the signal would have ended us, so that whoever started us can see it.
pub fn end_by(signal: i32) -> ! {
    restore();
    // SAFETY: the default action of these signals ends the process.
    unsafe {
        libc::signal(signal, libc::SIG_DFL);
        libc::raise(signal);
    }
    std::process::exit(128 + signal)
}
