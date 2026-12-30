//! The first message of an encrypted connection says in plain text which server it is for. Large
//! networks serve thousands of names at one address, and go by this one.

/// More than any first message needs, also with keys that hold against quantum computers.
pub const LONGEST: usize = 64 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Hello {
    For(String),
    /// Not encrypted, or without a name.
    Silent,
    /// The rest has yet to come.
    Unfinished,
}

/// The answer to one that is for a host that isn't allowed: "unrecognized name", for good.
pub const REFUSED: &[u8] = &[21, 3, 3, 0, 2, 2, 112];

const HANDSHAKE: u8 = 22;
const CLIENT_HELLO: u8 = 1;
const SERVER_NAME: usize = 0;

/// RFC 8446, sections 5.1 and 4.1.2, and RFC 6066 for the name.
pub fn read(mut bytes: &[u8]) -> Hello {
    // One message can be cut into several records.
    let mut message = Vec::new();
    loop {
        match message[..] {
            [CLIENT_HELLO, a, b, c, ..] => {
                let length = usize::from(a) << 16 | usize::from(b) << 8 | usize::from(c);
                if length > LONGEST {
                    return Hello::Silent;
                }
                if message.len() >= 4 + length {
                    let name = name(&message[4..4 + length]);
                    return name.map_or(Hello::Silent, Hello::For);
                }
            }
            [other, ..] if other != CLIENT_HELLO => return Hello::Silent,
            _ => {}
        }
        if bytes.first().is_some_and(|kind| *kind != HANDSHAKE) {
            return Hello::Silent;
        }
        let Some((head, rest)) = bytes.split_at_checked(5) else { return Hello::Unfinished };
        let length = usize::from(head[3]) << 8 | usize::from(head[4]);
        let there = &rest[..length.min(rest.len())];
        if length == 0 {
            return Hello::Silent;
        }
        message.extend_from_slice(there);
        if there.len() < length {
            // What there is of it can be all that is needed, but then the loop would have said so.
            return Hello::Unfinished;
        }
        bytes = &rest[length..];
    }
}

fn name(mut hello: &[u8]) -> Option<String> {
    let rest = &mut hello;
    // The version, and a random number.
    take(rest, 2 + 32)?;
    // The session, the ciphers and the ways to compress.
    for size in [1, 2, 1] {
        list(rest, size)?;
    }
    let mut extensions = list(rest, 2)?;
    while !extensions.is_empty() {
        let kind = number(take(&mut extensions, 2)?);
        let mut content = list(&mut extensions, 2)?;
        if kind == SERVER_NAME {
            let mut names = list(&mut content, 2)?;
            let is_host = take(&mut names, 1)? == [0];
            let name = std::str::from_utf8(list(&mut names, 2)?).ok()?;
            return is_host.then(|| name.to_owned());
        }
    }
    None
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

#[cfg(test)]
mod tests {
    use super::*;

    fn with_length(size: usize, content: &[u8]) -> Vec<u8> {
        let length = content.len().to_be_bytes();
        [&length[length.len() - size..], content].concat()
    }

    /// The message alone, with another extension before the name.
    fn message(name: Option<&str>) -> Vec<u8> {
        let mut extensions = [&[0, 43][..], &with_length(2, &[2, 3, 4])].concat();
        if let Some(name) = name {
            let names = with_length(2, &[&[0][..], &with_length(2, name.as_bytes())].concat());
            extensions.extend([&[0, 0][..], &with_length(2, &names)].concat());
        }
        let body = [
            &[3, 3][..],
            &[7; 32],
            &with_length(1, &[9; 32]),
            &with_length(2, &[19, 1]),
            &with_length(1, &[0]),
            &with_length(2, &extensions),
        ];
        [&[CLIENT_HELLO][..], &with_length(3, &body.concat())].concat()
    }

    fn records(message: &[u8], each: usize) -> Vec<u8> {
        message
            .chunks(each)
            .flat_map(|part| [&[HANDSHAKE, 3, 1][..], &with_length(2, part)].concat())
            .collect()
    }

    #[test]
    fn the_name_is_found_however_the_message_is_cut() {
        let message = message(Some("a.test"));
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
    fn anything_else_says_nothing() {
        assert_eq!(read(&records(&message(None), 5000)), Hello::Silent);
        for other in
            [&b"GET / HTTP/1.1\r\n"[..], b"SSH-2.0-x\r\n", &[HANDSHAKE, 3, 1, 0, 0], &[21, 3, 3, 0, 2]]
        {
            assert_eq!(read(other), Hello::Silent, "{other:?}");
        }
        let mut broken = message(Some("a.test"));
        // Each length is a lie once. None of them may lead outside of what is there.
        for at in 4..broken.len() {
            let before = std::mem::replace(&mut broken[at], 255);
            let _ = read(&records(&broken, 5000));
            broken[at] = before;
        }
        assert_eq!(read(&records(&[2, 0, 0, 1, 0], 5000)), Hello::Silent);
    }
}
