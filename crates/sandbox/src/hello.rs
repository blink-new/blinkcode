//! The first message of an encrypted connection says in plain text which server it is for. Large
//! networks serve thousands of names at one address, and go by this one.

/// More than any first message needs, also with keys that hold against quantum computers.
pub const LONGEST: usize = 64 * 1024;

/// The longest name that can be looked up.
const LONGEST_NAME: usize = 253;

/// Whether this can be the name of a host, or an address.
pub fn is_name(text: &str) -> bool {
    let is_part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | ':');
    !text.is_empty() && text.len() <= LONGEST_NAME && text.chars().all(is_part)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Hello {
    For(String),
    /// The real name is encrypted (ECH), and this one stands for the whole network.
    Hides(String),
    /// Not encrypted, or without a name.
    Silent,
    /// The rest has yet to come.
    Unfinished,
    /// Begins like an encrypted connection and goes on as no program does. Servers read past
    /// some of that and find a name we haven't seen, so it goes nowhere.
    Odd,
}

/// The answer to one that is for a host that isn't allowed: "unrecognized name", for good.
pub const REFUSED: &[u8] = &[21, 3, 3, 0, 2, 2, 112];

/// The kinds of records there are in TLS.
const RECORDS: std::ops::RangeInclusive<u8> = 20..=23;
const HANDSHAKE: u8 = 22;
const CLIENT_HELLO: u8 = 1;
const SERVER_NAME: usize = 0;
const ENCRYPTED_HELLO: usize = 0xfe0d;

/// RFC 8446, sections 5.1 and 4.1.2, RFC 6066 for the name, and RFC 9849 for an encrypted one.
pub fn read(mut bytes: &[u8]) -> Hello {
    match bytes {
        [] => return Hello::Unfinished,
        [first, ..] if !RECORDS.contains(first) => return Hello::Silent,
        _ => {}
    }
    // One message can be cut into several records.
    let mut message = Vec::new();
    loop {
        match message[..] {
            [CLIENT_HELLO, a, b, c, ..] => {
                let length = usize::from(a) << 16 | usize::from(b) << 8 | usize::from(c);
                if length > LONGEST {
                    return Hello::Odd;
                }
                if message.len() >= 4 + length {
                    return named(&message[4..4 + length]).unwrap_or(Hello::Odd);
                }
            }
            [other, ..] if other != CLIENT_HELLO => return Hello::Odd,
            _ => {}
        }
        match bytes {
            [kind, ..] if *kind != HANDSHAKE => return Hello::Odd,
            [_, version, ..] if *version != 3 => return Hello::Odd,
            _ => {}
        }
        let Some((head, rest)) = bytes.split_at_checked(5) else { return Hello::Unfinished };
        let length = usize::from(head[3]) << 8 | usize::from(head[4]);
        if length == 0 {
            return Hello::Odd;
        }
        message.extend_from_slice(&rest[..length.min(rest.len())]);
        // What there is of a record can be all that is needed.
        bytes = rest.get(length..).unwrap_or_default();
    }
}

/// Nothing when it isn't put together as it should be. A server could read that in another way.
fn named(mut hello: &[u8]) -> Option<Hello> {
    let rest = &mut hello;
    // The version, and a random number.
    take(rest, 2 + 32)?;
    // The session, the ciphers and the ways to compress.
    for size in [1, 2, 1] {
        list(rest, size)?;
    }
    if rest.is_empty() {
        return Some(Hello::Silent);
    }
    let mut extensions = list(rest, 2)?;
    let (mut name, mut hides) = (None, false);
    while !extensions.is_empty() {
        let kind = number(take(&mut extensions, 2)?);
        let mut content = list(&mut extensions, 2)?;
        hides |= kind == ENCRYPTED_HELLO;
        if kind == SERVER_NAME {
            let mut names = list(&mut content, 2)?;
            let is_host = take(&mut names, 1)? == [0];
            let host = std::str::from_utf8(list(&mut names, 2)?).ok()?;
            let is_whole = content.is_empty() && names.is_empty();
            if !is_host || !is_whole || !is_name(host) || name.replace(host.to_owned()).is_some() {
                return None;
            }
        }
    }
    let found = |name| if hides { Hello::Hides(name) } else { Hello::For(name) };
    rest.is_empty().then(|| name.map_or(Hello::Silent, found))
}

/// What follows its own length, which takes this many bytes.
fn list<'a>(rest: &mut &'a [u8], size: usize) -> Option<&'a [u8]> {
    let length = number(take(rest, size)?);
    take(rest, length)
}

fn take<'a>(rest: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (taken, after) = rest.split_at_checked(count)?;
    *rest = after;
    Some(taken)
}

fn number(bytes: &[u8]) -> usize {
    bytes.iter().fold(0, |sum, byte| sum << 8 | usize::from(*byte))
}

/// First messages for the tests.
#[cfg(test)]
pub mod made {
    use super::{CLIENT_HELLO, HANDSHAKE};

    pub fn with_length(size: usize, content: &[u8]) -> Vec<u8> {
        let length = content.len().to_be_bytes();
        [&length[length.len() - size..], content].concat()
    }

    pub fn extension(kind: [u8; 2], content: &[u8]) -> Vec<u8> {
        [&kind[..], &with_length(2, content)].concat()
    }

    pub fn server_name(name: &str) -> Vec<u8> {
        let one = [&[0][..], &with_length(2, name.as_bytes())].concat();
        extension([0, 0], &with_length(2, &one))
    }

    pub fn message(extensions: &[u8]) -> Vec<u8> {
        let body = [
            &[3, 3][..],
            &[7; 32],
            &with_length(1, &[9; 32]),
            &with_length(2, &[19, 1]),
            &with_length(1, &[0]),
            &with_length(2, extensions),
        ];
        [&[CLIENT_HELLO][..], &with_length(3, &body.concat())].concat()
    }

    pub fn records(message: &[u8], each: usize) -> Vec<u8> {
        message.chunks(each).flat_map(|part| record(HANDSHAKE, part)).collect()
    }

    pub fn record(kind: u8, content: &[u8]) -> Vec<u8> {
        [&[kind, 3, 1][..], &with_length(2, content)].concat()
    }
}

#[cfg(test)]
mod tests {
    use super::{made::*, *};

    fn hello(extensions: &[&[u8]]) -> Vec<u8> {
        records(&message(&extensions.concat()), 5000)
    }

    /// An extension that comes before the name and doesn't matter.
    fn versions() -> Vec<u8> {
        extension([0, 43], &[2, 3, 4])
    }

    #[test]
    fn the_name_is_found_however_the_message_is_cut() {
        let message = message(&[versions(), server_name("a.test")].concat());
        for each in [1, 3, 50, 5000] {
            let all = records(&message, each);
            assert_eq!(read(&all), Hello::For("a.test".into()), "{each}");
            for end in 0..all.len() {
                assert_eq!(read(&all[..end]), Hello::Unfinished, "{end} of {each}");
            }
            // What comes after it doesn't matter.
            assert_eq!(read(&[&all[..], b"more"].concat()), Hello::For("a.test".into()));
        }
    }

    #[test]
    fn what_is_not_encrypted_or_has_no_name_says_nothing() {
        assert_eq!(read(&hello(&[&versions()])), Hello::Silent);
        for other in [&b"GET / HTTP/1.1\r\n"[..], b"SSH-2.0-x\r\n", &[0, 0, 0, 8], &[128, 46, 1, 3, 1]] {
            assert_eq!(read(other), Hello::Silent, "{other:?}");
        }
    }

    #[test]
    fn an_encrypted_name_is_told_apart() {
        let hides = extension([0xfe, 0x0d], &[0; 40]);
        let shown = server_name("network.test");
        assert_eq!(read(&hello(&[&shown, &hides])), Hello::Hides("network.test".into()));
        assert_eq!(read(&hello(&[&hides, &shown])), Hello::Hides("network.test".into()));
    }

    /// OpenSSL reads past an empty record, and others past a warning.
    #[test]
    fn nothing_stands_before_or_inside_the_first_message() {
        let whole = message(&server_name("a.test"));
        let good = records(&whole, 5000);
        let (warning, nothing) = (record(21, &[1, 90]), record(22, &[]));
        let cut =
            |between: &[u8]| [record(22, &whole[..20]), between.to_vec(), record(22, &whole[20..])].concat();
        let mut long = whole.clone();
        long[1] = 2;
        for (what, odd) in [
            ("a warning first", [&warning[..], &good].concat()),
            ("nothing first", [&nothing[..], &good].concat()),
            ("another kind first", [&record(20, &[1])[..], &good].concat()),
            ("data first", [&record(23, &[1])[..], &good].concat()),
            ("another message first", [&record(22, &[0, 0, 0, 0])[..], &good].concat()),
            ("a warning inside", cut(&warning)),
            ("nothing inside", cut(&nothing)),
            ("another version", [&[22, 2, 0][..], &good[3..]].concat()),
            ("too long", records(&long, 5000)),
        ] {
            assert_eq!(read(&odd), Hello::Odd, "{what}");
        }
    }

    #[test]
    fn a_name_that_can_be_read_in_two_ways_counts_as_none() {
        let two = [&[0][..], &with_length(2, b"a.test"), &[0], &with_length(2, b"b.test")].concat();
        let other_kind = [&[1][..], &with_length(2, b"a.test")].concat();
        for (what, extensions) in [
            ("twice", [server_name("a.test"), server_name("b.test")].concat()),
            ("two in one", extension([0, 0], &with_length(2, &two))),
            ("another kind", extension([0, 0], &with_length(2, &other_kind))),
            ("an end inside", server_name("b.test\0.a.test")),
            ("empty", server_name("")),
            ("more after it", extension([0, 0], &[&server_name("a.test")[4..], &[1]].concat())),
            ("cut off", server_name("a.test")[..9].to_vec()),
        ] {
            assert_eq!(read(&hello(&[&extensions])), Hello::Odd, "{what}");
        }
        let mut broken = message(&server_name("a.test"));
        // Each length is a lie once. None of them may lead outside of what is there.
        for at in 4..broken.len() {
            let before = std::mem::replace(&mut broken[at], 255);
            let _ = read(&records(&broken, 5000));
            broken[at] = before;
        }
    }
}
