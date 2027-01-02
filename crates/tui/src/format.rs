//! Numbers and times the way a person reads them, never wider than they need to be.

use blinkcode_protocol::Cost;

/// `950`, `38k`, `1.2M`.
pub fn count(number: u64) -> String {
    match number {
        0..1_000 => number.to_string(),
        1_000..10_000 => decimal(number, 1_000, "k"),
        10_000..999_500 => format!("{}k", (number + 500) / 1_000),
        999_500..10_000_000 => decimal(number, 1_000_000, "M"),
        _ => format!("{}M", (number + 500_000) / 1_000_000),
    }
}

fn decimal(number: u64, unit: u64, name: &str) -> String {
    let tenths = (number * 10 + unit / 2) / unit;
    match tenths % 10 {
        0 => format!("{}{name}", tenths / 10),
        rest => format!("{}.{rest}{name}", tenths / 10),
    }
}

/// `41,208`.
pub fn thousands(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// `820 kB`, `4.2 MB`.
pub fn bytes(number: u64) -> String {
    match number {
        0..1_000 => format!("{number} bytes"),
        1_000..1_000_000 => format!("{} kB", number / 1_000),
        _ => format!("{:.1} MB", number as f64 / 1_000_000.0),
    }
}

/// Dollars. Small amounts keep the digits that still say something.
pub fn dollars(amount: f64) -> String {
    match amount {
        _ if amount < 0.0005 => "$0.00".to_owned(),
        _ if amount < 0.1 => format!("${amount:.3}"),
        _ if amount < 100.0 => format!("${amount:.2}"),
        _ => format!("${amount:.0}"),
    }
}

/// Credits of a plan, never more than there are: `0.02`, `87.5`, `1,500`.
pub fn credits(amount: f64) -> String {
    let amount = amount.max(0.0);
    if amount >= 100.0 {
        return thousands(amount as u64);
    }
    // A number that is stored in binary can lie just below what it means.
    let cents = (amount * 100.0 + 1e-6).floor() / 100.0;
    if cents == 0.0 && amount > 0.0 { "less than 0.01".to_owned() } else { cents.to_string() }
}

/// What the service counts a credit as.
pub const CREDIT_USD: f64 = 0.25;

/// `1 credit`, `0.2 credits`.
pub fn in_credits(amount: f64) -> String {
    let number = credits(amount);
    let name = if number == "1" { "credit" } else { "credits" };
    format!("{number} {name}")
}

/// What several calls cost together. One whose price nobody knows is never counted as free.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Spent {
    pub usd: f64,
    pub has_unknown: bool,
    /// Of a plan, for the calls that these paid for.
    pub credits: f64,
    /// What was paid in dollars.
    pub in_dollars: f64,
    /// Worth so many dollars, and nobody wrote down whether credits paid for it.
    pub unrecorded: f64,
}

/// What Blink got, and what each provider of the person's own got. Credits are Blink's, so to anybody else a call is
/// paid in dollars.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Receivers {
    pub blink: Spent,
    pub others: Vec<(String, Spent)>,
}

impl Receivers {
    /// `other`: the provider, when it isn't Blink.
    pub fn add(&mut self, other: Option<&str>, spent: Spent) {
        let Some(name) = other else { return self.blink.add_all(spent) };
        match self.others.iter_mut().find(|(known, _)| known == name) {
            Some((_, sum)) => sum.add_all(spent),
            None => self.others.push((name.to_owned(), spent)),
        }
    }
}

/// Who was paid for a call, when it wasn't Blink. `first` is the provider the session began with, if it was another
/// one. Where nobody wrote down who it was, `blink:maker/model` is Blink's, and a name without a provider belongs to
/// the first one. Names at the Blink gateway have a slash before any colon.
pub fn other_provider(paid: Option<&str>, model: &str, first: Option<&str>) -> Option<String> {
    const BLINK: &str = "blink";
    let named = model.split_once(':').map(|(name, _)| name).filter(|name| !name.contains('/'));
    // After another provider it can also be the name of a model, as with Ollama.
    let by_name = named.filter(|name| first.is_none() || *name == BLINK);
    paid.or(by_name).or(first).filter(|name| *name != BLINK).map(str::to_owned)
}

/// Up to 0.1.2 a session doesn't say who paid. Our own version does, whatever it is called while it is made.
pub fn records_who_paid(version: &str) -> bool {
    let mut numbers = version.split(['.', '-']).map(|part| part.parse::<u32>().unwrap_or(0));
    let mut next = || numbers.next().unwrap_or(0);
    version == env!("CARGO_PKG_VERSION") || (next(), next(), next()) >= (0, 1, 3)
}

impl Spent {
    /// The same for a call that an older version wrote down.
    pub fn add_unrecorded(&mut self, cost: Option<Cost>) {
        match cost {
            Some(Cost { usd, paid: None, .. }) => {
                self.usd += usd;
                self.unrecorded += usd;
            }
            cost => self.add(cost),
        }
    }

    pub fn add(&mut self, cost: Option<Cost>) {
        match cost {
            Some(cost) => {
                self.usd += cost.usd;
                match cost.paid {
                    Some(paid) => {
                        self.credits += paid.credits;
                        // How many dollars the balance gave for the rest isn't said.
                        self.has_unknown |= !paid.whole;
                    }
                    None if cost.reported => self.in_dollars += cost.usd,
                    // We worked the price out ourselves, and nobody said who paid.
                    None => self.unrecorded += cost.usd,
                }
            }
            None => self.has_unknown = true,
        }
    }

    /// The same for a call to another provider than Blink. It takes no credits, whatever its answers say.
    pub fn add_of_another(&mut self, cost: Option<Cost>) {
        self.add(cost.map(|cost| Cost { paid: None, reported: true, ..cost }));
    }

    pub fn add_all(&mut self, other: Self) {
        self.usd += other.usd;
        self.has_unknown |= other.has_unknown;
        self.credits += other.credits;
        self.in_dollars += other.in_dollars;
        self.unrecorded += other.unrecorded;
    }

    /// In what the person has paid with: credits, dollars, or both when each paid for other calls.
    pub fn text(self) -> String {
        let in_dollars = self.in_dollars + self.unrecorded;
        let paid = match self {
            Self { credits: 0.0, .. } => dollars(self.usd),
            _ if in_dollars == 0.0 => in_credits(self.credits),
            _ => format!("{} and {}", in_credits(self.credits), dollars(in_dollars)),
        };
        match self {
            Self { has_unknown: false, .. } => paid,
            Self { usd: 0.0, credits: 0.0, .. } => "no price".to_owned(),
            _ => format!("over {paid}"),
        }
    }
}

/// Dollars that are only an estimate, so without digits that would claim more.
pub fn about(amount: f64) -> String {
    if amount < 0.01 { "less than a cent".to_owned() } else { format!("about ${amount:.2}") }
}

/// How long something has been going on: `8s`, `1m 05s`, `2h 10m`.
pub fn elapsed(ms: u64) -> String {
    let seconds = ms / 1_000;
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3_600 => format!("{}m {:02}s", seconds / 60, seconds % 60),
        _ => format!("{}h {:02}m", seconds / 3_600, seconds / 60 % 60),
    }
}

/// How long ago, in one unit: `5 min`, `3 hours`, `2 days`.
pub fn ago(ms: u64) -> String {
    let minutes = ms / 60_000;
    match minutes {
        0..60 => format!("{} min", minutes.max(1)),
        60..2_880 => plural(minutes as usize / 60, "hour", "hours"),
        _ => plural(minutes as usize / 1_440, "day", "days"),
    }
}

/// How long something took. Below ten seconds a tenth matters.
pub fn took(ms: u64) -> String {
    match ms {
        0..100 => format!("{ms}ms"),
        100..9_950 => format!("{:.1}s", ms as f64 / 1_000.0),
        _ => elapsed(ms),
    }
}

/// `1 line`, `214 lines`.
pub fn plural(number: usize, one: &str, many: &str) -> String {
    format!("{number} {}", if number == 1 { one } else { many })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short() {
        let counts =
            [0, 999, 1_000, 1_234, 9_999, 38_400, 999_499, 999_500, 1_000_000, 1_048_576, 12_400_000];
        assert_eq!(
            counts.map(count),
            ["0", "999", "1k", "1.2k", "10k", "38k", "999k", "1M", "1M", "1M", "12M"]
        );
        assert_eq!(
            [0.0, 0.0042, 0.041, 1.5, 230.4].map(dollars),
            ["$0.00", "$0.004", "$0.041", "$1.50", "$230"]
        );
        assert_eq!(
            [7, 999, 1_000, 41_208, 1_234_567].map(thousands),
            ["7", "999", "1,000", "41,208", "1,234,567"]
        );
        assert_eq!([9_000, 65_000, 7_800_000].map(elapsed), ["9s", "1m 05s", "2h 10m"]);
        assert_eq!([12, 3_140, 12_000].map(took), ["12ms", "3.1s", "12s"]);
    }
}
