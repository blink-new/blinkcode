//! Who may write to the terminal, and until when.
//!
//! When the program breaks, one thread gives the terminal back and says what happened. Another one can be in the middle
//! of a frame, or begin the next, and would draw over those words and over the shell.

use std::{
    io,
    sync::{
        Mutex, PoisonError, TryLockError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// A terminal that takes nothing any more must not hold up the end.
const PATIENCE: Duration = Duration::from_millis(200);

pub struct Writes {
    /// One writes at a time, and to its end.
    turn: Mutex<()>,
    is_over: AtomicBool,
}

pub static WRITES: Writes = Writes::new();

impl Writes {
    const fn new() -> Self {
        Self { turn: Mutex::new(()), is_over: AtomicBool::new(false) }
    }

    /// Calls `write` until it has taken all of `bytes`. It says how many it took. Once it is over, they go nowhere, and
    /// nobody is told: the thread has nothing left to do but to go on until the program ends.
    pub fn all(&self, mut bytes: &[u8], mut write: impl FnMut(&[u8]) -> io::Result<usize>) -> io::Result<()> {
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        while !bytes.is_empty() && !self.is_over.load(Ordering::SeqCst) {
            bytes = &bytes[write(bytes)?..];
        }
        Ok(())
    }

    /// From here on nothing is written any more. What is being written ends first.
    pub fn end(&self) {
        self.is_over.store(true, Ordering::SeqCst);
        let begun = Instant::now();
        while matches!(self.turn.try_lock(), Err(TryLockError::WouldBlock)) && begun.elapsed() < PATIENCE {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, mpsc};

    use super::*;

    #[test]
    fn nothing_is_written_after_the_end() {
        for _ in 0..50 {
            let (writes, written) = (Arc::new(Writes::new()), Arc::new(Mutex::new(Vec::new())));
            let (begun, begins) = mpsc::channel();
            let (drawing, out) = (Arc::clone(&writes), Arc::clone(&written));
            let thread = thread::spawn(move || {
                for _ in 0..400 {
                    let frame = drawing.all(&[b'x'; 10], |bytes| {
                        // A terminal takes a frame in pieces.
                        thread::sleep(Duration::from_micros(50));
                        out.lock().unwrap().extend_from_slice(&bytes[..1]);
                        Ok(1)
                    });
                    frame.unwrap();
                    let _ = begun.send(());
                }
            });
            begins.recv().unwrap();
            writes.end();
            let at_the_end = written.lock().unwrap().len();
            thread.join().unwrap();
            assert_eq!(written.lock().unwrap().len(), at_the_end);
        }
    }

    /// Ctrl+S, or a line that hangs: whoever writes doesn't come back.
    #[test]
    fn a_terminal_that_takes_nothing_holds_up_no_end() {
        let writes = Arc::new(Writes::new());
        let (begun, begins) = mpsc::channel();
        let stuck = Arc::clone(&writes);
        thread::spawn(move || {
            stuck.all(b"x", |_| {
                begun.send(()).unwrap();
                loop {
                    thread::park();
                }
            })
        });
        begins.recv().unwrap();
        let since = Instant::now();
        writes.end();
        assert!(since.elapsed() < Duration::from_secs(5), "{:?}", since.elapsed());
    }
}
