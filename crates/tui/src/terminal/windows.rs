//! The terminal on Windows. The console is asked to speak the same codes as any other
//! terminal, in both directions, so everything above this file is the same.

use std::{
    io,
    path::Path,
    ptr,
    sync::{
        Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use windows_sys::Win32::{
    Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
    Storage::FileSystem::WriteFile,
    System::{
        Console::{
            CONSOLE_SCREEN_BUFFER_INFO, CTRL_CLOSE_EVENT, DISABLE_NEWLINE_AUTO_RETURN, ENABLE_EXTENDED_FLAGS,
            ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING,
            ENABLE_WINDOW_INPUT, FlushConsoleInputBuffer, GetConsoleMode, GetConsoleOutputCP,
            GetConsoleScreenBufferInfo, GetNumberOfConsoleInputEvents, GetStdHandle, INPUT_RECORD, KEY_EVENT,
            ReadConsoleInputW, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleCtrlHandler, SetConsoleMode,
            SetConsoleOutputCP, WINDOW_BUFFER_SIZE_EVENT,
        },
        Threading::{GetCurrentProcess, TerminateProcess, WaitForSingleObject},
    },
};

use super::{
    inbox::{Inbox, Message},
    modes::{self, Kind},
};

struct Before {
    input: u32,
    output: u32,
    code_page: u32,
}

static BEFORE: OnceLock<Before> = OnceLock::new();
static ACTIVE: AtomicBool = AtomicBool::new(false);
static PAUSED: AtomicBool = AtomicBool::new(false);
/// Who gets the keys. One session after the other has the screen, and a console has one reader: of two
/// each would get some of the keys.
static NOW: Mutex<Option<Inbox>> = Mutex::new(None);
static HAS_READER: AtomicBool = AtomicBool::new(false);

const UTF8: u32 = 65001;
/// The Alt key, whose release carries a character typed on the number pad.
const VK_MENU: u16 = 0x12;

/// Held by the reader from the console to the inbox, so that a key is always in one of the two.
static IN_HAND: Mutex<()> = Mutex::new(());

pub struct System {
    kind: Kind,
    /// Who had the keys before.
    before: Option<Inbox>,
}

fn now() -> MutexGuard<'static, Option<Inbox>> {
    NOW.lock().unwrap_or_else(PoisonError::into_inner)
}

fn check(result: i32) -> io::Result<()> {
    if result == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn handle(which: u32) -> HANDLE {
    // SAFETY: a call without pointers.
    unsafe { GetStdHandle(which) }
}

impl System {
    pub fn open(kind: Kind, _log: Option<&Path>, inbox: &Inbox) -> io::Result<Self> {
        let (input, output) = (handle(STD_INPUT_HANDLE), handle(STD_OUTPUT_HANDLE));
        if input == INVALID_HANDLE_VALUE || output == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let (mut input_mode, mut output_mode) = (0, 0);
        // SAFETY: the pointers are to live values.
        unsafe {
            check(GetConsoleMode(input, &raw mut input_mode))
                .map_err(|_| io::Error::other("the input is not a terminal"))?;
            check(GetConsoleMode(output, &raw mut output_mode))
                .map_err(|_| io::Error::other("the output is not a terminal"))?;
        }
        // SAFETY: a call without pointers.
        let code_page = unsafe { GetConsoleOutputCP() };
        BEFORE.get_or_init(|| Before { input: input_mode, output: output_mode, code_page });
        let before = now().replace(inbox.clone());
        // From here on it is given back when this is dropped, also by an error on the way.
        let system = Self { kind, before };
        system.enter().inspect_err(|_| set_before())?;
        // SAFETY: the handler has the right type and lives as long as the program.
        unsafe { check(SetConsoleCtrlHandler(Some(on_close), 1))? };
        // The one before left it paused.
        PAUSED.store(false, Ordering::SeqCst);
        if !HAS_READER.swap(true, Ordering::SeqCst) {
            let reader = thread::Builder::new().name("keyboard".into());
            reader.spawn(read).inspect_err(|_| HAS_READER.store(false, Ordering::SeqCst))?;
        }
        Ok(system)
    }

    /// Something happened that the screen hasn't taken yet: a key, or an event that means nothing here.
    pub fn has_input(&self, inbox: &Inbox) -> bool {
        let _in_hand = IN_HAND.lock().unwrap_or_else(PoisonError::into_inner);
        let mut count = 0;
        // SAFETY: the pointer is to a live value.
        unsafe { GetNumberOfConsoleInputEvents(handle(STD_INPUT_HANDLE), &raw mut count) };
        count > 0 || inbox.has_bytes()
    }

    pub fn enter(&self) -> io::Result<()> {
        let output =
            ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING | DISABLE_NEWLINE_AUTO_RETURN;
        // Without quick edit, which would freeze the program at a click.
        let input = ENABLE_VIRTUAL_TERMINAL_INPUT | ENABLE_WINDOW_INPUT | ENABLE_EXTENDED_FLAGS;
        // SAFETY: calls without pointers.
        unsafe {
            check(SetConsoleMode(handle(STD_OUTPUT_HANDLE), output)).map_err(|_| {
                io::Error::other("this console can't show colors and positions. Use Windows Terminal")
            })?;
            check(SetConsoleMode(handle(STD_INPUT_HANDLE), input))?;
            check(SetConsoleOutputCP(UTF8))?;
        }
        ACTIVE.store(true, Ordering::SeqCst);
        self.kind.set_current();
        write_all(&self.kind.enter())
    }

    /// As in `unix.rs`.
    pub fn close(&self, inbox: &Inbox, goes_on: bool) -> Vec<u8> {
        if !ACTIVE.swap(false, Ordering::SeqCst) {
            return Vec::new();
        }
        // Nothing can be done about a terminal that is gone.
        let _ = write_all(modes::leave_cursor());
        let _ = write_all(self.kind.leave());
        let _ = write_all(modes::LAST_QUESTION);
        let mut typed = inbox.wait_for_last_answer(Duration::from_millis(50));
        self.pause();
        typed.extend(inbox.take_bytes());
        if !goes_on {
            // SAFETY: a call without pointers.
            unsafe { FlushConsoleInputBuffer(handle(STD_INPUT_HANDLE)) };
        }
        set_before();
        typed
    }

    /// After [`Self::close`]: the keys go to whoever had them before. With nobody there, Ctrl+C ends the
    /// program again.
    pub fn hand_back(mut self) {
        if self.before.is_none() {
            // SAFETY: the same handler as in `open`.
            unsafe { SetConsoleCtrlHandler(Some(on_close), 0) };
        }
        *now() = self.before.take();
    }

    pub fn pause(&self) {
        PAUSED.store(true, Ordering::SeqCst);
        // The reader looks at this between two short waits.
        thread::sleep(Duration::from_millis(60));
    }

    pub fn resume(&self) -> io::Result<()> {
        self.enter()?;
        PAUSED.store(false, Ordering::SeqCst);
        Ok(())
    }

    /// Give the console to another program until [`Self::resume`].
    pub fn lend(&self, _: &Inbox) {
        self.pause();
        restore();
    }

    /// Windows has no job control.
    pub fn suspend(&self, _: &Inbox) -> io::Result<bool> {
        Ok(false)
    }

    pub fn size(&self) -> (usize, usize) {
        size()
    }
}

fn size() -> (usize, usize) {
    super::or_default_size(window())
}

/// Columns and rows, when there is a window.
pub fn window() -> Option<(usize, usize)> {
    // SAFETY: the pointer is to a live value.
    unsafe {
        let mut info = std::mem::zeroed::<CONSOLE_SCREEN_BUFFER_INFO>();
        let result = GetConsoleScreenBufferInfo(handle(STD_OUTPUT_HANDLE), &raw mut info);
        (result != 0).then(|| {
            let window = info.srWindow;
            let cells =
                |from: i16, to: i16| usize::try_from(i32::from(to) - i32::from(from) + 1).unwrap_or(0);
            (cells(window.Left, window.Right), cells(window.Top, window.Bottom))
        })
    }
}

/// How wide the terminal is that plain lines go to.
pub fn columns() -> usize {
    size().0
}

/// As in `unix.rs`.
impl Drop for System {
    fn drop(&mut self) {
        restore();
    }
}

/// The window is being closed. We have a few seconds.
unsafe extern "system" fn on_close(event: u32) -> i32 {
    if event != CTRL_CLOSE_EVENT {
        return 1;
    }
    restore();
    let inbox = now().clone();
    if let Some(inbox) = inbox {
        inbox.system(Message::Signal(1));
    }
    thread::sleep(Duration::from_secs(2));
    1
}

pub fn restore() {
    if ACTIVE.swap(false, Ordering::SeqCst) {
        // Nothing can be done about a terminal that is gone.
        let _ = write_all(modes::leave_cursor());
        let _ = write_all(Kind::current().leave());
        set_before();
    }
}

fn set_before() {
    if let Some(before) = BEFORE.get() {
        // SAFETY: calls without pointers.
        unsafe {
            SetConsoleMode(handle(STD_INPUT_HANDLE), before.input);
            SetConsoleMode(handle(STD_OUTPUT_HANDLE), before.output);
            SetConsoleOutputCP(before.code_page);
        }
    }
}

pub fn is_active() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}

pub fn write_all(mut bytes: &[u8]) -> io::Result<()> {
    while !bytes.is_empty() {
        let mut written = 0;
        let length = u32::try_from(bytes.len().min(32 * 1024)).unwrap_or(0);
        // SAFETY: the slice is live and at least `length` long.
        unsafe {
            check(WriteFile(
                handle(STD_OUTPUT_HANDLE),
                bytes.as_ptr(),
                length,
                &raw mut written,
                ptr::null_mut(),
            ))?;
        }
        bytes = &bytes[written as usize..];
    }
    Ok(())
}

fn read() {
    let input = handle(STD_INPUT_HANDLE);
    // SAFETY: zeroed records are valid values.
    let mut records = [unsafe { std::mem::zeroed::<INPUT_RECORD>() }; 256];
    let mut half: Option<u16> = None;
    loop {
        // SAFETY: a call without pointers.
        if unsafe { WaitForSingleObject(input, 50) } != WAIT_OBJECT_0 {
            continue;
        }
        if PAUSED.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(20));
            continue;
        }
        let _in_hand = IN_HAND.lock().unwrap_or_else(PoisonError::into_inner);
        let mut count = 0;
        // SAFETY: the array is live, and its length is the one given.
        let result =
            unsafe { ReadConsoleInputW(input, records.as_mut_ptr(), records.len() as u32, &raw mut count) };
        let Some(inbox) = now().clone() else { continue };
        if result == 0 {
            HAS_READER.store(false, Ordering::SeqCst);
            return inbox.system(Message::Gone);
        }
        let mut text = String::new();
        for record in &records[..count as usize] {
            match u32::from(record.EventType) {
                KEY_EVENT => {
                    // SAFETY: the type says which part of the union is set.
                    let (key, unit) = unsafe {
                        let key = record.Event.KeyEvent;
                        (key, key.uChar.UnicodeChar)
                    };
                    let is_pad_character = key.bKeyDown == 0 && key.wVirtualKeyCode == VK_MENU && unit != 0;
                    if (key.bKeyDown == 0 && !is_pad_character) || unit == 0 {
                        continue;
                    }
                    for _ in 0..key.wRepeatCount.max(1) {
                        push_unit(unit, &mut half, &mut text);
                    }
                }
                WINDOW_BUFFER_SIZE_EVENT => inbox.system(Message::Resized),
                _ => {}
            }
        }
        if !text.is_empty() {
            inbox.bytes(text.as_bytes());
        }
    }
}

/// Characters beyond the first 65,536 come as two halves.
fn push_unit(unit: u16, half: &mut Option<u16>, text: &mut String) {
    let units: Vec<u16> = half.take().into_iter().chain([unit]).collect();
    match char::decode_utf16(units.iter().copied()).next() {
        Some(Ok(letter)) => text.push(letter),
        Some(Err(_)) if units.len() == 1 && (0xd800..0xdc00).contains(&unit) => *half = Some(unit),
        _ => text.push('\u{fffd}'),
    }
}

/// End after a closed window.
pub fn end_by(signal: i32) -> ! {
    restore();
    end_now(128 + signal)
}

/// Ends here and now. The usual way first stops every other thread wherever it is, and then lets each library clean up.
/// One stopped in the middle of asking for memory can leave the heap closed, and then the cleaning never ends.
pub fn end_now(code: i32) -> ! {
    // SAFETY: the handle stands for this process and needs no closing.
    unsafe { TerminateProcess(GetCurrentProcess(), code.cast_unsigned()) };
    std::process::exit(code)
}
