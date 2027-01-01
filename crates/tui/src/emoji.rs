//! `:smile:` becomes the picture when its second colon is typed, by the names that chats and GitHub have for them.

const NAMES: &[(&str, &str)] = &[
    ("+1", "👍"),
    ("-1", "👎"),
    ("100", "💯"),
    ("alarm_clock", "⏰"),
    ("angry", "😠"),
    ("art", "🎨"),
    ("bell", "🔔"),
    ("blue_heart", "💙"),
    ("blush", "😊"),
    ("book", "📖"),
    ("bookmark", "🔖"),
    ("boom", "💥"),
    ("broken_heart", "💔"),
    ("bug", "🐛"),
    ("bulb", "💡"),
    ("calendar", "📅"),
    ("cat", "🐱"),
    ("chart_with_upwards_trend", "📈"),
    ("clap", "👏"),
    ("cloud", "☁️"),
    ("coffee", "☕"),
    ("computer", "💻"),
    ("confetti_ball", "🎊"),
    ("confused", "😕"),
    ("construction", "🚧"),
    ("crossed_fingers", "🤞"),
    ("cry", "😢"),
    ("dog", "🐶"),
    ("earth_africa", "🌍"),
    ("exclamation", "❗"),
    ("exploding_head", "🤯"),
    ("eyes", "👀"),
    ("facepalm", "🤦"),
    ("fire", "🔥"),
    ("gear", "⚙️"),
    ("gift", "🎁"),
    ("green_heart", "💚"),
    ("grin", "😁"),
    ("grinning", "😀"),
    ("hammer", "🔨"),
    ("heart", "❤️"),
    ("heart_eyes", "😍"),
    ("heavy_check_mark", "✔️"),
    ("hourglass", "⌛"),
    ("hugs", "🤗"),
    ("innocent", "😇"),
    ("joy", "😂"),
    ("key", "🔑"),
    ("kissing_heart", "😘"),
    ("laughing", "😆"),
    ("link", "🔗"),
    ("lock", "🔒"),
    ("mag", "🔍"),
    ("memo", "📝"),
    ("moon", "🌙"),
    ("muscle", "💪"),
    ("neutral_face", "😐"),
    ("ok_hand", "👌"),
    ("package", "📦"),
    ("partying_face", "🥳"),
    ("pencil2", "✏️"),
    ("pizza", "🍕"),
    ("point_down", "👇"),
    ("point_left", "👈"),
    ("point_right", "👉"),
    ("point_up", "☝️"),
    ("poop", "💩"),
    ("pray", "🙏"),
    ("purple_heart", "💜"),
    ("question", "❓"),
    ("rainbow", "🌈"),
    ("raised_hands", "🙌"),
    ("recycle", "♻️"),
    ("red_circle", "🔴"),
    ("relieved", "😌"),
    ("robot", "🤖"),
    ("rocket", "🚀"),
    ("rofl", "🤣"),
    ("rotating_light", "🚨"),
    ("scream", "😱"),
    ("see_no_evil", "🙈"),
    ("shrug", "🤷"),
    ("skull", "💀"),
    ("sleeping", "😴"),
    ("slightly_smiling_face", "🙂"),
    ("smile", "😄"),
    ("smiley", "😃"),
    ("smirk", "😏"),
    ("sob", "😭"),
    ("sparkles", "✨"),
    ("star", "⭐"),
    ("star_struck", "🤩"),
    ("stuck_out_tongue", "😛"),
    ("sun", "☀️"),
    ("sunglasses", "😎"),
    ("sunny", "☀️"),
    ("sweat_smile", "😅"),
    ("tada", "🎉"),
    ("thinking", "🤔"),
    ("thumbsdown", "👎"),
    ("thumbsup", "👍"),
    ("tools", "🛠️"),
    ("trophy", "🏆"),
    ("truck", "🚚"),
    ("unamused", "😒"),
    ("upside_down_face", "🙃"),
    ("warning", "⚠️"),
    ("wave", "👋"),
    ("white_check_mark", "✅"),
    ("wink", "😉"),
    ("wrench", "🔧"),
    ("x", "❌"),
    ("yum", "😋"),
    ("zap", "⚡"),
];

/// Where `:name:` begins when these words end with one, and its picture. It stands alone or behind a space, so that
/// nothing in a path, a time or a line of code is ever taken for one.
pub fn at_end(words: &str) -> Option<(usize, &'static str)> {
    let inner = words.strip_suffix(':')?;
    let start = inner.rfind(':')?;
    let is_alone =
        inner[..start].chars().next_back().is_none_or(|before| before.is_whitespace() || before == '(');
    let name = &inner[start + 1..];
    let (_, picture) = NAMES.iter().find(|(known, _)| is_alone && *known == name)?;
    Some((start, picture))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_name_that_stands_alone_is_one() {
        assert_eq!(at_end(":smile:"), Some((0, "😄")));
        assert_eq!(at_end("well done :tada:"), Some((10, "🎉")));
        for words in ["smile:", ":smile", "std::x:", "a:x:", "12:100:", ":nothing_like_it:", "::", ":", ""] {
            assert_eq!(at_end(words), None, "{words}");
        }
    }

    /// The order lets one see at a glance what is there, and no name has two pictures.
    #[test]
    fn the_names_are_in_order() {
        assert!(NAMES.is_sorted_by(|one, other| one.0 < other.0));
    }
}
