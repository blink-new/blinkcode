//! Layers that forget to pass something on.
//!
//! A method of a trait with a default is easy to add, and easy to miss in a type that stands around another one of the
//! same trait: everything compiles, and whoever asks the layer gets the default in silence. So whoever holds something
//! of a trait, and is of it too, answers every method by itself.
#![allow(clippy::unwrap_used, reason = "only a test reads this")]

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use anyhow::Context;
use proc_macro2::{Delimiter, TokenStream, TokenTree};

use crate::{found::list, tables::Place};

/// What the sources say, as far as it matters here.
#[derive(Default)]
struct Sources {
    /// The methods with a default, by the name of their trait.
    defaults: BTreeMap<String, Vec<String>>,
    /// The names in the fields of a type, by its crate and its own name.
    held: BTreeMap<(String, String), BTreeSet<String>>,
    answers: Vec<Answers>,
}

/// `impl Trait for Type`
struct Answers {
    home: String,
    of: String,
    by: String,
    methods: Vec<String>,
    /// Every name in front of the trait: `impl<R: Trait> Trait for Type<R>` holds one by its parameter.
    parameters: BTreeSet<String>,
    place: Place,
}

/// A sentence for each layer that leaves a default to whoever asks it.
fn forgetful(root: &Path) -> anyhow::Result<Vec<String>> {
    let mut files: Vec<PathBuf> = Vec::new();
    list(&root.join("crates"), &mut files)?;
    files.sort();
    let mut sources = Sources::default();
    for path in files {
        let file = path.strip_prefix(root).unwrap_or(&path);
        let mut parts = file.components().skip(1).map(|part| part.as_os_str().to_string_lossy());
        let (Some(home), Some(kind)) = (parts.next(), parts.next()) else { continue };
        let is_rust = file.extension().is_some_and(|ending| ending == "rs");
        let is_test = file.file_stem().is_some_and(|name| name.to_string_lossy().ends_with("tests"));
        if kind == "src" && is_rust && !is_test {
            let text = fs::read_to_string(&path).with_context(|| format!("can't read {}", path.display()))?;
            sources.read(&home, file, &text)?;
        }
    }
    Ok(sources.forgetful())
}

impl Sources {
    fn read(&mut self, home: &str, file: &Path, text: &str) -> anyhow::Result<()> {
        let tokens: TokenStream =
            text.parse().map_err(|error| anyhow::anyhow!("{} is no Rust: {error}", file.display()))?;
        self.walk(home, file, tokens);
        Ok(())
    }

    fn walk(&mut self, home: &str, file: &Path, tokens: TokenStream) {
        let mut tokens = tokens.into_iter().peekable();
        let mut is_test = false;
        while let Some(token) = tokens.next() {
            match token {
                TokenTree::Punct(sign) if sign.as_char() == '#' => {
                    if let Some(TokenTree::Group(attribute)) = tokens.peek() {
                        is_test |= attribute.stream().to_string().replace(' ', "") == "cfg(test)";
                    }
                }
                TokenTree::Ident(word)
                    if ["trait", "struct", "impl", "mod"].iter().any(|kind| word == kind) =>
                {
                    let line = word.span().start().line;
                    // `struct Name(…);` has its end behind the fields, and the others have theirs in them.
                    let mut head = Vec::new();
                    let mut body = None;
                    for token in tokens.by_ref() {
                        match token {
                            TokenTree::Group(group) if group.delimiter() == Delimiter::Brace => {
                                body = Some(group.stream());
                                break;
                            }
                            TokenTree::Punct(sign) if sign.as_char() == ';' => break,
                            token => head.push(token),
                        }
                    }
                    if !std::mem::take(&mut is_test) {
                        let place = Place { file: file.to_owned(), line };
                        self.item(home, &word.to_string(), head, body, place);
                    }
                }
                TokenTree::Group(_) => {}
                TokenTree::Ident(word) if word == "pub" => {}
                _ => is_test = false,
            }
        }
    }

    fn item(
        &mut self,
        home: &str,
        kind: &str,
        head: Vec<TokenTree>,
        body: Option<TokenStream>,
        place: Place,
    ) {
        let name = head.first().map(ToString::to_string).unwrap_or_default();
        let body = body.unwrap_or_default();
        match kind {
            "mod" => self.walk(home, &place.file, body),
            "trait" => {
                let with_default = methods(body).into_iter().filter(|(_, has_body)| *has_body);
                self.defaults.insert(name, with_default.map(|(name, _)| name).collect());
            }
            "struct" => {
                let fields = head.into_iter().skip(1).chain(body).collect();
                self.held.insert((home.to_owned(), name), names(fields));
            }
            _ => {
                let Some(at) = head.iter().position(|token| token.to_string() == "for") else { return };
                let (before, after) = (&head[..at], &head[at + 1..]);
                let last = last_of_path(before);
                let first = after.iter().find_map(|token| match token {
                    TokenTree::Ident(word) => Some(word.to_string()),
                    _ => None,
                });
                let (Some(last), Some(by)) = (last, first) else { return };
                self.answers.push(Answers {
                    home: home.to_owned(),
                    of: before[last].to_string(),
                    by,
                    methods: methods(body).into_iter().map(|(name, _)| name).collect(),
                    parameters: names(before[..last].iter().cloned().collect()),
                    place,
                });
            }
        }
    }

    fn forgetful(&self) -> Vec<String> {
        let mut all = Vec::new();
        for one in &self.answers {
            let Some(defaults) = self.defaults.get(&one.of) else { continue };
            let empty = BTreeSet::new();
            let held = self.held.get(&(one.home.clone(), one.by.clone())).unwrap_or(&empty);
            let is_one = |name: &String| {
                *name == one.of
                    || *name != one.by
                        && self.answers.iter().any(|other| other.of == one.of && other.by == *name)
            };
            if !held.iter().any(is_one) && !one.parameters.contains(&one.of) {
                continue;
            }
            let missing: Vec<&str> =
                defaults.iter().filter(|name| !one.methods.contains(name)).map(String::as_str).collect();
            if !missing.is_empty() {
                all.push(format!(
                    "{}:{}: {} stands around another {} and doesn't answer {}. Pass it on, or say there why not.",
                    one.place.file.display(),
                    one.place.line,
                    one.by,
                    one.of,
                    missing.join(", ")
                ));
            }
        }
        all
    }
}

/// The name of the trait in `<R: Other> path::Trait<X>`: the last one outside of angle brackets.
fn last_of_path(head: &[TokenTree]) -> Option<usize> {
    let mut depth = 0_usize;
    let mut last = None;
    for (at, token) in head.iter().enumerate() {
        match token {
            TokenTree::Punct(sign) if sign.as_char() == '<' => depth += 1,
            TokenTree::Punct(sign) if sign.as_char() == '>' => depth = depth.saturating_sub(1),
            TokenTree::Ident(_) if depth == 0 => last = Some(at),
            _ => {}
        }
    }
    last
}

/// Each method, and whether it has a body.
fn methods(body: TokenStream) -> Vec<(String, bool)> {
    let mut all = Vec::new();
    let mut tokens = body.into_iter();
    while let Some(token) = tokens.next() {
        if !matches!(&token, TokenTree::Ident(word) if word == "fn") {
            continue;
        }
        let name = tokens.next().map(|name| name.to_string()).unwrap_or_default();
        let has_body = tokens.by_ref().find_map(|token| match token {
            TokenTree::Group(group) if group.delimiter() == Delimiter::Brace => Some(true),
            TokenTree::Punct(sign) if sign.as_char() == ';' => Some(false),
            _ => None,
        });
        all.push((name, has_body == Some(true)));
    }
    all
}

/// Every name in it, however deep.
fn names(tokens: TokenStream) -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    for token in tokens {
        match token {
            TokenTree::Ident(word) => drop(all.insert(word.to_string())),
            TokenTree::Group(group) => all.extend(names(group.stream())),
            _ => {}
        }
    }
    all
}

#[test]
fn our_own_layers_pass_everything_on() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let forgetful = forgetful(root).unwrap();
    assert!(forgetful.is_empty(), "\n{}", forgetful.join("\n"));
}

#[test]
fn only_who_holds_another_one_has_to_answer_everything() {
    let mut sources = Sources::default();
    let text = r"
        pub trait Runs: Send {
            async fn start(&self) -> bool;
            /// Said by few.
            fn stays(&self) -> Vec<&'static str> { Vec::new() }
        }
        struct Real;
        impl Runs for Real { async fn start(&self) -> bool { true } }
        struct Boxed(Arc<dyn Runs>);
        impl Runs for Boxed { async fn start(&self) -> bool { self.0.start().await } }
        pub(crate) struct Named { real: Option<Real>, count: usize }
        impl crate::Runs for Named { async fn start(&self) -> bool { false } }
        struct Any<R> { inner: R }
        impl<R: Runs> Runs for Any<R> { async fn start(&self) -> bool { self.inner.start().await } }
        struct Good { inner: Box<dyn Runs> }
        impl Runs for Good { async fn start(&self) -> bool { true } fn stays(&self) -> Vec<&'static str> { self.inner.stays() } }
        struct Again { me: Weak<Again> }
        impl Runs for Again { async fn start(&self) -> bool { true } }
        #[cfg(test)]
        mod tests {
            struct Probe(Real);
            impl Runs for Probe { async fn start(&self) -> bool { true } }
        }
    ";
    sources.read("tools", Path::new("crates/tools/src/a.rs"), text).unwrap();
    let found = sources.forgetful();
    let who: Vec<&str> = found.iter().filter_map(|line| line.split(' ').nth(1)).collect();
    assert_eq!(who, ["Boxed", "Named", "Any"], "{found:#?}");
    assert!(
        found[0].contains("crates/tools/src/a.rs:10: Boxed") && found[0].contains("doesn't answer stays")
    );
}
