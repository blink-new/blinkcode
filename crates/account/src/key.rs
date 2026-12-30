use blinkcode_protocol::Secret;

/// What a Blink key opens, read from its first letters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyKind {
    /// `blnk_ak_`: AI, projects, databases and deploys, as the person who made it. The shared sign-in.
    Workspace,
    /// `blnk_ai_`: AI only, given out by a company.
    AiOnly,
    /// `blnk_oa_`: AI only, from the sign-in with a monthly limit.
    AiSignIn,
}

impl KeyKind {
    pub fn of(key: &Secret) -> Option<Self> {
        match key.expose().get(..8)? {
            "blnk_ak_" => Some(Self::Workspace),
            "blnk_ai_" => Some(Self::AiOnly),
            "blnk_oa_" => Some(Self::AiSignIn),
            _ => None,
        }
    }

    /// Only a workspace key can read the balance, and only it works for the `blink` CLI.
    pub fn is_workspace(self) -> bool {
        self == Self::Workspace
    }
}

/// Why a pasted text can't be used as a key. The text itself is never repeated.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PastedKeyProblem {
    #[error("Nothing was pasted.")]
    Empty,
    #[error("That is not a Blink key. A key begins with blnk_ak_.")]
    NotAKey,
    #[error("That is {0}. It can't run models. Paste a key that begins with blnk_ak_.")]
    WrongKind(&'static str),
    #[error("The key is not complete, or something else was pasted with it. Copy it again.")]
    Damaged,
}

/// Turns what a person pasted into a key: spaces, line ends, quotes, `Bearer`, a variable name and
/// the marks a terminal puts around pasted text are taken off.
pub fn clean_pasted_key(pasted: &str) -> Result<Secret, PastedKeyProblem> {
    let without_marks = pasted.replace("\u{1b}[200~", "").replace("\u{1b}[201~", "");
    let not_text = |c: char| {
        c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '`' | '\u{feff}' | '\u{200b}')
    };
    let mut text = without_marks.trim_matches(not_text);
    for lead in ["export ", "BLINK_API_KEY=", "Authorization:", "Bearer "] {
        if let Some(start) = text.get(..lead.len())
            && start.eq_ignore_ascii_case(lead)
        {
            text = text[lead.len()..].trim_matches(not_text);
        }
    }
    if text.is_empty() {
        return Err(PastedKeyProblem::Empty);
    }
    let Some(rest) = text.strip_prefix("blnk_") else { return Err(PastedKeyProblem::NotAKey) };
    let body = match rest.get(..3) {
        Some("ak_" | "ai_" | "oa_") => &rest[3..],
        Some("mk_") => return Err(PastedKeyProblem::WrongKind("a management key")),
        Some("sk_") => return Err(PastedKeyProblem::WrongKind("a project's secret key")),
        Some("pk_") => return Err(PastedKeyProblem::WrongKind("a project's public key")),
        Some("tk_" | "rk_") => {
            return Err(PastedKeyProblem::WrongKind("the key of a project without an account"));
        }
        Some("bk_" | "pg_" | "wt_") => return Err(PastedKeyProblem::WrongKind("a key of a running project")),
        _ => return Err(PastedKeyProblem::NotAKey),
    };
    let good =
        body.len() >= 16 && body.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
    if good { Ok(Secret::new(text)) } else { Err(PastedKeyProblem::Damaged) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "blnk_ak_0123456789abcdefTEST";

    /// MODEL-282, TUI-198
    #[test]
    fn a_badly_pasted_key_is_cleaned() {
        for pasted in [
            KEY.to_owned(),
            format!("  {KEY}\r\n"),
            format!("\"{KEY}\""),
            format!("Bearer {KEY}"),
            format!("Authorization: Bearer {KEY}"),
            format!("export BLINK_API_KEY='{KEY}'"),
            format!("\u{1b}[200~{KEY}\n\u{1b}[201~"),
            format!("\u{feff}{KEY}"),
        ] {
            assert_eq!(clean_pasted_key(&pasted).unwrap().expose(), KEY, "{pasted:?}");
        }
    }

    /// MODEL-282
    #[test]
    fn a_wrong_kind_is_named_and_the_text_is_not_repeated() {
        let error = clean_pasted_key("blnk_sk_0123456789abcdef").unwrap_err();
        assert_eq!(error, PastedKeyProblem::WrongKind("a project's secret key"));
        assert!(!error.to_string().contains("0123"));
        assert_eq!(clean_pasted_key("sk-ant-1234"), Err(PastedKeyProblem::NotAKey));
        assert_eq!(clean_pasted_key(" \n"), Err(PastedKeyProblem::Empty));
        assert_eq!(clean_pasted_key("blnk_ak_0123"), Err(PastedKeyProblem::Damaged));
        assert_eq!(clean_pasted_key(&format!("{KEY} {KEY}")), Err(PastedKeyProblem::Damaged));
        assert_eq!(clean_pasted_key("blnk_ak_0123456789ébcdef"), Err(PastedKeyProblem::Damaged));
        assert_eq!(clean_pasted_key("blnk_é"), Err(PastedKeyProblem::NotAKey));
    }

    #[test]
    fn the_kind_is_read_from_the_key() {
        assert_eq!(KeyKind::of(&Secret::new(KEY)), Some(KeyKind::Workspace));
        assert_eq!(KeyKind::of(&Secret::new("blnk_oa_x")), Some(KeyKind::AiSignIn));
        assert_eq!(KeyKind::of(&Secret::new("é")), None);
    }
}
