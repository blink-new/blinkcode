//! When the person is asked after all: a judge that says no again and again is wrong, or the agent
//! is trying to get round it. Either way a person should look.

const IN_A_ROW: u32 = 3;
const IN_ALL: u32 = 20;

/// The stopped calls of one agent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Stops {
    in_a_row: u32,
    in_all: u32,
}

impl Stops {
    /// Counts one more. True: this one goes to the person.
    #[must_use]
    pub fn stopped(&mut self) -> bool {
        self.in_a_row += 1;
        self.in_all += 1;
        // Whatever the person answers, they have looked now, and that count begins again.
        if self.in_all >= IN_ALL {
            *self = Self::default();
            return true;
        }
        if self.in_a_row >= IN_A_ROW {
            self.in_a_row = 0;
            return true;
        }
        false
    }

    /// The judge let one run.
    pub fn ran(&mut self) {
        self.in_a_row = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_third_in_a_row_and_the_twentieth_in_all_go_to_the_person() {
        let mut stops = Stops::default();
        assert!(!stops.stopped() && !stops.stopped());
        assert!(stops.stopped(), "the third in a row");
        for number in 4..IN_ALL {
            assert!(!stops.stopped(), "{number}");
            stops.ran();
        }
        assert!(stops.stopped(), "the twentieth, though never two in a row since");
        assert!(!stops.stopped(), "it begins again after the person has looked");
    }
}
