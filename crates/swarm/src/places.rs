//! How many agents work at the same time: as many as this computer and the provider can take.

use std::thread::available_parallelism;

/// More than this at once is only for somebody who asks for it.
const MOST: u64 = 8;
/// An agent mostly waits for its model, and its checks run in between.
const FOR_A_CORE: u64 = 2;
/// Memory for what the check of a part runs.
const MEMORY: u64 = 1 << 30;

/// What this computer can take now.
pub fn places() -> u32 {
    let cores = available_parallelism().map_or(1, |cores| cores.get() as u64);
    let most = free_memory().map_or(MOST, |free| free / MEMORY).min(cores * FOR_A_CORE);
    most.clamp(2, MOST) as u32
}

/// In bytes. `None` where nobody can tell without asking the system for more than it is worth.
fn free_memory() -> Option<u64> {
    let table = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = table.lines().find_map(|line| line.strip_prefix("MemAvailable:"))?;
    line.trim().strip_suffix("kB")?.trim().parse::<u64>().ok().map(|kilobytes| kilobytes * 1024)
}

/// Goes down when a provider refuses calls because there are too many, and up again one by one.
#[derive(Debug, Default)]
pub(crate) struct Pace {
    /// `None` while nobody was ever refused.
    most: Option<u32>,
    refused: u64,
}

impl Pace {
    /// `refused` counts every refusal so far, and `working` those at work now.
    pub fn heard(&mut self, refused: u64, working: u32) {
        let is_new = refused > std::mem::replace(&mut self.refused, refused);
        // Those that were too many still finish what they do, and are refused meanwhile.
        if is_new && self.most.is_none_or(|most| working <= most) {
            self.most = Some((working / 2).max(1));
        }
    }

    /// Somebody came to an end without a refusal in between.
    pub fn went_well(&mut self, refused: u64) {
        if refused == self.refused {
            self.most = self.most.map(|most| most.saturating_add(1));
        }
    }

    pub fn hold(&self, places: u32) -> u32 {
        self.most.map_or(places, |most| most.min(places))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_are_places_on_every_computer() {
        assert!((2..=8).contains(&places()));
    }

    /// One moment in which everybody is refused halves the places once, not once for each.
    #[test]
    fn refusals_make_it_slower_and_quiet_makes_it_faster() {
        let mut pace = Pace::default();
        pace.heard(0, 8);
        assert_eq!(pace.hold(8), 8);
        for refused in 1..=8 {
            pace.heard(refused, 8);
        }
        assert_eq!(pace.hold(8), 4);
        pace.heard(9, 4);
        assert_eq!((pace.hold(8), pace.hold(1)), (2, 1));
        for refused in 10..20 {
            pace.heard(refused, 1);
        }
        assert_eq!(pace.hold(8), 1, "one always works on");
        (0..20).for_each(|_| pace.went_well(19));
        assert_eq!(pace.hold(8), 8);
        pace.went_well(20);
        assert_eq!(pace.hold(64), 21, "a refusal nobody has looked at yet isn't going well");
    }
}
