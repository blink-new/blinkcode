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
    // In millionths first: sums that were added up in another order differ far behind the point,
    // and $0.225 must not be $0.22 in one place and $0.23 in another.
    let millionths = (amount.max(0.0) * 1e6).round() as u64;
    let rounded = |digits: u32| {
        let unit = 10_u64.pow(6 - digits);
        let count = (millionths + unit / 2) / unit;
        let whole = 10_u64.pow(digits);
        format!("${}.{:0width$}", count / whole, count % whole, width = digits as usize)
    };
    match millionths {
        0..500 => "$0.00".to_owned(),
        500..100_000 => rounded(3),
        100_000..100_000_000 => rounded(2),
        _ => format!("${}", (millionths + 500_000) / 1_000_000),
    }
}

/// What several calls cost together. One whose price nobody knows is never counted as free.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Spent {
    pub usd: f64,
    pub has_unknown: bool,
}

impl Spent {
    pub fn add(&mut self, cost: Option<Cost>) {
        match cost {
            Some(cost) => self.usd += cost.usd,
            None => self.has_unknown = true,
        }
    }

    pub fn text(self) -> String {
        match self {
            Self { has_unknown: false, usd } => dollars(usd),
            Self { usd: 0.0, .. } => "no price".to_owned(),
            Self { usd, .. } => format!("over {}", dollars(usd)),
        }
    }
}

/// Dollars that are only an estimate, so without digits that would claim more.
pub fn about(amount: f64) -> String {
    if amount < 0.01 { "less than a cent".to_owned() } else { format!("about ${amount:.2}") }
}

/// How long ago something was: `just now`, `5m ago`, `3h ago`, `2d ago`.
pub fn ago(ms: u64) -> String {
    let minutes = ms / 60_000;
    match minutes {
        0 => "just now".to_owned(),
        1..60 => format!("{minutes}m ago"),
        60..1_440 => format!("{}h ago", minutes / 60),
        _ => format!("{}d ago", minutes / 1_440),
    }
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
