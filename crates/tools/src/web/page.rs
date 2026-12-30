//! From HTML to Markdown a model can read: the text of the page, without what surrounds it.

use blinkcode_net::reqwest::Url;
use htmd::{
    HtmlToMarkdown,
    options::{NestingDepthLimit, Options},
};
use regex::Regex;

/// Never text of the page.
const NOISE: &[&str] =
    &["head", "script", "style", "noscript", "template", "svg", "iframe", "button", "select", "input"];
/// Around the text of the page.
const FRAME: &[&str] = &["nav", "footer", "aside", "form", "header"];

pub struct Page {
    pub title: String,
    pub text: String,
}

pub fn read(html: &str, url: &Url) -> Page {
    let title = between(html, "<title", "</title>").map(|title| markdown(title, &[])).unwrap_or_default();
    // Most pages say where their text is. Believe it only when there is some.
    let main = ["<main", "<article"].iter().zip(["</main>", "</article>"]).find_map(|(open, close)| {
        let text = markdown(between(html, open, close)?, FRAME);
        (text.len() > 500).then_some(text)
    });
    let text = main.unwrap_or_else(|| {
        let text = markdown(html, FRAME);
        if text.len() > 200 { text } else { markdown(html, &[]) }
    });
    // A title is plain text, not Markdown.
    let title = title.replace('\\', "");
    Page { title: title.split_whitespace().collect::<Vec<_>>().join(" "), text: tidy(&text, url) }
}

fn markdown(html: &str, skip: &[&str]) -> String {
    let options = Options {
        ul_bullet_spacing: 1,
        ol_number_spacing: 1,
        nesting_depth_limit: NestingDepthLimit::Omit(400),
        ..Options::default()
    };
    let skip = NOISE.iter().chain(skip).copied().collect();
    HtmlToMarkdown::builder().options(options).skip_tags(skip).build().convert(html).unwrap_or_default()
}

/// What is inside the first `open` and the last `close`.
fn between<'a>(html: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let lower = html.to_ascii_lowercase();
    let start = lower
        .match_indices(open)
        .map(|(at, _)| at)
        .find(|at| lower[at + open.len()..].starts_with(|c: char| c == '>' || c.is_ascii_whitespace()))?;
    let from = start + lower[start..].find('>')? + 1;
    let until = if close == "</title>" { lower[from..].find(close)? } else { lower[from..].rfind(close)? };
    Some(&html[from..from + until])
}

/// Links that work outside the page, no pictures written out as text, no empty space.
fn tidy(text: &str, url: &Url) -> String {
    #[expect(clippy::expect_used, reason = "both patterns are fixed and tested")]
    let (link, gaps) = (
        Regex::new(r"(!?)\[([^\[\]]*)\]\(([^()\s]+)").expect("a valid regex"),
        Regex::new(r"\n[ \t]*(\n[ \t]*){2,}").expect("a valid regex"),
    );
    let text = link.replace_all(text, |found: &regex::Captures<'_>| {
        let (mark, name, target) = (&found[1], &found[2], &found[3]);
        if target.starts_with("data:") {
            return format!("{mark}[{name}](data");
        }
        let target = url.join(target).map_or_else(|_| target.to_owned(), String::from);
        format!("{mark}[{name}]({target}")
    });
    gaps.replace_all(text.trim(), "\n\n").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(html: &str) -> Page {
        read(html, &Url::parse("https://example.com/docs/a").unwrap())
    }

    /// OC-068
    #[test]
    fn a_page_becomes_markdown_without_its_frame() {
        let body = "word ".repeat(120);
        let html = format!(
            "<html><head><title>The &amp; Title</title><style>x{{}}</style></head><body><nav><a href='/'>Home</a></nav>\
             <main class=x><h1>Head</h1><p>See <a href='../b?x=1'>this</a>.</p><ul><li>one</li></ul>\
             <pre><code class='language-rust'>let a = 1;</code></pre><p>{body}</p>\
             <img alt='dot' src='data:image/png;base64,AAAA'></main><footer>Legal</footer><script>evil()</script></body></html>"
        );
        let page = page(&html);
        assert_eq!(page.title, "The & Title");
        assert!(page.text.starts_with("# Head\n\nSee [this](https://example.com/b?x=1).\n\n* one\n\n```rust\nlet a = 1;\n```\n\nword"), "{}", page.text);
        for gone in ["Home", "Legal", "evil", "AAAA"] {
            assert!(!page.text.contains(gone), "{gone}");
        }
    }

    #[test]
    fn a_page_that_is_only_a_frame_is_shown_anyway() {
        assert_eq!(page("<nav><a href='https://a.example/'>A</a></nav>").text, "[A](https://a.example/)");
        assert_eq!(page("plain").text, "plain");
        assert_eq!(page("<TITLE>x</TITLE><p>é\u{130}</p>").text, "é\u{130}");
    }

    #[test]
    fn deep_and_broken_pages_end() {
        let deep = "<div>".repeat(5_000) + "x";
        assert!(crate::tool::guarded(move || page(&deep).text.len()).is_some());
        assert_eq!(page("<p>a<b>b<p>c").text, "a**b**\n\n**c**");
    }
}
