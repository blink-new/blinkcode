//! Pages over the conversation: opening them, their keys, and what stands on each.

use blinkcode_protocol::report::ContextReport;

use super::{draw::HIGH, *};
use crate::{
    areas::Hit,
    choices,
    commands::{self, Asked},
    find::Find,
    look::{
        context,
        frame::{choose, put_row},
        signs::GAP,
        usage as usage_look,
    },
    menu::Item,
    page::{About, Did, Page, Sheet},
    quiet::Quiet,
    rules_page::Step,
    server_page::{Enter, Row, ServerPage},
    servers::{self, MoreServers, ServerState},
    settings::{Change, Configured, Kept, Settings},
    transcript::Direction,
    usage::{News, Status},
};

/// The title of the page behind `?`.
pub(super) const KEYS: &str = "Keys";

/// A choice that waits until the engine has taken it over.
#[derive(Default)]
pub(super) struct ToKeep {
    /// Its whole name, or as it was typed when it isn't on the list.
    model: Option<String>,
    is_taken_over: bool,
    effort: Option<Effort>,
    mode: Option<PermissionMode>,
}

/// Whether the engine means the model that was chosen. Without a list that is told by the name as it was typed:
/// `kimi`, or a whole one. The provider the session began with isn't in the engine's name.
fn is_meant(chosen: &str, model: &str) -> bool {
    let chosen = chosen.strip_prefix("blink:").unwrap_or(chosen);
    let ends = |whole: &str, name: &str| whole.strip_suffix(name).is_some_and(|front| front.ends_with(':'));
    let is_short = !chosen.contains(['/', ':']);
    chosen == model
        || ends(chosen, model)
        || ends(model, chosen)
        || is_short && model.to_lowercase().contains(&chosen.to_lowercase())
}

impl App {
    // ---- For whoever brings a page ----

    /// Show it in the place of the conversation. One about the same thing takes the place of the one before, and
    /// stays where somebody has scrolled to.
    pub(super) fn open_page(&mut self, mut page: Page) {
        if let Some(before) = self.page.take().filter(|before| before.title == page.title) {
            (page.scroll, page.selected) = (before.scroll, before.selected);
        }
        self.close_list();
        self.agent_list = None;
        self.page = Some(page);
    }

    /// A page of words, in Markdown.
    pub fn open_words(&mut self, title: &str, markdown: &str) {
        self.open_page(Page::words(title, markdown));
    }

    /// `/usage`. What this session knows is there at once, and the rest is asked for.
    pub(super) fn show_usage(&mut self) {
        self.open_page(Page::new("Usage", About::Usage(Box::default())));
        self.effects.push(Effect::Usage { days: true });
    }

    /// Something new for that page, when it is still open.
    pub fn learn_usage(&mut self, mut news: News) {
        if let News::Week(Some(week)) = &mut news {
            week.models.iter_mut().for_each(|(model, _)| *model = self.model_title(model));
        }
        match self.page.as_mut().map(|page| &mut page.about) {
            Some(About::Usage(usage)) => usage.learn(news),
            Some(About::Status(status)) => {
                if let News::Account(Some(account)) = news {
                    status.workspace = account.workspace;
                }
            }
            _ => {}
        }
    }

    pub(super) fn open_status(&mut self) {
        self.open_page(Page::new("This session", About::Status(Status::default())));
        self.effects.extend([Effect::Status, Effect::Usage { days: false }]);
    }

    pub(super) fn open_doctor(&mut self) {
        self.open_page(Page::new("What doesn't work", About::Doctor(None)));
        self.effects.push(Effect::Status);
    }

    /// What only the outside knows about the session.
    pub fn show_status(&mut self, more: Vec<(String, String)>) {
        match self.page.as_mut().map(|page| &mut page.about) {
            Some(About::Status(status)) => status.more = Some(more),
            Some(About::Doctor(notes)) => *notes = Some(usage_look::notes_among(more)),
            _ => {}
        }
    }

    fn status_rows(&self, status: &Status, width: usize) -> Vec<Line> {
        let mut model = self.model_title(&self.model);
        if let Some(effort) = self.effort {
            model.push_str(&format!(", {}", foot::effort_name(effort)));
        }
        // What requests call it, too: that is the name to write into a file.
        model.push_str(&format!(" · {}", self.model));
        let folder = &self.options.folder;
        let folder = match &self.options.branch {
            Some(branch) => format!("{folder} on {branch}"),
            None => folder.clone(),
        };
        let sandbox = self.sandbox.as_ref().map(|sandbox| sandbox.in_words(self.mode)).unwrap_or_default();
        let own = [
            ("Model", &*model),
            ("Folder", &folder),
            ("Mode", foot::mode_name(self.mode)),
            ("Sandbox", &sandbox),
        ];
        usage_look::status(status, &own, &servers::counted(&self.servers), &self.meter, width)
    }

    /// The agent has to look what fills the conversation, and until then the bar is there.
    pub(super) fn open_context(&mut self) {
        self.open_page(Page::new("Context", About::Context(Box::default())));
        self.commands.push(Command::Context);
    }

    /// It has looked. Whoever has gone on meanwhile isn't interrupted.
    pub(super) fn knows_context(&mut self, report: ContextReport) {
        if self.meter.context == 0 {
            // The last line of the screen says the same as the page.
            (self.meter.context, self.meter.window) = (report.used, report.window);
        }
        let Some(About::Context(context)) = self.page.as_mut().map(|page| &mut page.about) else { return };
        let starting = |report: &ContextReport| report.starting.clone();
        let waited_for = context.report.as_ref().map(starting).unwrap_or_default();
        let is_news = report.starting != waited_for;
        context.report = Some(report);
        // One of them can have started on the way of this report. The same names twice are no reason to ask on.
        if is_news {
            self.look_again_at_context();
        }
    }

    /// A server has started that the open page still waits for, so the agent looks again.
    fn look_again_at_context(&mut self) {
        let Some(About::Context(context)) = self.page.as_ref().map(|page| &page.about) else { return };
        let Some(report) = &context.report else { return };
        let still = |name: &String| {
            let is_it = |server: &&Server| server.name == *name;
            self.servers.iter().find(is_it).is_some_and(|server| server.state == ServerState::Starting)
        };
        if !report.starting.iter().all(still) {
            self.commands.push(Command::Context);
        }
    }

    /// What stands on it now, in a window with room for so many columns.
    fn sheet(&self, about: &mut About, marked: usize, width: usize) -> Sheet {
        match about {
            About::Words(document) => {
                document.height(width);
                Sheet { rows: document.drawn().cloned().collect(), ..Sheet::default() }
            }
            About::Changes(changes) => {
                let keys = changes.keys().map(|(letter, does, _)| (letter, does)).collect();
                let mut sheet = Sheet { enter: changes.enter(marked), keys, ..Sheet::default() };
                if changes.files.is_empty() {
                    text::wrap(
                        &Line::new(&changes.says, SOFT),
                        width,
                        &Line::default(),
                        &Line::default(),
                        &mut sheet.rows,
                    );
                }
                for file in &mut changes.files {
                    if sheet.rows.last().is_some_and(|line| !line.is_empty()) && file.open == Some(true) {
                        sheet.rows.push(Line::default());
                    }
                    sheet.choices.push(sheet.rows.len());
                    file.rows(width, false, &mut sheet.rows);
                    if file.open == Some(true) {
                        sheet.rows.push(Line::default());
                    }
                }
                sheet
            }
            About::Servers(page) => page.sheet(&self.servers, marked, width),
            About::Goal => self.goals.page(self.now, width),
            About::Planned { only_loops, open } => {
                let mut sheet = Sheet::default();
                for schedule in self.goals.plans(*only_loops) {
                    sheet.choices.push(sheet.rows.len());
                    let is_open = open.as_ref() == Some(&schedule.id);
                    if goals::plan_rows(schedule, self.now, width, is_open, &mut sheet.rows) {
                        sheet.enter = "show all";
                    }
                    sheet.rows.push(Line::default());
                }
                if sheet.choices.is_empty() {
                    sheet.rows.push(Line::new("Nothing scheduled", SOFT));
                } else {
                    sheet.keys.push(('x', "remove"));
                }
                sheet
            }
            About::Usage(usage) => {
                let has_page = usage.known_account().is_some_and(|account| account.page.is_some());
                let details = if usage.has_details { "overview" } else { "details" };
                let mut keys = vec![('d', details)];
                keys.extend(has_page.then_some(('a', "add money")));
                Sheet {
                    rows: usage_look::rows(usage, &self.meter, width),
                    aside: usage_look::payer(usage),
                    keys,
                    ..Sheet::default()
                }
            }
            About::Settings(settings) => self.settings_sheet(settings, width),
            About::Status(status) => Sheet {
                rows: self.status_rows(status, width),
                aside: format!("Blink Code {}", env!("CARGO_PKG_VERSION")),
                ..Sheet::default()
            },
            About::Doctor(notes) => Sheet {
                rows: usage_look::doctor(notes.as_deref(), &servers::troubles(&self.servers), width),
                ..Sheet::default()
            },
            About::Context(context) => Sheet {
                rows: {
                    // Names from the person's home begin with `~`, and the session knows the whole path.
                    let folders = [&*self.options.folder, &*self.folder];
                    context::rows(context, &self.meter, folders, self.turn.is_some(), width)
                },
                aside: self.model_name(),
                keys: match &context.report {
                    Some(_) if context.has_details => vec![('d', "overview")],
                    Some(_) => vec![('d', "every part")],
                    None => Vec::new(),
                },
                ..Sheet::default()
            },
            About::Keys => key_page::sheet(&self.shortcuts, self.has_alt, width),
            About::Calls => self.calls_sheet(),
            About::Call(call) => self.call_sheet(call, width),
            About::Skills(filter) => self.skills_sheet(filter, width),
            About::Rules(rules) => self.rules_sheet(rules, marked, width),
            About::Agents(agents) => {
                let of_session = (self.agents.count(), &self.models[..]);
                agents.sheet(of_session, self.said_on_page(), marked, width)
            }
        }
    }

    /// The names of what an open page lists, in its order. Empty when none is open.
    pub(super) fn listed_plans(&self) -> Vec<String> {
        match self.page.as_ref().map(|page| &page.about) {
            Some(About::Planned { only_loops, .. }) => {
                self.goals.plans(*only_loops).iter().map(|schedule| schedule.id.clone()).collect()
            }
            _ => Vec::new(),
        }
    }

    /// One comes or goes by itself while somebody reads the list. The mark stays with its plan, and what stands
    /// under it now has to be read again before a key takes it away.
    pub(super) fn follow_plans(&mut self, before: &[String]) {
        let now = self.listed_plans();
        if let Some(page) = self.page.as_mut().filter(|_| now != before) {
            page.quiet.begin_again(self.now);
            let marked = before.get(page.selected);
            if let Some(at) = marked.and_then(|marked| now.iter().position(|id| id == marked)) {
                page.selected = at;
            }
        }
    }

    /// Somebody chose something on it, or pressed one of its keys.
    fn page_does(&mut self, did: Did) {
        if self.call_on_page().is_some() {
            return self.call_does(did);
        }
        let Some(page) = &mut self.page else { return };
        // What was chosen stays in sight, however high it is afterwards.
        page.was_scrolled &= !matches!(did, Did::Choice(_));
        match (&mut page.about, did) {
            (About::Calls, Did::Choice(at)) => {
                if let Some(item) = self.listed_call(at) {
                    self.open_call(item, Find::default());
                }
            }
            (About::Changes(changes), Did::Choice(at)) => {
                if !changes.enter(at).is_empty()
                    && let Some(file) = changes.files.get_mut(at)
                {
                    file.open = Some(file.open != Some(true));
                }
            }
            (About::Changes(changes), Did::Key(letter, _)) => {
                let since = changes.keys().find(|(key, ..)| *key == letter).map(|(.., since)| since);
                if let Some(since) = since {
                    self.changes_asked = Some(since.clone());
                    self.look_at_changes(since);
                }
            }
            (About::Servers(servers), Did::Key(' ', at)) => servers.tick(at, &self.servers),
            (About::Servers(servers), Did::Key('a', at)) => {
                page.selected = servers.tick_all(at, &self.servers)
            }
            (About::Servers(servers), Did::Choice(at)) => match servers.enter(at, &self.servers) {
                Enter::Open(name) => {
                    self.open_server(&name);
                }
                Enter::Tick => servers.tick(at, &self.servers),
                Enter::Add(which) => {
                    servers.is_adding();
                    self.effects.push(Effect::AddServers(which));
                }
                Enter::Nothing => {}
            },
            (About::Planned { only_loops, open }, Did::Choice(at)) => {
                let marked = self.goals.plans(*only_loops).get(at).map(|schedule| schedule.id.clone());
                *open = marked.filter(|marked| open.as_ref() != Some(marked));
            }
            (About::Planned { .. }, Did::Key('x', at)) => {
                let marked = self.listed_plans().into_iter().nth(at);
                self.commands.extend(marked.map(|id| Command::Schedule { words: format!("stop {id}") }));
            }
            (About::Usage(usage), Did::Key('d', _)) => {
                usage.has_details = !usage.has_details;
                page.scroll = 0;
            }
            (About::Usage(usage), Did::Key('a', _)) => {
                let page = usage.known_account().and_then(|account| account.page.clone());
                usage.has_address = page.is_some();
                self.effects.extend(page.map(Effect::Open));
            }
            (About::Skills(_), Did::Choice(at)) => self.take_skill(at),
            (About::Rules(rules), Did::Choice(at)) if rules.adding.is_some() => {
                self.effects.extend(rules.choose(at).map(Effect::ChangeRules));
                page.begin();
                page.quiet = Quiet::default();
            }
            (About::Agents(_), Did::Choice(at)) => self.agents_enter(at),
            (About::Settings(settings), Did::Choice(at)) => {
                let settings = settings.clone();
                self.change_setting(at, &settings);
            }
            (About::Context(context), Did::Key('d', _)) => {
                context.has_details = !context.has_details;
                page.scroll = 0;
            }
            (About::Goal, Did::Key(key, _)) => {
                let words = if key == 's' { "stop" } else { "go on" };
                self.commands.push(Command::Goal { words: words.to_owned() });
            }
            (
                About::Words(_)
                | About::Servers(_)
                | About::Changes(_)
                | About::Goal
                | About::Planned { .. }
                | About::Usage(_)
                | About::Status(_)
                | About::Doctor(_)
                | About::Skills(_)
                | About::Rules(_)
                | About::Agents(_)
                | About::Settings(_)
                | About::Calls
                | About::Keys
                | About::Context(_)
                | About::Call(_),
                _,
            ) => {}
        }
    }

    /// Names, each with what there is to say about it.
    pub(super) fn open_rows(&mut self, title: &str, rows: &[(String, String)]) {
        let mut page = String::from("| | |\n|---|---|\n");
        for (name, what) in rows {
            let [name, what] = [name, what].map(|text| crate::pages::cell(text));
            page.push_str(&format!("| {name} | {what} |\n"));
        }
        self.open_words(title, &page);
    }

    // ---- The servers ----

    /// At once, with those that are here. What other tools have comes when their files were read.
    pub(super) fn open_servers(&mut self) {
        self.open_page(Page::new("Servers", About::Servers(ServerPage::default())));
        self.effects.push(Effect::MoreServers);
    }

    /// One of them, over the page, which is there again afterwards.
    pub(super) fn open_server(&mut self, name: &str) -> bool {
        let Some(server) = self.servers.iter().find(|server| server.name == name).cloned() else {
            return false;
        };
        let page = self.page.take();
        self.open(What::Server(Box::new(server), 0));
        self.page = page;
        true
    }

    /// What the page of the servers is about changes, and the mark stays on the same one. When that one is
    /// gone, what the mark stands on has to be read before a key does something to it.
    pub(super) fn change_servers(&mut self, change: impl FnOnce(&mut Self)) {
        let row = |app: &Self| {
            let page = app.page.as_ref()?;
            let About::Servers(servers) = &page.about else { return None };
            Some((servers.rows(&app.servers), page.selected))
        };
        let before = row(self).and_then(|(rows, at)| rows.into_iter().nth(at));
        change(self);
        self.look_again_at_context();
        let Some((rows, _)) = row(self) else { return };
        let Some(page) = &mut self.page else { return };
        match before.and_then(|before| rows.iter().position(|row| *row == before)) {
            Some(at) => page.selected = at,
            None => page.quiet = Quiet::default(),
        }
    }

    /// The servers of other tools, read just now.
    pub fn set_more_servers(&mut self, more: MoreServers) {
        self.change_servers(|app| {
            if let Some(Page { about: About::Servers(servers), .. }) = &mut app.page {
                servers.set_more(more);
            }
        });
        // The marked one was added and is another row now. One begins to read at the first.
        if let Some(page) = &mut self.page
            && let About::Servers(servers) = &mut page.about
            && servers.take_added()
        {
            (page.selected, page.quiet) = (0, Quiet::default());
        }
    }

    /// What came of an order about servers, in all its words where there is room for them.
    pub fn servers_said(&mut self, said: Result<String, String>) {
        match &mut self.page {
            Some(Page { about: About::Servers(servers), scroll, selected, quiet, .. }) => {
                if servers.has_said(said) {
                    // The rows it stood among are gone.
                    (*selected, *quiet) = (0, Quiet::default());
                }
                *scroll = 0;
                self.effects.push(Effect::MoreServers);
            }
            _ => self.say(&said.unwrap_or_else(|why| why)),
        }
    }

    /// `/config`
    pub(super) fn open_settings(&mut self) {
        self.open_page(Page::new("Settings", About::Settings(Settings::default())));
        self.effects.push(Effect::Settings);
    }

    /// They were read from the files.
    pub fn show_settings(&mut self, kept: Kept) {
        if let Some(About::Settings(settings)) = self.page.as_mut().map(|page| &mut page.about) {
            settings.kept = Some(kept);
        }
    }

    /// A setting was written, or not. The page shows what holds now.
    pub fn configured(&mut self, result: Result<Configured, String>) {
        match result {
            Ok(Configured { page: Some((title, rows)), .. }) => return self.open_rows(&title, &rows),
            Ok(Configured { said, look, engine, .. }) => {
                look.into_iter().for_each(|look| self.set_look(look));
                self.commands.extend(engine);
                self.say(&said);
            }
            Err(why) => self.say(&why),
        }
        self.read_settings_again();
    }

    /// Something was written, and the page shows what holds now.
    pub(super) fn read_settings_again(&mut self) {
        if self.page.as_ref().is_some_and(|page| matches!(page.about, About::Settings(_))) {
            self.effects.push(Effect::Settings);
        }
    }

    /// Those with a list of their own: the name, the value now, and the command that opens the list.
    fn with_lists(&self) -> [(&'static str, String, &'static str); 5] {
        let view = View::ALL.iter().find(|(_, view)| *view == self.look.view).map_or("", |(name, _)| name);
        let theme = if self.look.theme.is_empty() { "auto" } else { &self.look.theme };
        let effort = self.effort.map_or(OWN_LEVEL, foot::effort_name);
        [
            ("Model", self.model_title(&self.model), "/model "),
            ("Thinking", effort.to_owned(), "/effort "),
            ("Mode", foot::mode_name(self.mode).to_owned(), "/mode "),
            ("Theme", theme.to_owned(), "/theme "),
            ("View", view.to_owned(), "/view "),
        ]
    }

    fn settings_sheet(&self, settings: &Settings, width: usize) -> Sheet {
        let lists = self.with_lists();
        let kept = settings.kept.clone().unwrap_or_default();
        let lists = lists.iter().map(|(name, value, _)| (*name, value));
        let all = lists.chain(kept.switches.iter().map(|switch| (switch.name, &switch.value)));
        let mut rows: Vec<Line> = all
            .map(|(name, value)| {
                let mut line = Line::new(&format!("{name:<16}"), SOFT);
                line.push(&text::shorten(&text::exact(value), width.saturating_sub(16)), TEXT);
                line
            })
            .collect();
        let choices = (0..rows.len()).collect();
        if !kept.file.is_empty() {
            rows.push(Line::default());
            let rest = format!("Edit {} or use /config key=value for other settings", kept.file);
            text::wrap(&Line::new(&rest, SOFT), width, &Line::default(), &Line::default(), &mut rows);
        }
        Sheet { rows, choices, enter: "change", ..Sheet::default() }
    }

    /// The marked setting: its list opens, or its next value is written.
    fn change_setting(&mut self, at: usize, settings: &Settings) {
        let lists = self.with_lists();
        if let Some((.., command)) = lists.get(at) {
            return self.open_settings_list(command);
        }
        let switches = settings.kept.iter().flat_map(|kept| &kept.switches);
        match switches.clone().nth(at - lists.len()).map(|switch| (switch.key, switch.change)) {
            Some((key, Change::To(next))) => self.effects.push(Effect::Configure(format!("{key}={next}"))),
            Some((_, Change::Type(command))) => self.open_settings_list(command),
            None => {}
        }
    }

    /// The page waits behind the list, as it is.
    fn open_settings_list(&mut self, command: &str) {
        let page = self.page.take();
        self.type_command(command);
        self.from_settings = page;
    }

    /// Nothing was chosen, so nothing stays behind.
    pub(super) fn leave_settings_list(&mut self) {
        let page = self.from_settings.take();
        self.menu = None;
        self.draft.take();
        self.is_command = false;
        self.uncover_draft();
        self.back_to_settings(page);
    }

    /// The page as it was, with the values as they are now. A row has to be read again before Enter changes it.
    pub(super) fn back_to_settings(&mut self, page: Option<Page>) {
        if let Some(page) = page {
            self.uncover_draft();
            self.page = Some(Page { quiet: Quiet::default(), ..page });
            self.effects.push(Effect::Settings);
        }
    }

    /// Whether the list of the page has it. What it doesn't have can't be chosen there.
    pub(super) fn is_on_the_list(&self, asked: &Asked) -> bool {
        match asked {
            Asked::Theme(name) => self.theme_named(name).is_ok(),
            Asked::Engine(Command::SetModel { model }) => {
                self.models.is_empty() || self.model_known_as(model).is_some()
            }
            Asked::Engine(Command::SetEffort { .. } | Command::SetPermissionMode { .. }) => {
                let is_it = |item: &Item| {
                    let value = item.value.as_ref().unwrap_or(&item.label);
                    commands::read(&format!("/{} {value}", self.command_name())) == *asked
                };
                self.arguments().iter().any(is_it)
            }
            _ => true,
        }
    }

    /// A model and a level count for new sessions, too, and a mode when it was chosen on the page of the settings.
    /// They are written once they count here, so that nothing the engine refuses is there at the next start.
    pub(super) fn keep_choice(&mut self, asked: &Asked, level: Option<Effort>, on_the_page: bool) {
        let Asked::Engine(command) = asked else { return };
        let kept = match command {
            Command::SetModel { model } => {
                let known = self.model_known_as(model).map_or(model, |known| &known.id).clone();
                let has_it = is_meant(&known, &self.model);
                ToKeep { model: Some(known), is_taken_over: has_it, effort: level, ..ToKeep::default() }
            }
            // No level is ever refused.
            Command::SetEffort { effort } => ToKeep { effort: Some(*effort), ..ToKeep::default() },
            Command::SetPermissionMode { mode } if on_the_page => {
                ToKeep { mode: Some(*mode), ..ToKeep::default() }
            }
            _ => return,
        };
        self.to_keep = Some(kept);
        self.keep_what_counts();
    }

    /// The engine goes on with this model. It may be another one than was chosen: the one of the start, when somebody
    /// was faster than that, or the one for a plan.
    pub(super) fn has_taken_over(&mut self, model: &str) {
        if let Some(ToKeep { model: Some(wanted), is_taken_over, .. }) = &mut self.to_keep {
            *is_taken_over = is_meant(wanted, model);
        }
        self.keep_what_counts();
    }

    pub(super) fn keep_what_counts(&mut self) {
        let mode = self.mode;
        let counts = |kept: &mut ToKeep| {
            (kept.model.is_none() || kept.is_taken_over) && kept.mode.is_none_or(|wanted| wanted == mode)
        };
        let Some(ToKeep { model, effort, mode, .. }) = self.to_keep.take_if(counts) else { return };
        let mut said = Vec::new();
        let mut choices = Vec::new();
        let mut keep = |key: &'static str, value: serde_json::Result<serde_json::Value>| {
            choices.extend(value.ok().and_then(|value| Some((key, Some(value.as_str()?.to_owned())))));
        };
        if model.is_some() {
            said.push(self.model_title(&self.model));
            keep("model", Ok(self.model.clone().into()));
        }
        if let Some(effort) = effort {
            said.push(match (foot::effort_name(effort), model.is_some()) {
                (name, false) => format!("Thinking {name}"),
                (name, true) => format!("thinking {name}"),
            });
            keep("effort", serde_json::to_value(effort));
        }
        if let Some(mode) = mode {
            said.push(foot::mode_name(mode).to_owned());
            keep("permissions.defaultMode", serde_json::to_value(mode));
        }
        self.effects.push(Effect::KeepChoice { choices, said: said.join(", ") });
    }

    /// The engine has said something. When it is no to a model or a mode, that comes instead of it.
    pub(super) fn drop_refused(&mut self) {
        self.to_keep = None;
    }

    // ---- The same for all of them ----

    /// A question of the agent goes before it, and it comes back afterwards.
    pub(super) fn has_page(&self) -> bool {
        let is_covered = matches!(self.panel, Some(Panel { what: What::Server(..), .. }));
        self.page.is_some() && self.questions.is_empty() && !is_covered
    }

    /// Every key while a page is open. One that means nothing here does nothing: the page covers the prompt, so
    /// nobody would see where it goes.
    pub(super) fn page_key(&mut self, key: Key) {
        if self.call_key(key) || self.skills_key(key) || self.rules_key(key) || self.agents_page_key(key) {
            return;
        }
        let Some(page) = &mut self.page else { return };
        let is_letter = !(key.ctrl || key.alt);
        let screen = page.room.saturating_sub(2).max(1) as isize;
        match key.code {
            Code::Escape => self.page = None,
            Code::Up => page.step(-1),
            Code::Down => page.step(1),
            Code::PageUp => page.scroll(-screen),
            Code::PageDown => page.scroll(screen),
            Code::Char(' ') if is_letter && page.choices == 0 => page.scroll(screen),
            Code::Left if is_letter && page.has_beside => self.page_does(Did::Beside(Direction::Up)),
            Code::Right if is_letter && page.has_beside => self.page_does(Did::Beside(Direction::Down)),
            Code::Home => (page.scroll, page.selected) = (0, 0),
            Code::End => {
                page.selected = page.choices.saturating_sub(1);
                page.scroll(isize::MAX);
            }
            Code::Char(letter) if is_letter && page.letters.contains(&letter) => {
                let did = Did::Key(letter, page.selected);
                // Only what can't be taken back has to be read first. More or less detail comes at once.
                let is_harmless = !matches!(page.about, About::Goal | About::Planned { .. });
                if is_harmless || page.quiet.is_armed() && !key.repeat && !key.burst {
                    // A tick takes nothing away from what was read.
                    if !matches!(page.about, About::Servers(_)) {
                        page.quiet.begin_again(self.now);
                    }
                    self.page_does(did);
                }
            }
            Code::Enter | Code::Char(' ') if is_letter && page.choices > 0 => {
                let did = Did::Choice(page.selected);
                if page.quiet.is_armed() && !key.repeat && !key.burst {
                    page.quiet.begin_again(self.now);
                    self.page_does(did);
                }
            }
            // As in a pager. The key that opened the list of keys closes it too.
            Code::Char('q') if is_letter => self.page = None,
            Code::Char('?') if is_letter && page.title == KEYS => self.page = None,
            Code::Char('j') if is_letter => page.step(1),
            Code::Char('k') if is_letter => page.step(-1),
            _ => {}
        }
    }

    /// A click on a choice marks it, and a click on the marked one does what Enter does.
    pub(super) fn click_on_page(&mut self, at: usize) {
        let Some(page) = &mut self.page else { return };
        if let About::Servers(servers) = &mut page.about
            && matches!(servers.rows(&self.servers).get(at), Some(Row::Other(_)))
        {
            // It is ticked at once, and what that means stands below it.
            servers.tick(at, &self.servers);
            page.selected = at;
        } else if page.selected == at && page.quiet.is_armed() {
            page.quiet.begin_again(self.now);
            self.page_does(Did::Choice(at));
        } else {
            page.selected = at;
        }
    }

    pub(super) fn draw_page(&mut self, screen: &mut Screen, place: &Place, floor: usize) -> bool {
        if !self.has_page() {
            return false;
        }
        let has_call = matches!(&self.page, Some(Page { about: About::Call(_), .. }));
        if has_call && self.call_on_page().is_none() {
            // The conversation went back to before it.
            self.page = None;
            return false;
        }
        if has_call || matches!(&self.page, Some(Page { about: About::Calls, .. })) {
            self.look_for_calls();
        }
        let Some(mut page) = self.page.take() else { return false };
        // Whoever reads the end of what is being printed goes on reading its end.
        let is_first = page.height == 0;
        let follows = matches!(&page.about, About::Call(call) if call.is_running()) && page.below() == 0;
        let is_high = screen.rows() >= HIGH;
        let bottom = self.draw_meter(screen, place, floor).saturating_sub(usize::from(screen.rows() >= 20));
        let head = if self.is_inline || !is_high { 0 } else { self.draw_header(screen, place) };
        let sheet = self.sheet(&mut page.about, page.selected, place.width);
        // The title and the keys, each with a blank row. In a very low window only the content.
        let height = bottom.saturating_sub(head);
        let around = if height >= 8 { 2 } else { 0 };
        let room = height.saturating_sub(2 * around).max(1);
        // What a command came to stands at its end. Whoever looks for something begins there.
        let is_command = |call: &Call| {
            let tool = self.transcript.call(call.item);
            tool.is_some_and(|tool| tool.is_own || tool.verb == "Run") && !call.find.is_on()
        };
        if follows || is_first && matches!(&page.about, About::Call(call) if is_command(call)) {
            page.scroll = usize::MAX;
        }
        page.fit(&sheet, room);
        if let Some((_, row)) = sheet.cursor {
            page.show(row);
        }
        if let About::Call(call) = &page.about
            && let Some(row) = call.find.row().filter(|_| is_first)
        {
            page.show(row);
        }
        let shown = page.height.min(room);
        // In the terminal's own scrollback it takes no more rows than it needs.
        let top = if self.is_inline { bottom.saturating_sub(shown + 2 * around) } else { head };
        if around > 0 {
            let title = Line::new(&text::shorten(&page.title, place.width), TEXT.bold());
            put_row(screen, place, top, &title);
            let aside = text::shorten(&sheet.aside, place.width.saturating_sub(title.width() + GAP.len()));
            let end = place.right.saturating_sub(text::width(&aside));
            screen.put(end, top, place.right, &aside, SOFT);
            if let About::Skills(filter) = &mut page.about
                && !self.custom.is_empty()
            {
                let from = place.left + title.width() + GAP.len();
                self.draw_skill_filter(screen, (from, end), top, filter);
            }
            let mut is_written = false;
            if let About::Rules(rules) = &page.about
                && let Some(adding) = rules.adding.as_ref().filter(|adding| adding.step == Step::Words)
            {
                let from = place.left + title.width() + GAP.len();
                Self::draw_rule_field(screen, (from, end), top, adding);
                is_written = true;
            }
            let foot = bottom.saturating_sub(1);
            match &mut page.about {
                About::Call(call) if call.find.is_on() => self.draw_find(screen, place, foot, &mut call.find),
                About::Agents(agents) if agents.form.as_ref().is_some_and(|form| form.is_writing_words()) => {
                    let does = agents.form.as_ref().map_or("done", |form| form.enter_does());
                    let keys = choices::keys_of(&[("enter", does), ("esc", "back")], place.width);
                    put_row(screen, place, foot, &keys);
                }
                About::Rules(_) if is_written => {
                    let keys = choices::keys_of(&[("enter", "next"), ("esc", "back")], place.width);
                    put_row(screen, place, foot, &keys);
                }
                _ => {
                    let (keys, more) = page_keys(&page, &sheet, place.width);
                    put_row(screen, place, foot, &keys);
                    // In a narrow window it has the end of the empty row above them.
                    let from = place.right.saturating_sub(text::width(&more));
                    screen.put(from, foot.saturating_sub(1), place.right, &more, SOFT);
                }
            }
        }
        let first = top + around;
        for (at, line) in sheet.rows.iter().skip(page.scroll).take(room).enumerate() {
            put_row(screen, place, first + at, line);
        }
        if let Some((col, row)) =
            sheet.cursor.and_then(|(col, row)| Some((col, row.checked_sub(page.scroll)?)))
        {
            screen.cursor = Some(((place.left + col).min(screen.cols() - 1), first + row));
        }
        if sheet.long.is_some() {
            let rows = self.rows_in_sight(page.scroll..page.scroll + room, place.width);
            rows.enumerate().for_each(|(at, line)| put_row(screen, place, first + at, &line));
        }
        if let About::Call(call) = &page.about {
            let shown = page.scroll..page.scroll + room;
            for (row, cols, is_shown) in call.find.marks(shown) {
                let paper = if is_shown { Paper::CurrentMatch } else { Paper::Match };
                let (row, cols) = (first + row - page.scroll, place.left + cols.start..place.left + cols.end);
                screen.highlight(cols.start, row, cols.end, paper);
            }
        }
        // The one that begins above the window can reach into it.
        let above = sheet.choices.partition_point(|row| *row <= page.scroll).saturating_sub(1);
        let in_sight = |(_, row): &(usize, &usize)| **row < page.scroll + room;
        for (at, row) in sheet.choices.iter().enumerate().skip(above).take_while(in_sight) {
            let end = sheet.choices.get(at + 1).copied().unwrap_or(page.height);
            let its_own = (*row..end).filter(|row| !sheet.apart.contains(row));
            for row in its_own.filter_map(|row| row.checked_sub(page.scroll)).filter(|row| *row < room) {
                screen.areas.push(Area::new(first + row, place.mark..place.right, Hit::Choice(at)));
            }
            if at == page.selected
                && let Some(row) = row.checked_sub(page.scroll).filter(|row| *row < room)
            {
                choose(screen, place, first + row, signs::CHOSEN);
            }
        }
        if page.choices > 0 || !page.letters.is_empty() {
            // It has to be read before a key does something to it.
            page.quiet.shown(self.now);
        }
        if let About::Call(call) = &mut page.about {
            call.take_back(sheet.rows);
        }
        self.page = Some(page);
        (self.places.prompt, self.places.transcript) = ((0, 0, 0), (0, 0));
        self.places.spots.clear();
        true
    }
}

fn key_name(letter: char) -> String {
    if letter == ' ' { "space".to_owned() } else { letter.to_string() }
}

/// `↑↓ move    enter open    esc back`, in the words of every other list, and how much there is below. When that has no
/// room beside the keys, it comes by itself.
fn page_keys(page: &Page, sheet: &Sheet, width: usize) -> (Line, String) {
    // What starts programs or takes something away stands there once it counts.
    let is_careful = matches!(page.about, About::Servers(_) | About::Rules(_));
    let counts = page.quiet.is_armed() || !is_careful;
    let letters = sheet.keys.iter().filter(|(letter, _)| counts || *letter != 'x');
    let letters: Vec<(String, &str)> = letters.map(|(letter, does)| (key_name(*letter), *does)).collect();
    let mut keys = Vec::new();
    if page.choices > 0 {
        keys.push(("↑↓", "move"));
        keys.extend((counts && !sheet.enter.is_empty()).then_some(("enter", sheet.enter)));
    } else if page.height > page.room {
        keys.push(("↑↓", "scroll"));
    }
    if !sheet.beside.is_empty() {
        keys.push(("←→", sheet.beside));
    }
    keys.extend(letters.iter().map(|(letter, does)| (letter.as_str(), *does)));
    keys.push(("esc", "back"));
    let mut line = choices::keys_of(&keys, width);
    let more = match page.below() {
        0 => return (line, String::new()),
        below => format!("{below} more ↓"),
    };
    let fits = |line: &Line| line.width() + GAP.len() + text::width(&more) <= width;
    if !fits(&line) && page.choices == 0 {
        // How much there is below says that it scrolls.
        let shorter = choices::keys_of(&keys[1..], width);
        if fits(&shorter) {
            line = shorter;
        }
    }
    if fits(&line) {
        line.push(&" ".repeat(width - line.width() - text::width(&more)), TEXT);
        line.push(&more, SOFT);
        return (line, String::new());
    }
    (line, more)
}
