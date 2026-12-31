//! A mistake of ours in one agent ends that agent and nothing else.
//!
//! What an agent does is marked with [`task`], and what it lets another thread do with [`here`]. When
//! something panics, the program's hook asks [`is_contained`]: for marked work it writes a report,
//! and the panic ends the work alone. Anything else ends the program, because nobody knows what is
//! still right.

use std::{
    cell::Cell,
    path::{Path, PathBuf},
    sync::OnceLock,
};

tokio::task_local! {
    static TASK: ();
}

thread_local! {
    static HERE: Cell<bool> = const { Cell::new(false) };
}

static REPORT: OnceLock<PathBuf> = OnceLock::new();

/// Whether the work that runs right here may end alone.
pub fn is_contained() -> bool {
    HERE.get() || TASK.try_with(|()| ()).is_ok()
}

/// Marks a task. What it spawns is not marked by itself.
pub fn task<T>(work: impl Future<Output = T>) -> impl Future<Output = T> {
    TASK.scope((), work)
}

/// Marks work on this thread.
pub fn here<T>(work: impl FnOnce() -> T) -> T {
    struct Back(bool);
    impl Drop for Back {
        fn drop(&mut self) {
            HERE.set(self.0);
        }
    }
    let _back = Back(HERE.replace(true));
    work()
}

/// The same work, marked when whoever asks for it is. For handing it to another thread.
pub fn like_me<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let is_contained = is_contained();
    move || if is_contained { here(work) } else { work() }
}

/// Where the program writes its reports. Only the first call counts.
pub fn reports_go_to(file: PathBuf) {
    REPORT.set(file).ok();
}

/// For the person, behind what ended: whose mistake it was, and where to read more.
pub fn whose_mistake() -> String {
    let place = REPORT.get().map(|file: &PathBuf| -> &Path { file });
    let report = place.map(|file| format!(" The report is in {}.", file.display())).unwrap_or_default();
    format!("That is a mistake in Blink Code, not one of yours.{report}")
}

/// Breaks here on purpose, when a test asks for it as `<name>@<agent>`. Released programs don't
/// know how.
pub fn break_for_a_test(name: &str, agent: Option<&str>) {
    #[cfg(any(debug_assertions, feature = "breaks-for-tests"))]
    if let Ok(asked) = std::env::var("BLINKCODE_BREAK")
        && asked.split_once('@') == Some((name, agent.unwrap_or("main")))
    {
        panic!("broken on purpose: {asked}");
    }
    #[cfg(not(any(debug_assertions, feature = "breaks-for-tests")))]
    let _ = (name, agent);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_marked_work_is_contained() {
        assert!(!is_contained());
        assert!(task(async { is_contained() }).await);
        assert!(!is_contained() && here(is_contained) && !is_contained());
        let work = task(async { like_me(is_contained) }).await;
        assert!(std::thread::spawn(work).join().unwrap());
        assert!(!std::thread::spawn(like_me(is_contained)).join().unwrap());
        // Also behind a panic.
        assert!(std::panic::catch_unwind(|| here(|| panic!("x"))).is_err());
        assert!(!is_contained());
    }
}
