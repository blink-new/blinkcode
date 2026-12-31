//! Most models write `cd /the/project && make`, though every command starts there already. It isn't shown: in a
//! narrow window nothing else would be left of the row. What is asked about, saved and run stays the whole line.

/// The line as it is shown to somebody who knows that it starts in `folder`. A `cd` to any other place stays,
/// because it matters.
pub fn without_cd<'a>(command: &'a str, folder: &str) -> &'a str {
    let rest = |command: &'a str| {
        let (cd, rest) = command.trim_start().strip_prefix("cd ")?.split_once("&&")?;
        let rest = rest.trim_start_matches([' ', '\t']);
        let rest = rest.strip_prefix("\\\n").unwrap_or(rest).trim_start();
        (is_word_for(cd.trim_matches(' '), folder) && !rest.is_empty()).then_some(rest)
    };
    rest(command).unwrap_or(command)
}

/// Whether the shell reads this one word as exactly that folder. With anything in it that could mean more, no.
fn is_word_for(word: &str, folder: &str) -> bool {
    let quoted = |sign: char| word.strip_prefix(sign)?.strip_suffix(sign);
    let inside = quoted('"').or_else(|| quoted('\''));
    let is_plain = |sign: char| sign.is_alphanumeric() || "/._-+@%,:".contains(sign);
    let means_itself = match inside {
        Some(inside) => !inside.contains(['"', '\'', '`', '$', '!', '\n']),
        None => word.chars().all(is_plain) && !word.starts_with('-'),
    };
    let word = inside.unwrap_or(word);
    let word = word.strip_suffix('/').filter(|word| !word.is_empty()).unwrap_or(word);
    means_itself && !folder.is_empty() && (word == folder || is_same_on_windows(word, folder))
}

/// `C:\work`, `C:/work` and `/c/work`, as Git Bash writes it.
fn is_same_on_windows(word: &str, folder: &str) -> bool {
    let Some((drive, rest)) = folder.split_once(":\\").filter(|(drive, _)| drive.len() == 1) else {
        return false;
    };
    let rest = rest.replace('\\', "/");
    let word = word.replace('\\', "/");
    word == format!("{drive}:/{rest}") || word == format!("/{}/{rest}", drive.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_way_into_the_folder_itself_is_left_out() {
        let shown = |command| without_cd(command, "/home/me/shop");
        for (command, seen) in [
            ("cd /home/me/shop && make test", "make test"),
            ("cd /home/me/shop/ && make test", "make test"),
            ("cd \"/home/me/shop\" && make", "make"),
            ("cd '/home/me/shop' &&make && cd /tmp && ls", "make && cd /tmp && ls"),
            ("cd /home/me/shop && \\\n  make", "make"),
            ("cd /home/me/shop &&\n  make\nls", "make\nls"),
        ] {
            assert_eq!(shown(command), seen, "{command}");
        }
        for command in [
            "make",
            "cd /home/me/shop",
            "cd /home/me/shop && ",
            "cd /home/me/shop/web && make",
            "cd /home/me/shopping && make",
            "cd /home/me/other && make",
            "cd /home/me/shop; make",
            "cd /home/me/shop || make",
            "cd /home/me/shop & make && ls",
            "cd /home/me/shop | tee a && ls",
            "cd /home/me/shop > a && ls",
            "cd .. && make",
            "cd - && make",
            "cd \"$HOME/shop\" && make",
            "cd $(touch a) /home/me/shop && make",
            "cd /home/me/shop /tmp && make",
            "echo cd /home/me/shop && make",
        ] {
            assert_eq!(shown(command), command);
        }
        assert_eq!(without_cd("cd  && make", ""), "cd  && make");
        assert_eq!(without_cd("cd '/a b' && make", "/a b"), "make");
        assert_eq!(without_cd("cd /a b && make", "/a b"), "cd /a b && make");
        assert_eq!(without_cd("cd '/a$b' && make", "/a$b"), "cd '/a$b' && make");
    }

    #[test]
    fn a_folder_on_windows_has_three_names() {
        for command in ["cd \"C:\\my work\" && dir", "cd 'C:/my work' && dir", "cd \"/c/my work\" && dir"] {
            assert_eq!(without_cd(command, "C:\\my work"), "dir", "{command}");
        }
        assert_eq!(without_cd("cd /d/work && dir", "C:\\work"), "cd /d/work && dir");
    }
}
