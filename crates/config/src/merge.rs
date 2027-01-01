//! Puts the levels together, and reads the settings of other tools.

use crate::{
    jsonc::{Kind, Member, Node},
    shape::{Field, Merge, Shape},
};

/// Lays a stronger file over what the weaker ones said.
pub(crate) fn merge(below: &mut Node, above: &Node, fields: &'static [Field]) {
    for member in above.members() {
        let Some(field) = fields.iter().find(|field| field.key == member.key) else { continue };
        let Kind::Object(members) = &mut below.kind else { return };
        match members.iter_mut().find(|there| there.key == member.key) {
            Some(there) => merge_field(&mut there.value, &member.value, field.merge, &field.shape),
            None => members.push(member.clone()),
        }
    }
}

fn merge_field(below: &mut Node, above: &Node, how: Merge, shape: &'static Shape) {
    let wins = match how {
        Merge::Replace => true,
        Merge::TrueWins => above.kind == Kind::Bool(true),
        Merge::Smallest => number(above) <= number(below),
        Merge::Join => match (&mut below.kind, &above.kind, shape) {
            (Kind::List(items), Kind::List(more), _) => {
                for item in more {
                    // A company that repeats a person's rule makes it the company's rule.
                    items.retain(|there| there.to_value() != item.to_value());
                    items.push(item.clone());
                }
                false
            }
            (Kind::Object(_), Kind::Object(_), Shape::Object(fields)) => {
                merge(below, above, fields);
                false
            }
            (Kind::Object(members), Kind::Object(more), Shape::Map(item) | Shape::Names(item)) => {
                for member in more {
                    match members.iter_mut().find(|there| there.key == member.key) {
                        Some(there) => {
                            let lists = matches!(item, Shape::List(_));
                            let how = if lists { Merge::Join } else { Merge::Replace };
                            merge_field(&mut there.value, &member.value, how, item);
                        }
                        None => members.push(member.clone()),
                    }
                }
                false
            }
            _ => true,
        },
    };
    if wins {
        *below = above.clone();
    }
}

fn number(node: &Node) -> f64 {
    match &node.kind {
        Kind::Number(number) => number.as_f64().unwrap_or(f64::INFINITY),
        _ => f64::INFINITY,
    }
}

/// What we take from `.claude/settings.json`, and where it goes. The model is left out: its
/// names mean something only to the other tool. So is the sandbox switch, which is off there
/// by default and on here.
const CLAUDE: &[(&str, &str)] = &[
    ("permissions.allow", "permissions.allow"),
    ("permissions.ask", "permissions.ask"),
    ("permissions.deny", "permissions.deny"),
    ("permissions.additionalDirectories", "permissions.additionalDirectories"),
    ("permissions.defaultMode", "permissions.defaultMode"),
    ("hooks", "hooks"),
    ("disableAllHooks", "disableAllHooks"),
    ("env", "env"),
    ("language", "language"),
    ("outputStyle", "outputStyle"),
    ("promptSuggestionEnabled", "promptSuggestions"),
    ("spinnerTipsEnabled", "tips.enabled"),
    ("spinnerTipsOverride.label", "tips.label"),
    ("spinnerTipsOverride.tipsFile", "tips.file"),
    ("spinnerTipsOverride.excludeDefault", "tips.onlyOwn"),
    ("statusLine.command", "statusLine.command"),
    ("statusLine.padding", "statusLine.padding"),
    ("statusLine.refreshInterval", "statusLine.refreshSeconds"),
    ("attribution.commit", "attribution.commit"),
    ("attribution.pr", "attribution.pullRequest"),
    ("includeGitInstructions", "gitInstructions"),
    ("claudeMdExcludes", "instructions.exclude"),
    ("autoMemoryEnabled", "memory.enabled"),
    ("enabledPlugins", "enabled.plugins"),
    ("skillOverrides", "enabled.skills"),
    ("extraKnownMarketplaces", "marketplaces"),
    ("companyAnnouncements", "announcements"),
    ("worktree.symlinkDirectories", "worktree.link"),
    ("worktree.sparsePaths", "worktree.only"),
    ("sandbox.excludedCommands", "sandbox.excludedCommands"),
    ("sandbox.filesystem.allowWrite", "sandbox.writable"),
    ("sandbox.filesystem.denyWrite", "sandbox.readOnly"),
    ("sandbox.filesystem.denyRead", "sandbox.unreadable"),
    ("sandbox.filesystem.allowRead", "sandbox.readable"),
    ("sandbox.network.allowedDomains", "sandbox.network.allowedDomains"),
    ("sandbox.network.deniedDomains", "sandbox.network.deniedDomains"),
    ("sandbox.network.allowLocalBinding", "sandbox.network.local"),
    ("sandbox.network.allowUnixSockets", "sandbox.network.unixSockets"),
];

/// Rewrites the other tool's settings into ours, lines included.
pub(crate) fn from_claude(node: Node, fields: &'static [Field]) -> Node {
    let mut out = Node { kind: Kind::Object(Vec::new()), ..node.clone() };
    for (from, to) in CLAUDE {
        let path: Vec<&str> = from.split('.').collect();
        if let Some(value) = node.at(&path) {
            put(&mut out, to, value.clone());
        }
    }
    if let Some(Node { kind: Kind::Text(text), .. }) =
        node.at(&["permissions", "disableBypassPermissionsMode"])
        && text == "disable"
    {
        put(&mut out, "permissions.disableBypass", Node { kind: Kind::Bool(true), ..node.clone() });
    }
    if let Some(list @ Node { kind: Kind::List(tips), .. }) = node.at(&["spinnerTipsOverride", "tips"]) {
        // From a project only plain texts count, and `tips.own` is never read from one. So they stand in both.
        let is_text = |tip: &&Node| matches!(tip.kind, Kind::Text(_));
        let texts: Vec<Node> = tips.iter().filter(is_text).cloned().collect();
        let own = tips.iter().map(|tip| match &tip.kind {
            Kind::Text(_) => {
                let text =
                    Member { key: "text".into(), start: tip.start, line: tip.line, value: tip.clone() };
                Node { kind: Kind::Object(vec![text]), ..tip.clone() }
            }
            _ => tip.clone(),
        });
        put(&mut out, "tips.own", Node { kind: Kind::List(own.collect()), ..list.clone() });
        put(&mut out, "tips.ofProject", Node { kind: Kind::List(texts), ..list.clone() });
    }
    if let Some(Node { kind: Kind::List(names), .. }) = node.get("disabledMcpjsonServers") {
        for name in names {
            if let Kind::Text(text) = &name.kind {
                let off = Node { kind: Kind::Bool(false), ..name.clone() };
                let servers = Node {
                    kind: Kind::Object(vec![Member {
                        key: text.clone(),
                        start: 0,
                        line: name.line,
                        value: off,
                    }]),
                    ..name.clone()
                };
                match find(&mut out, "enabled.mcpServers") {
                    Some(there) => merge_field(there, &servers, Merge::Join, &Shape::Map(&Shape::Any)),
                    None => put(&mut out, "enabled.mcpServers", servers),
                }
            }
        }
    }
    // What we don't know stays, so that a misspelled refusal is still noticed.
    let unknown = |member: &&Member, known: &[Field]| {
        !known.iter().any(|field| field.key == member.key)
            && !CLAUDE.iter().any(|(from, _)| from.split('.').next() == Some(&member.key))
    };
    if let Kind::Object(members) = &mut out.kind {
        members.extend(node.members().iter().filter(|member| unknown(member, fields)).cloned());
    }
    let inner = node.get("permissions").map(Node::members).unwrap_or_default();
    for member in inner
        .iter()
        .filter(|member| !CLAUDE.iter().any(|(from, _)| *from == format!("permissions.{}", member.key)))
    {
        put(&mut out, &format!("permissions.{}", member.key), member.value.clone());
    }
    out
}

fn find<'n>(node: &'n mut Node, path: &str) -> Option<&'n mut Node> {
    path.split('.').try_fold(node, |node, key| match &mut node.kind {
        Kind::Object(members) => {
            members.iter_mut().find(|member| member.key == key).map(|member| &mut member.value)
        }
        _ => None,
    })
}

pub(crate) fn put(root: &mut Node, path: &str, value: Node) {
    let (line, source) = (value.line, value.source);
    let mut node = root;
    let mut value = Some(value);
    let keys: Vec<&str> = path.split('.').collect();
    for (depth, key) in keys.iter().enumerate() {
        let Kind::Object(members) = &mut node.kind else { return };
        let index = members.iter().position(|member| member.key == *key).unwrap_or_else(|| {
            let empty = Node { kind: Kind::Object(Vec::new()), start: 0, end: 0, line, source };
            members.push(Member { key: (*key).into(), start: 0, line, value: empty });
            members.len() - 1
        });
        node = &mut members[index].value;
        if depth + 1 == keys.len()
            && let Some(value) = value.take()
        {
            *node = value;
        }
    }
}

/// Takes a value out, for settings that must not count.
pub(crate) fn take(root: &mut Node, path: &str) {
    let (above, key) = path.rsplit_once('.').unwrap_or(("", path));
    let node = if above.is_empty() { Some(root) } else { find(root, above) };
    if let Some(Node { kind: Kind::Object(members), .. }) = node {
        members.retain(|member| member.key != key);
    }
}

/// Sets a value whatever the files say.
pub(crate) fn force(root: &mut Node, path: &str, kind: Kind) {
    put(root, path, Node::new(kind));
}
