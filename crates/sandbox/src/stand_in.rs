//! Files that a tool can't do without, and that hold passwords among other things. They are hidden,
//! and commands get a copy in which each password is replaced by a word that says so. The names
//! stay: a build that asks for `nexusPassword` and finds no such name fails before it has begun.
//!
//! On Linux the copy lies over the original, from memory. On macOS nothing can be laid over a file.
//! There it lies in the cache of the project, and the tools are told.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::SystemTime,
};

use crate::{environment::SECRET, plan::real, private};

const HIDDEN: &str = "[hidden]";
/// Nobody writes one by hand that is longer.
const LONGEST: u64 = 1 << 20;

pub struct StandIn {
    /// The original, where it really lies.
    pub place: PathBuf,
    pub text: Arc<[u8]>,
}

/// `hidden` are the private places that the person hasn't opened. What they have closed themselves,
/// in `unreadable`, has no copy.
pub fn all(hidden: &[PathBuf], unreadable: &[PathBuf]) -> Vec<StandIn> {
    let made = |place: PathBuf, without: fn(&str) -> String| {
        if !hidden.contains(&place) {
            return None;
        }
        let text = copy(&place, without)?;
        let place = real(&place);
        let is_closed = unreadable.iter().any(|closed| place.starts_with(real(closed)));
        (!is_closed).then_some(StandIn { place, text })
    };
    let maven = private::maven_settings().into_iter().filter_map(|place| made(place, xml));
    maven.chain(private::gradle_settings().into_iter().filter_map(|place| made(place, properties))).collect()
}

/// Why Maven or Gradle got no further, when it is because of us. `said` is what they printed.
pub fn explain(said: &str, readable: &[PathBuf], unreadable: &[PathBuf]) -> Option<String> {
    let opened: Vec<_> = readable.iter().map(|place| real(place)).collect();
    let is_closed = |place: &PathBuf| place.is_file() && !opened.contains(&real(place));
    let maven: Vec<_> = private::maven_settings().into_iter().filter(is_closed).collect();
    // On macOS, before Maven 3.9.
    let is_refused = |place: &&PathBuf| {
        let name = place.display().to_string();
        said.lines().any(|line| line.contains("Non-readable settings") && line.contains(&name))
    };
    if let Some(place) = maven.iter().find(is_refused) {
        let name = by_home(&real(place));
        return Some(format!(
            "Maven can't read {name}, which is closed to commands because it may hold passwords"
        ));
    }
    // Maven 3.9, Maven 3.8 and Gradle.
    if !["status code: 401", "status: 401", "status code 401"].iter().any(|sign| said.contains(sign)) {
        return None;
    }
    let hidden = [maven, private::gradle_settings().into_iter().filter(is_closed).collect()].concat();
    let has_password = |copy: &StandIn| copy.text.windows(HIDDEN.len()).any(|part| part == HIDDEN.as_bytes());
    let names: Vec<_> = all(&hidden, unreadable)
        .iter()
        .filter(|copy| has_password(copy))
        .map(|copy| by_home(&copy.place))
        .collect();
    (!names.is_empty()).then(|| {
        format!(
            "the server refused the login, and commands see {HIDDEN} in place of each password in {}",
            names.join(" and ")
        )
    })
}

/// As people write it.
fn by_home(place: &Path) -> String {
    let mut homes = private::home().into_iter().chain(private::homes());
    let below = homes.find_map(|home| Some(place.strip_prefix(real(&home)).ok()?.to_owned()));
    below.map_or_else(|| place.display().to_string(), |below| format!("~/{}", below.display()))
}

type Copies = BTreeMap<PathBuf, (SystemTime, u64, Arc<[u8]>)>;

/// Made anew when the original has changed, because every command asks for it.
fn copy(place: &Path, without: fn(&str) -> String) -> Option<Arc<[u8]>> {
    static MADE: Mutex<Copies> = Mutex::new(BTreeMap::new());
    let about = place.metadata().ok()?;
    let (changed, size) = (about.modified().ok()?, about.len());
    let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((then, length, text)) = made.get(place)
        && (*then, *length) == (changed, size)
    {
        return Some(Arc::clone(text));
    }
    let text: Arc<[u8]> = to_bytes(&without(&read(place)?)).into();
    made.insert(place.to_owned(), (changed, size, Arc::clone(&text)));
    Some(text)
}

/// Each byte as one letter, whatever the encoding: files of Java are Latin-1 by the rules, and
/// UTF-8 in most projects. What we look for is the same in both, and the rest stays as it is. In
/// UTF-16 we would find nothing, so there is no copy.
fn read(place: &Path) -> Option<String> {
    let about = place.metadata().ok()?;
    let bytes = (about.is_file() && about.len() <= LONGEST).then(|| std::fs::read(place).ok())??;
    (!bytes.contains(&0)).then(|| bytes.into_iter().map(char::from).collect())
}

fn to_bytes(text: &str) -> Vec<u8> {
    text.chars().map(|letter| u8::try_from(letter).unwrap_or(b'?')).collect()
}

/// `nexusPassword`, `signing.password`, `RELEASE_STORE_PASSWORD`, `gpr.key`, `nexuspassword`.
fn sounds_like_a_key(name: &str) -> bool {
    let mut parts = vec![String::new()];
    let mut before = ' ';
    for letter in name.chars() {
        if !letter.is_ascii_alphanumeric() || before.is_ascii_lowercase() && letter.is_ascii_uppercase() {
            parts.push(String::new());
        }
        if let Some(part) = parts.last_mut().filter(|_| letter.is_ascii_alphanumeric()) {
            part.push(letter.to_ascii_uppercase());
        }
        before = letter;
    }
    // A short one, such as `KEY`, is the end of too many other words.
    parts.iter().any(|part| SECRET.iter().any(|of| part == of || of.len() > 4 && part.ends_with(of)))
}

/// `gradle.properties`. A comment counts too: often it is a line that somebody switched off.
fn properties(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = text.split_inclusive('\n');
    let mut all = String::with_capacity(text.len());
    while let Some(first) = lines.next() {
        let mut line = first.to_owned();
        let is_comment = first.trim_start().starts_with(['#', '!']);
        while !is_comment && goes_on(&line) {
            let Some(next) = lines.next() else { break };
            line.push_str(next);
        }
        let body = line.trim_start_matches(|letter: char| letter.is_whitespace() || "#!".contains(letter));
        let from = line.len() - body.len();
        let name = from + end_of_name(body);
        let is_empty = line[name..].trim_matches([' ', '\t', '\n', '=', ':']).is_empty();
        if sounds_like_a_key(&line[from..name]) && !is_empty {
            all.extend([&line[..name], "=", HIDDEN, "\n"]);
        } else {
            all.push_str(&line);
        }
    }
    blinkcode_config::hide_secrets(&all)
}

/// A line that ends with a backslash, unless that one stands for itself.
fn goes_on(line: &str) -> bool {
    let line = line.trim_end_matches('\n');
    (line.len() - line.trim_end_matches('\\').len()) % 2 == 1
}

fn end_of_name(line: &str) -> usize {
    let mut is_plain = false;
    let end = line.find(|letter: char| {
        is_plain = !is_plain && letter == '\\';
        !is_plain && (letter.is_whitespace() || matches!(letter, '=' | ':'))
    });
    end.unwrap_or(line.len())
}

/// `settings.xml`: `<password>`, `<passphrase>`, `<privateKey>`, a property such as `<sonar.token>`,
/// and `<value>`, which is what a header has. In a comment too.
fn xml(text: &str) -> String {
    let mut all = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        let tag = &rest[at + 1..];
        let Some(length) = tag.find(['<', '>']) else { break };
        // As in `<!-- <password>`: the first one opens nothing that ends here.
        let is_whole = tag[length..].starts_with('>');
        let (before, after) = rest.split_at(at + 1 + length + usize::from(is_whole));
        all.push_str(before);
        rest = after;
        let tag = &tag[..length];
        let name = tag.split(|letter: char| letter.is_whitespace()).next().unwrap_or_default();
        let is_start = is_whole && !tag.starts_with(['/', '!', '?']) && !tag.ends_with('/');
        if !is_start || !(sounds_like_a_key(name) || name == "value") {
            continue;
        }
        let end = rest.find(&format!("</{name}")).unwrap_or(rest.len());
        if !holds_elements(&rest[..end]) && !rest[..end].trim().is_empty() {
            all.push_str(HIDDEN);
            rest = &rest[end..];
        }
    }
    all.push_str(rest);
    blinkcode_config::hide_secrets(&all)
}

/// The first thing in there is an element, and not a text.
fn holds_elements(inside: &str) -> bool {
    let mut inside = inside.trim_start();
    while let Some((_, after)) = inside.strip_prefix("<!--").and_then(|comment| comment.split_once("-->")) {
        inside = after.trim_start();
    }
    inside.strip_prefix('<').is_some_and(|tag| tag.starts_with(|letter: char| letter.is_ascii_alphabetic()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_says_that_it_is_a_key() {
        for name in [
            "nexusPassword",
            "nexuspassword",
            "signing.password",
            "RELEASE_STORE_PASSWORD",
            "gpr.key",
            "gradle.publish.secret",
            "ossrhToken",
            "mavenApiKey",
            "systemProp.https.proxyPassword",
            "passphrase",
            "privateKey",
        ] {
            assert!(sounds_like_a_key(name), "{name}");
        }
        for name in [
            "nexusUsername",
            "org.gradle.jvmargs",
            "org.gradle.caching",
            "kotlin.native.cacheKind",
            "monkey",
            "authorName",
            "compass",
            "",
        ] {
            assert!(!sounds_like_a_key(name), "{name}");
        }
    }

    #[test]
    fn properties_keep_their_names() {
        let before = "org.gradle.jvmargs=-Xmx4g -Dfile.encoding=UTF-8\n\
                      nexusUser = ada\nnexusPassword = SECRET\n  signing.password:SECRET\ngpr.key SECRET\n\
                      #oldToken=SECRET\n# a word about nothing\nlongSecret=SECRET\\\n  SECRET\\\n  SECRET\nafter=1\n\
                      emptyPassword=\nurl=https\\://ada:SECRET@nexus.example.com/x\nplain=ghp_0123456789abcdefghijSECRET\n\
                      path=C\\:\\\\x\\\\\nlast.token=SECRET";
        let after = "org.gradle.jvmargs=-Xmx4g -Dfile.encoding=UTF-8\n\
                     nexusUser = ada\nnexusPassword=[hidden]\n  signing.password=[hidden]\ngpr.key=[hidden]\n\
                     #oldToken=[hidden]\n# a word about nothing\nlongSecret=[hidden]\nafter=1\n\
                     emptyPassword=\nurl=https\\://ada:[hidden]@nexus.example.com/x\nplain=[hidden]\n\
                     path=C\\:\\\\x\\\\\nlast.token=[hidden]\n";
        assert_eq!(properties(before), after);
        assert_eq!(properties("a=1\rpassword=SECRET\r\nb=2"), "a=1\npassword=[hidden]\nb=2");
    }

    #[test]
    fn xml_keeps_its_elements() {
        let before = "<?xml version=\"1.0\"?>\n<settings>\n<localRepository>/r</localRepository>\n\
             <server><id>x</id><username>ada</username><password>SECRET</password></server>\n\
             <server><privateKey>SECRET</privateKey><passphrase >SEC\nRET</passphrase></server>\n\
             <property><name>Private-Token</name><value>SECRET</value></property>\n\
             <!-- <password>SECRET</password> --><password><![CDATA[SEC<RET]]></password><password/>\n\
             <properties><sonar.token>SECRET</sonar.token><tokens><one>1</one></tokens></properties>\n\
             <mirror><url>https://ada:SECRET@nexus.example.com/x</url></mirror>\n</settings>\n";
        let after = "<?xml version=\"1.0\"?>\n<settings>\n<localRepository>/r</localRepository>\n\
             <server><id>x</id><username>ada</username><password>[hidden]</password></server>\n\
             <server><privateKey>[hidden]</privateKey><passphrase >[hidden]</passphrase></server>\n\
             <property><name>Private-Token</name><value>[hidden]</value></property>\n\
             <!-- <password>[hidden]</password> --><password>[hidden]</password><password/>\n\
             <properties><sonar.token>[hidden]</sonar.token><tokens><one>1</one></tokens></properties>\n\
             <mirror><url>https://ada:[hidden]@nexus.example.com/x</url></mirror>\n</settings>\n";
        assert_eq!(xml(before), after);
        let noted =
            "<token><!-- of Ada -->SECRET</token><tokens><!-- all --><a>1</a><key>SECRET</key></tokens>";
        let hidden = "<token>[hidden]</token><tokens><!-- all --><a>1</a><key>[hidden]</key></tokens>";
        assert_eq!(xml(noted), hidden);
        // Broken: rather too much than too little.
        assert_eq!(xml("<password>SECRET"), "<password>[hidden]");
        assert_eq!(xml("<a <password>SECRET</password>"), "<a <password>[hidden]</password>");
    }

    #[test]
    fn a_change_of_the_original_makes_a_new_copy() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("gradle.properties");
        let text = || copy(&file, properties).map(|text| String::from_utf8(text.to_vec()).unwrap());
        assert_eq!(text(), None);
        std::fs::write(&file, "token=SECRET\n").unwrap();
        for _ in 0..2 {
            assert_eq!(text().unwrap(), "token=[hidden]\n");
        }
        std::fs::write(&file, "token=SECRET\na=1\n").unwrap();
        assert_eq!(text().unwrap(), "token=[hidden]\na=1\n");
        std::fs::remove_file(&file).unwrap();
        assert_eq!(text(), None);
    }

    /// The words of the programs themselves, for files that are closed, opened, or without a password.
    #[test]
    fn what_a_closed_file_does_to_a_build_is_explained() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().canonicalize().unwrap();
        let (maven, gradle) = (home.join(".m2/settings.xml"), home.join(".gradle/gradle.properties"));
        for file in [&maven, &gradle] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        }
        // SAFETY: nothing else runs in this process yet.
        unsafe { std::env::set_var("HOME", &home) };
        // Maven 3.8.8. On macOS the reason in brackets is "Operation not permitted".
        let closed = format!(
            "[ERROR] Error executing Maven.\n\
             [ERROR] 1 problem was encountered while building the effective settings\n\
             [FATAL] Non-readable settings {0}: {0} (Permission denied) @ {0}\n",
            maven.display()
        );
        let refused = [
            // Maven 3.8.8, Maven 3.9.9 and Gradle 8.10.2.
            "[WARNING] Could not transfer metadata org.codehaus.mojo/maven-metadata.xml from/to nexus \
             (http://127.0.0.1:18081/repo): authentication failed for \
             http://127.0.0.1:18081/repo/org/codehaus/mojo/maven-metadata.xml, status: 401 Unauthorized",
            "[WARNING] Could not transfer metadata org.codehaus.mojo/maven-metadata.xml from/to nexus \
             (http://127.0.0.1:18081/repo): status code: 401, reason phrase: Unauthorized (401)",
            "            > Could not GET 'http://127.0.0.1:18081/repo/com/example/inner/1.0/inner-1.0.pom'. \
             Received status code 401 from server: Unauthorized",
        ];
        let why = |said: &str| explain(said, &[], &[]);
        assert_eq!(why(&closed), None, "there is no such file");
        assert_eq!(why(refused[0]), None);

        std::fs::write(&maven, "<settings><mirrors/></settings>").unwrap();
        std::fs::write(&gradle, "org.gradle.caching=true\n").unwrap();
        let of_maven =
            "Maven can't read ~/.m2/settings.xml, which is closed to commands because it may hold passwords";
        assert_eq!(why(&closed).as_deref(), Some(of_maven));
        assert_eq!(why(&closed.replace("/.m2/settings.xml", "/ci.xml")), None, "another file");
        assert_eq!(why(refused[1]), None, "no password is hidden");

        std::fs::write(&gradle, "nexusPassword=maple\n").unwrap();
        for said in refused {
            let why = why(said).unwrap();
            assert!(
                why.ends_with("see [hidden] in place of each password in ~/.gradle/gradle.properties"),
                "{why}"
            );
        }
        std::fs::write(&maven, "<settings><password>maple</password></settings>").unwrap();
        assert!(why(refused[0]).unwrap().ends_with("in ~/.m2/settings.xml and ~/.gradle/gradle.properties"));
        assert_eq!(why("BUILD FAILED: 401 tests failed"), None);

        let opened = [maven.clone(), gradle.clone()];
        assert_eq!(explain(&closed, &opened, &[]), None);
        assert_eq!(explain(refused[0], &opened, &[]), None);
    }

    /// What isn't a password comes out as it went in, in any encoding that a copy is made of.
    #[test]
    fn letters_stay_as_they_are() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("x");
        for bytes in [&b"name=J\xfcrgen\n"[..], "name=Jürgen 名\n".as_bytes()] {
            std::fs::write(&file, bytes).unwrap();
            assert_eq!(to_bytes(&properties(&read(&file).unwrap())), bytes);
            assert_eq!(to_bytes(&xml(&read(&file).unwrap())), bytes);
        }
        std::fs::write(&file, b"p\0a\0s\0s\0").unwrap();
        assert!(read(&file).is_none() && read(folder.path()).is_none());
    }
}
