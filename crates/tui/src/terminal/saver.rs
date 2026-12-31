//! What the screen writes into files: earlier prompts, settings, keys.
//!
//! One after the other, so that of two changes of the same thing the later one stays. And whoever leaves
//! right after a change still finds it next time.

use std::{
    sync::{Arc, Condvar, Mutex, PoisonError, mpsc},
    thread,
    time::Duration,
};

type Job = Box<dyn FnOnce() + Send>;

/// Files are written in a moment. A disk that hangs costs this much, and not the shell.
const PATIENCE: Duration = Duration::from_secs(1);

pub struct Saver {
    jobs: mpsc::Sender<Job>,
    /// How many are not done yet.
    open: Arc<(Mutex<usize>, Condvar)>,
}

impl Saver {
    pub fn start() -> Self {
        let (jobs, to_do) = mpsc::channel::<Job>();
        let open = Arc::new((Mutex::new(0), Condvar::new()));
        let mine = Arc::clone(&open);
        thread::spawn(move || {
            for job in to_do {
                job();
                let (count, changed) = &*mine;
                *count.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
                changed.notify_all();
            }
        });
        Self { jobs, open }
    }

    pub fn add(&self, job: impl FnOnce() + Send + 'static) {
        *self.open.0.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        // Its thread lives as long as this does.
        drop(self.jobs.send(Box::new(job)));
    }

    pub fn finish(&self) {
        let (count, changed) = &*self.open;
        let count = count.lock().unwrap_or_else(PoisonError::into_inner);
        drop(changed.wait_timeout_while(count, PATIENCE, |count| *count > 0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_later_one_comes_later_and_the_end_waits_for_both() {
        let saver = Saver::start();
        let done = Arc::new(Mutex::new(Vec::new()));
        for number in 0..50 {
            let done = Arc::clone(&done);
            saver.add(move || {
                if number == 0 {
                    thread::sleep(Duration::from_millis(100));
                }
                done.lock().unwrap().push(number);
            });
        }
        saver.finish();
        assert_eq!(*done.lock().unwrap(), (0..50).collect::<Vec<_>>());
    }
}
