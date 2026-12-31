//! What the model hears of the skills before it uses one: every name, and as many words about them
//! as there is room for.
//!
//! **Nothing goes in silence.** All descriptions get shorter before one goes. Those of the skills
//! used last stay whole, the least used lose theirs first, and [`SkillList`] counts what is
//! missing, for the person and for the model.

use std::{
    collections::BTreeMap,
    io,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{
    Config, Extensions, Level, Skill, State,
    files::{self, Unread},
};

/// The public limit for one description and when to use it, together.
const LONGEST: usize = 1_536;
/// Fewer letters than this say nothing about a skill.
const SHORTEST: usize = 60;
/// Names go on beyond their share, but not without an end.
const MOST_FOR_NAMES: usize = 8_000 * BYTES_IN_A_TOKEN;
const BYTES_IN_A_TOKEN: usize = 4;
/// How much of the room the skills used last may take with whole descriptions, in percent.
const FOR_THE_USED: usize = 75;

/// The list for the model.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkillList {
    pub text: String,
    /// All that the model may use.
    pub all: usize,
    /// Those whose description was cut.
    pub shortened: usize,
    /// Those without their description, for want of room.
    pub names_only: usize,
    /// Those that aren't in it at all.
    pub missing: usize,
}

/// How often a skill was used, and when the last time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillUse {
    pub count: u64,
    /// Seconds since 1970.
    pub last: u64,
}

/// By [`key_of`].
pub type SkillUses = BTreeMap<String, SkillUse>;

const FILE: &str = "skill-uses.json";

/// A plugin's skill keeps its uses when the plugin is updated; any other one is its file.
pub fn key_of(skill: &Skill) -> String {
    match &skill.entry.plugin {
        Some(_) => skill.entry.name.clone(),
        None => skill.entry.origin.file.display().to_string(),
    }
}

impl Config {
    /// Empty when nothing was used yet, or when the file can't be read: it only decides an order.
    pub fn skill_uses(&self) -> SkillUses {
        self.read_uses().unwrap_or_default()
    }

    fn read_uses(&self) -> io::Result<SkillUses> {
        match files::read(&self.paths().data.join(FILE), 8 << 20) {
            Ok(content) => Ok(serde_json::from_slice(&content.bytes)?),
            Err(Unread::Missing) => Ok(SkillUses::default()),
            Err(Unread::Unusable(why)) => Err(io::Error::other(why)),
        }
    }

    /// Counts one use of a skill.
    pub fn skill_was_used(&self, skill: &Skill) -> io::Result<()> {
        let file = self.paths().data.join(FILE);
        files::locked(&self.paths().data, &file, || {
            // A broken file is begun again: nothing else depends on it.
            let mut uses = self.skill_uses();
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
            let one = uses.entry(key_of(skill)).or_default();
            *one = SkillUse { count: one.count + 1, last: now };
            files::write(&file, &serde_json::to_vec_pretty(&uses)?)
        })
    }
}

/// One line of the list.
struct Line<'a> {
    name: &'a str,
    about: String,
    used: Option<SkillUse>,
    level: Level,
    /// How many bytes of `about` are in the list.
    room: usize,
    is_named: bool,
}

impl Line<'_> {
    fn name_costs(&self) -> usize {
        self.name.len() + "- \n".len()
    }

    fn words_cost(&self, room: usize) -> usize {
        self.about.len().min(room) + if self.about.is_empty() { 0 } else { ": ".len() }
    }
}

impl Extensions {
    /// Skills the model may start by itself.
    fn offered(&self) -> impl Iterator<Item = &Skill> {
        self.skills.iter().filter(|skill| {
            skill.for_model
                && skill.paths.is_empty()
                && matches!(skill.entry.state, State::On | State::NameOnly)
        })
    }

    pub fn offers_skills(&self) -> bool {
        self.offered().next().is_some()
    }

    /// The list of skills for the model in `tokens`. The same skills, uses and room always give the
    /// same text. Names may take more than that, because without its name a skill is lost.
    pub fn skill_list(&self, tokens: u64, uses: &SkillUses) -> SkillList {
        let mut lines: Vec<Line<'_>> = self
            .offered()
            .map(|skill| Line {
                name: &skill.entry.name,
                about: about(skill),
                used: uses.get(&key_of(skill)).copied(),
                level: skill.entry.origin.level,
                room: 0,
                is_named: true,
            })
            .collect();
        // The one that is needed most comes first: used last, then what is closest to the work.
        lines.sort_by(|one, other| {
            let last = |line: &Line<'_>| line.used.map(|used| (used.last, used.count));
            last(other).cmp(&last(one)).then(other.level.cmp(&one.level)).then(one.name.cmp(other.name))
        });
        let mut names = 0;
        for line in &mut lines {
            names += line.name_costs();
            line.is_named = names <= MOST_FOR_NAMES;
        }
        let all = usize::try_from(tokens).unwrap_or(usize::MAX).saturating_mul(BYTES_IN_A_TOKEN);
        share(&mut lines, all.saturating_sub(names));
        lines.sort_by_key(|line| line.name);
        write(&lines)
    }
}

/// What a skill says about itself, on one line. One that is on by its name only says nothing.
fn about(skill: &Skill) -> String {
    if skill.entry.state == State::NameOnly {
        return String::new();
    }
    let when = skill.when_to_use.as_deref().unwrap_or_default();
    let all = format!("{} {when}", skill.entry.description);
    let all = all.split_whitespace().collect::<Vec<_>>().join(" ");
    cut(&all, LONGEST).to_owned()
}

/// The first `letters` letters.
fn cut(text: &str, letters: usize) -> &str {
    text.char_indices().nth(letters).map_or(text, |(end, _)| &text[..end])
}

/// Gives the room to the descriptions of `lines`, the most needed first.
fn share(lines: &mut [Line<'_>], room: usize) {
    let mut left = room;
    let for_used = room / 100 * FOR_THE_USED;
    for line in lines.iter_mut().take_while(|line| line.used.is_some()) {
        let whole = line.words_cost(usize::MAX);
        if room - left + whole > for_used {
            break;
        }
        left -= whole;
        line.room = usize::MAX;
    }
    let mut rest: Vec<&mut Line<'_>> =
        lines.iter_mut().filter(|line| line.is_named && line.room == 0 && !line.about.is_empty()).collect();
    // As many of them as can have a description that still says something.
    let fits = |count: usize, each: usize| {
        rest[..count].iter().map(|line| line.words_cost(each)).sum::<usize>() <= left
    };
    let most = |count: usize, low: usize, high: usize, fits: &dyn Fn(usize) -> bool| {
        let (mut low, mut high) = (low, high.min(count));
        while low < high {
            let middle = (low + high).div_ceil(2);
            if fits(middle) { low = middle } else { high = middle - 1 }
        }
        low
    };
    let count = most(rest.len(), 0, rest.len(), &|count| fits(count, SHORTEST));
    // What short ones don't need goes to the long ones.
    let longest = LONGEST * 4;
    let each = most(longest, SHORTEST, longest, &|each| fits(count, each));
    rest.iter_mut().take(count).for_each(|line| line.room = each);
}

fn write(lines: &[Line<'_>]) -> SkillList {
    let mut list = SkillList { all: lines.len(), ..SkillList::default() };
    for line in lines {
        if !line.is_named {
            list.missing += 1;
            continue;
        }
        list.text.push_str("- ");
        list.text.push_str(line.name);
        if line.about.len() <= line.room {
            if !line.about.is_empty() {
                list.text.push_str(&format!(": {}", line.about));
            }
        } else if line.room == 0 {
            list.names_only += 1;
        } else {
            list.shortened += 1;
            list.text.push_str(&format!(": {}", shortened(&line.about, line.room)));
        }
        list.text.push('\n');
    }
    if list.missing > 0 {
        list.text.push_str(&format!("And {} more that had no room.\n", list.missing));
    }
    list
}

/// The words that fit into so many bytes, and a sign that there are more.
fn shortened(text: &str, room: usize) -> String {
    const MORE: &str = "…";
    let most = room.saturating_sub(MORE.len());
    let end = (0..=most).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0);
    // Not in the middle of a word, unless the text has none.
    let whole = text[..end].rfind(' ').filter(|at| at * 2 > end).unwrap_or(end);
    format!("{}{MORE}", text[..whole].trim_end())
}

impl Extensions {
    /// The skills whose name or description fits these words best, the best first.
    pub fn search_skills(&self, words: &str, most: usize) -> Vec<(&str, String)> {
        let split = |text: &str| -> Vec<String> {
            let words = text.split(|letter: char| !letter.is_alphanumeric()).filter(|word| !word.is_empty());
            words.map(str::to_lowercase).collect()
        };
        let wanted = split(words);
        let points = |skill: &Skill| -> usize {
            let (name, about) = (split(&skill.entry.name), split(&about(skill)));
            let fits = |there: &[String], word: &String| {
                let near = |known: &String| {
                    known == word
                        || word.len() > 3
                            && (known.starts_with(word.as_str())
                                || word.starts_with(known.as_str()) && known.len() > 3)
                };
                there.iter().any(near)
            };
            wanted
                .iter()
                .map(|word| 3 * usize::from(fits(&name, word)) + usize::from(fits(&about, word)))
                .sum()
        };
        let mut found: Vec<(usize, &Skill)> =
            self.offered().map(|skill| (points(skill), skill)).filter(|(points, _)| *points > 0).collect();
        found.sort_by(|one, other| other.0.cmp(&one.0).then(one.1.entry.name.cmp(&other.1.entry.name)));
        found.truncate(most);
        found.into_iter().map(|(_, skill)| (skill.entry.name.as_str(), about(skill))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Entry, Origin};

    fn skills(count: usize, letters: impl Fn(usize) -> usize) -> Extensions {
        let skill = |number: usize| Skill {
            entry: Entry {
                name: format!("s{number:04}"),
                description: "word ".repeat(letters(number) / 5).trim_end().to_owned(),
                origin: Origin { file: format!("/{number}").into(), ..Origin::default() },
                ..Entry::default()
            },
            for_model: true,
            ..Skill::default()
        };
        Extensions { skills: (0..count).map(skill).collect(), ..Extensions::default() }
    }

    fn used(found: &Extensions, name: &str, last: u64) -> (String, SkillUse) {
        let skill = found.skills.iter().find(|skill| skill.entry.name == name).unwrap();
        (key_of(skill), SkillUse { count: 1, last })
    }

    /// AGENT-368: every name is there, all are shortened before one goes, and short ones leave their
    /// room to the long ones.
    #[test]
    fn all_get_shorter_before_one_goes() {
        let found = skills(100, |number| if number < 50 { 100 } else { 1_000 });
        let whole = found.skill_list(100_000, &SkillUses::default());
        assert_eq!((whole.all, whole.shortened, whole.names_only, whole.missing), (100, 0, 0, 0));
        let list = found.skill_list(4_000, &SkillUses::default());
        assert_eq!((list.shortened, list.names_only, list.missing), (50, 0, 0));
        assert!(list.text.len() <= 16_000 && list.text.len() > 15_000, "{}", list.text.len());
        let longest = list.text.lines().map(str::len).max().unwrap();
        assert!(longest > 180, "the long ones got what the short ones left: {longest}");
        assert_eq!(list, found.skill_list(4_000, &SkillUses::default()), "the same each time");
    }

    /// 300 skills in a window of 200,000 tokens, and 1,000 of them.
    #[test]
    fn many_keep_words_and_all_keep_their_names() {
        for (count, tokens, with_words) in [(300, 4_000, 120), (1_000, 4_000, 60), (3_000, 8_000, 0)] {
            let list = skills(count, |_| 400).skill_list(tokens, &SkillUses::default());
            let told = list.text.lines().filter(|line| line.contains(": ")).count();
            assert!(told >= with_words, "{told} of {count}");
            assert_eq!(told + list.names_only + list.missing, count);
            assert_eq!(list.missing, 0);
        }
        let list = skills(5_000, |_| 400).skill_list(8_000, &SkillUses::default());
        assert!(list.missing > 0 && list.text.len() < 33_000, "{} and {}", list.missing, list.text.len());
        assert!(list.text.ends_with(&format!("And {} more that had no room.\n", list.missing)));
    }

    #[test]
    fn what_was_used_last_keeps_its_words() {
        let found = skills(400, |_| 600);
        let uses: SkillUses = [used(&found, "s0399", 9), used(&found, "s0200", 5)].into();
        let list = found.skill_list(2_000, &uses);
        let line = |name: &str| list.text.lines().find(|line| line[2..].starts_with(name)).unwrap().len();
        assert!(line("s0399") > 600 && line("s0200") > 600);
        assert_eq!(line("s0398"), "- s0398".len());
        assert!(list.names_only > 0);
    }

    #[test]
    fn a_word_is_not_cut_in_two_and_no_letter_is() {
        assert_eq!(shortened("one two three", 10), "one two…");
        assert_eq!(shortened("한국어로 된 설명입니다", 12), "한국어…");
        for room in 0..40 {
            assert!(shortened("é한 글 ñandú 設定を変更する", room).len() <= room.max("…".len()));
        }
    }
}
