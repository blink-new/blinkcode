//! Which files belong to a task. Two tasks that run side by side must never own the same one, so
//! this can tell whether two patterns could ever mean the same file, also one not made yet.

/// Files a task may change: a path, a folder with everything in it, or a pattern. `*` and `?`
/// stand for letters inside a name and `**` for any folders. Everything else is taken as it is,
/// because `[id].tsx` and `(shop)` are names of real files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    text: String,
    parts: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    /// `**`
    AnyFolders,
    Name(Vec<Sign>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    Letter(char),
    /// `?`
    One,
    /// `*`
    Many,
}

impl Claim {
    /// Reads a claim as a model or a person writes it. The error says what to write instead.
    pub fn parse(text: &str) -> Result<Self, String> {
        let unified = text.trim().replace('\\', "/");
        let path = unified.trim_end_matches('/');
        let has_drive = path.as_bytes().get(1) == Some(&b':');
        if path.starts_with('/') || path.starts_with('~') || has_drive {
            return Err(format!("`{text}` must be a path inside the project, such as `src/orders/**`"));
        }
        let names: Vec<&str> = path.split('/').filter(|name| !name.is_empty() && *name != ".").collect();
        if names.is_empty() {
            return Err(format!("`{text}` names no file; write the paths, or `**` for the whole project"));
        }
        if names.contains(&"..") {
            return Err(format!("`{text}` leads out of the project"));
        }
        if names[0].eq_ignore_ascii_case(".git") {
            return Err("the `.git` folder belongs to nobody's task".into());
        }
        let mut parts: Vec<Part> = names.iter().map(|name| Part::of(name)).collect();
        // `src/orders` is a folder as far as anybody can tell, and its files are meant. A name
        // with an ending is a file, unless a slash says otherwise.
        let last = names[names.len() - 1];
        let is_folder = unified.ends_with('/')
            || !last.contains(['*', '?']) && !last.chars().skip(1).any(|letter| letter == '.');
        if is_folder {
            parts.push(Part::AnyFolders);
        }
        Ok(Self { text: names.join("/"), parts })
    }

    /// Whether this file, named from the project's folder, belongs to the claim.
    pub fn covers(&self, path: &str) -> bool {
        let unified = path.replace('\\', "/");
        let parts: Vec<Part> = unified.split('/').map(Part::exactly).collect();
        meet(&self.parts, &parts)
    }

    /// Whether some file could belong to both.
    pub fn overlaps(&self, other: &Self) -> bool {
        meet(&self.parts, &other.parts)
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl Part {
    fn of(name: &str) -> Self {
        if name == "**" {
            return Self::AnyFolders;
        }
        let sign = |letter| match letter {
            '*' => Sign::Many,
            '?' => Sign::One,
            letter => Sign::Letter(letter),
        };
        Self::Name(small(name).map(sign).collect())
    }

    fn exactly(name: &str) -> Self {
        Self::Name(small(name).map(Sign::Letter).collect())
    }
}

/// Upper and lower case count as the same: on most Macs and on Windows they are one file.
fn small(name: &str) -> impl Iterator<Item = char> {
    name.chars().flat_map(char::to_lowercase)
}

/// Whether two lists that may hold "any number of anything" can stand for the same thing. Fills
/// one row of a table after the other, so a long pattern costs its length and never more.
fn can_be_same<T>(left: &[T], right: &[T], any: impl Fn(&T) -> bool, one: impl Fn(&T, &T) -> bool) -> bool {
    // `row[r]`: the rest of `left` from here and the rest of `right` from `r` can be the same.
    let mut below: Vec<bool> = vec![false; right.len() + 1];
    for l in (0..=left.len()).rev() {
        let mut row = vec![false; right.len() + 1];
        for r in (0..=right.len()).rev() {
            row[r] = match (left.get(l), right.get(r)) {
                (None, None) => true,
                (Some(a), _) if any(a) => below[r] || (r < right.len() && row[r + 1]),
                (_, Some(b)) if any(b) => row[r + 1] || (l < left.len() && below[r]),
                (Some(a), Some(b)) => one(a, b) && below[r + 1],
                _ => false,
            };
        }
        below = row;
    }
    below[0]
}

fn meet(left: &[Part], right: &[Part]) -> bool {
    can_be_same(
        left,
        right,
        |part| *part == Part::AnyFolders,
        |a, b| match (a, b) {
            (Part::Name(a), Part::Name(b)) => can_be_same(
                a,
                b,
                |sign| *sign == Sign::Many,
                |a, b| a == b || *a == Sign::One || *b == Sign::One,
            ),
            _ => true,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claim(text: &str) -> Claim {
        Claim::parse(text).unwrap()
    }

    #[test]
    fn a_claim_covers_its_files_and_no_others() {
        for (text, path, wanted) in [
            ("src/orders/**", "src/orders/a/b.rs", true),
            ("src/orders", "src/orders/a.rs", true),
            ("src/orders/", "src/orders/a.rs", true),
            ("./src/orders.rs", "src/orders.rs", true),
            ("src/orders", "src/orders.rs", false),
            ("src/orders.*", "src/orders.rs", true),
            ("src/orders.*", "src/orders.test.ts", true),
            ("src/*.rs", "src/a/b.rs", false),
            ("**/*.md", "docs/a/b.md", true),
            ("**/*.md", "README.md", true),
            ("app/[id]/page.tsx", "app/[id]/page.tsx", true),
            ("app/[id]/page.tsx", "app/i/page.tsx", false),
            ("app/(shop)/**", "app/(shop)/cart.tsx", true),
            ("src\\win.rs", "src/win.rs", true),
            ("README.md", "readme.md", true),
            ("**", "anything/at/all", true),
            ("test_?.py", "test_1.py", true),
            ("test_?.py", "test_10.py", false),
        ] {
            assert_eq!(claim(text).covers(path), wanted, "{text} and {path}");
        }
    }

    /// A star in the name of a real file means only itself.
    #[test]
    fn a_path_is_never_a_pattern() {
        assert!(!claim("a.rs").covers("*"));
        assert!(!claim("src/a.rs").covers("src/?.rs"));
        assert!(claim("src/*").covers("src/*"));
    }

    #[test]
    fn patterns_that_could_mean_one_file_overlap() {
        for (left, right, wanted) in [
            ("src/a/**", "src/b/**", false),
            ("src/**", "src/b/c.rs", true),
            ("**/*.rs", "src/a.rs", true),
            ("**/*.rs", "src/a.ts", false),
            ("src/*.rs", "src/*.ts", false),
            ("**/*.rs", "src/my.app/", true),
            ("src/a*", "src/*b", true),
            ("src/a*", "src/b*", false),
            ("docs/readme.md", "docs/README.md", true),
            ("src/orders", "src/orders/tests", true),
            ("src/orders", "src/orders_old", false),
        ] {
            assert_eq!(claim(left).overlaps(&claim(right)), wanted, "{left} and {right}");
            assert_eq!(claim(right).overlaps(&claim(left)), wanted, "{right} and {left}");
        }
    }

    #[test]
    fn what_leads_out_of_the_project_is_refused() {
        for text in ["/etc/hosts", "../a", "src/../../a", "~/a", "C:\\a", "", ".", "/", ".git/hooks", ".GIT"]
        {
            assert!(Claim::parse(text).is_err(), "{text}");
        }
        assert!(Claim::parse(".github/workflows/ci.yml").is_ok());
    }

    #[test]
    fn a_nasty_pattern_costs_no_more_than_its_length() {
        let (left, right) = ("*a".repeat(300), "a*".repeat(300));
        let start = std::time::Instant::now();
        assert!(claim(&left).overlaps(&claim(&right)));
        assert!(start.elapsed().as_millis() < 500);
    }
}
