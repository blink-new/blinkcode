//! From the state to a frame.

use blinkcode_protocol::event::{Todo, TodoStatus};

use super::{in_line::When, *};
use crate::{
    areas::Hit,
    choices::{self, Keyboard},
    look::{
        conversation::{self, Reader},
        foot::{self, Foot},
        frame::{self, ledger, put_row, put_sign},
        rows::{TO_READ, step_rows},
        signs::{GAP, NARROW, VERBS},
        start::{self, Head, Start},
        wordmark,
    },
    menu::{LEAST_ROWS, MOST_ROWS},
    quiet::QUIET_MS,
    receipt, servers,
    style::{Ink, Style},
    transcript::one_line,
};

/// In a window with fewer rows no blank rows stand around the field.
const LOW: usize = 20;
/// From this height on there is a header, and air inside the field. In the 24 rows that most windows begin with they
/// would take half of the window.
pub const HIGH: usize = 30;
/// Shows what the numbers at the top of the window count.
const DIFF: &str = "/diff";
/// The first screen needs this many rows.
const START: usize = 14;
/// More that the program has to say about the start goes before it.
const MOST_NOTES: usize = 6;

/// What `send-now` is, wherever it is bound to.
const NOW: Key = Key { ctrl: true, ..Key::new(Code::Enter) };
/// When a prompt is read that was sent while it works.
const NEXT: &str = "next step";
const AFTER: &str = "after this";
/// A name in the row of keys.
const LONGEST_TO_STOP: usize = 24;
/// An opened paste goes back into one word.
const FOLDS: &str = "ctrl+o fold";
/// Cells for what the model thinks right now.
const LEAST_THOUGHT: usize = 16;

/// A blank row at the edge of the window, where there is room for one.
fn air_below(screen: &Screen) -> usize {
    usize::from(screen.rows() >= HIGH)
}

impl App {
    /// Draw the state a moment later, when an open question takes answers.
    pub fn settle_for_picture(&mut self, screen: &mut Screen) {
        self.draw(screen);
        let before = self.now.saturating_sub(QUIET_MS);
        self.shown_at(before);
        if let Some(page) = &mut self.page {
            page.quiet = Quiet::default();
            page.quiet.shown(before);
        }
        self.set_time(self.now);
        self.draw(screen);
    }

    /// What will not change any more, drawn for the terminal's own scrollback. Everything, when
    /// the session `is_over`.
    pub fn settled(&mut self, cols: usize, is_over: bool) -> Option<Screen> {
        let place = Place::new(cols, self.look.text_width.unwrap_or(signs::MAX_TEXT).max(20));
        if place.width == 0 {
            return None;
        }
        let works = self.turn.is_some();
        let mut transcript = std::mem::take(&mut self.transcript);
        let rows = transcript.take_settled(place.width, works, is_over);
        let screen = (!rows.is_empty()).then(|| {
            let mut screen = Screen::new(cols, rows.len());
            let view =
                Reader { now: self.now, still: true, marked: None, wanted: "", place: None, selected: None };
            conversation::draw(&mut screen, &place, 0, &rows, &view);
            screen
        });
        self.transcript = transcript;
        screen
    }

    /// Draw the whole frame. The caller sends it to the terminal and then calls [`Self::shown`].
    pub fn draw(&mut self, screen: &mut Screen) {
        screen.clear();
        self.tip_is_there.set(false);
        let place = Place::new(screen.cols(), self.look.text_width.unwrap_or(signs::MAX_TEXT).max(20));
        if place.width == 0 || screen.rows() == 0 {
            return;
        }
        if self.is_searching() {
            self.go_on_searching();
        }
        self.rest_the_clock();
        self.keep_steady();
        let is_free = self.questions.is_empty();
        if let Some(panel) = &mut self.panel {
            // The offer stands where the conversation is, and the others where the prompt is.
            panel.in_frame = is_free
                && (!matches!(panel.what, What::Takeover(..)) || self.agent_list.is_none())
                && !matches!(panel.what, What::Takeover(_, Some(_)));
        }
        let floor = self.own_lines_top(screen);
        let is_page = self.draw_page(screen, &place, floor)
            || self.draw_server(screen, &place, floor)
            || self.draw_models(screen, &place, floor);
        if !is_page && self.draw_start(screen, floor) {
            self.draw_own_lines(screen, &self.start_place(screen), floor);
        } else {
            if !is_page {
                self.draw_session(screen, &place, floor);
            }
            self.draw_own_lines(screen, &place, floor);
        }
        self.tips.on_screen(self.tip_is_there.get(), self.now);
        self.places.areas.clone_from(&screen.areas);
        self.draw_pointer(screen);
    }

    /// One server, in place of the page it was chosen on. False when none is open.
    fn draw_server(&mut self, screen: &mut Screen, place: &Place, floor: usize) -> bool {
        let is_open = matches!(self.panel, Some(Panel { what: What::Server(..), .. }));
        if !is_open || !self.questions.is_empty() {
            return false;
        }
        let bottom = self.draw_meter(screen, place, floor).saturating_sub(usize::from(screen.rows() >= LOW));
        let head = if self.is_inline || screen.rows() < HIGH { 0 } else { self.draw_header(screen, place) };
        let armed = self.panel_takes_keys();
        if let Some(Panel { what: What::Server(server, scroll), selected, .. }) = &self.panel {
            let height = bottom.saturating_sub(head);
            let count = server.choices().0.len();
            // In the terminal's own scrollback it takes no more rows than it needs.
            let rows = server.rows(*selected, *scroll, armed, place.width, height, !self.is_inline);
            frame::card(screen, place, bottom, rows, (*selected, count));
        }
        true
    }

    /// The conversation, below it whatever has the keyboard, and the last line at the foot.
    fn draw_session(&mut self, screen: &mut Screen, place: &Place, floor: usize) {
        let mut bottom = self.draw_meter(screen, place, floor);
        bottom = bottom.saturating_sub(usize::from(screen.rows() >= LOW));
        let count = self.panel.as_ref().map_or(0, |panel| panel.what.count());
        let height = bottom.saturating_sub(4);
        let (armed, keyboard) = (self.panel_takes_keys(), self.keyboard_of_panel());
        let mut is_cut = false;
        let mut asks = |screen: &mut Screen, (rows, mark): (Vec<Line>, usize), selected| {
            // As with the questions of the agent: what has no room can't be read, and takes no answer.
            is_cut = rows.len() > bottom;
            let (rows, mark, count) = if is_cut {
                (choices::too_small(place.width, bottom, "no"), 0, 0)
            } else {
                (rows, mark, count)
            };
            let top = frame::card(screen, place, bottom, (rows, mark), (selected, count));
            put_sign(screen, place, top, signs::QUESTION);
            top
        };
        bottom = match &self.panel {
            _ if !self.questions.is_empty() => return self.draw_asked(screen, place, bottom),
            None if self.is_between() => return self.draw_between(screen, place, bottom),
            Some(Panel { what: What::Undo(plan, chosen), selected, .. }) => {
                let rows = undo::rows((plan, *chosen), *selected, (armed, keyboard), place.width, height);
                asks(screen, rows, *selected)
            }
            Some(Panel { what: What::Trust(question), selected, .. }) => {
                let rows = question.rows(*selected, (armed, keyboard), place.width, height);
                asks(screen, rows, *selected)
            }
            Some(Panel { what: What::Payer(question), selected, .. }) => {
                let (mut rows, mark) = question.rows(*selected, armed, place.width);
                let keys = keyboard.keys(("choose", "leave it"), choices::NOTHING, armed, place.width);
                choices::end(&mut rows, keys, height);
                asks(screen, (rows, mark), *selected)
            }
            _ if self.agent_list.is_some() => {
                let first = if self.is_inline || screen.rows() < HIGH { 0 } else { 4 };
                if self.draw_side(screen, place, first, bottom) {
                    self.draw_header(screen, place);
                    self.places.spots.clear();
                    return self.places.transcript = (first, 0);
                }
                self.draw_agent_filter(screen, place, bottom)
            }
            _ if self.reading.is_some() => self.draw_reading(screen, place, bottom),
            _ => self.draw_prompt(screen, place, bottom, false),
        };
        if let Some(panel) = self.panel.as_mut().filter(|_| is_cut) {
            panel.in_frame = false;
        }
        let above = bottom;
        if self.count_in_line() > 0 {
            bottom = self.draw_line(screen, place, bottom.saturating_sub(1));
        }
        bottom = self.draw_steps(screen, place, bottom);
        bottom = self.draw_goal(screen, place, bottom);
        bottom = self.draw_waiting(screen, place, bottom);
        bottom = self.draw_now(screen, place, bottom);
        let first = self.draw_header(screen, place);
        self.draw_transcript(screen, place, first, bottom);
        self.draw_request(screen, place, first);
        self.draw_way_down(screen, place, bottom);
        if matches!(&self.panel, Some(Panel { what: What::Undo(..) | What::Trust(_) | What::Payer(_), .. })) {
            screen.fade(bottom);
        }
        self.draw_menu(screen, place, above, above..above);
    }

    /// The first screen, as long as nothing was said and nothing is asked. False when it isn't the time for it.
    fn draw_start(&mut self, screen: &mut Screen, floor: usize) -> bool {
        let is_quiet = self.questions.is_empty()
            && self.panel.is_none()
            && self.agent_list.is_none()
            && self.reading.is_none()
            && self.shown_agent.is_none()
            && self.turn.is_none()
            && self.line.later.is_empty()
            // Its row has no place there, and a goal that rests is what one came back for.
            && !self.goals.has_goal()
            && self.waits_for_money().is_none();
        if self.is_inline || !is_quiet || floor < START || !self.transcript.has_not_begun() {
            return false;
        }
        let place = self.start_place(screen);
        let head = Head::largest(&place, screen.rows());
        let mut notes: Vec<Line> = if self.transcript.is_empty() {
            Vec::new()
        } else {
            self.transcript.view(place.width, MOST_NOTES + 1).iter().map(|row| row.line.clone()).collect()
        };
        if let Some(words) = &self.server_down {
            let none = Line::default();
            wrap(&Line::with_code(&text::prose(words), SOFT), place.width, &none, &none, &mut notes);
        }
        if notes.len() > MOST_NOTES || self.transcript.is_scrolled() {
            // They matter more than a name in large letters.
            return false;
        }
        let floor = self.draw_foot(screen, &place, floor, !head.has_model());
        let model = if self.model.is_empty() { String::new() } else { self.model_title(&self.model) };
        let arranged = Start { model: &model, ..self.start(notes) }.arrange(&place, head, floor);
        let since = self.name_moves();
        let usual = arranged.field_end - 3;
        let rows = self.draft.rows(place.width).len().min((screen.rows() / 3).max(1));
        let field_end = usual + rows + 2;
        arranged.draw(screen, &place, rows - 1, floor, since);
        self.draw_prompt(screen, &place, field_end, true);
        if let Some(said) = self.passing() {
            // For as long as it is there, it covers what stands below the field.
            let mut rows = Vec::new();
            let none = Line::default();
            wrap(&said, place.width, &none, &none, &mut rows);
            rows.truncate(floor.saturating_sub(field_end + 1));
            for row in field_end..(field_end + rows.len() + 1).min(floor) {
                screen.paint(place.mark, row, place.right, TEXT);
                screen.areas.retain(|area| area.row != row);
            }
            frame::put_rows(screen, &place, field_end + 1, &rows);
        }
        self.places.transcript = (0, 0);
        self.places.spots.clear();
        self.draw_menu(screen, &place, usual, field_end..floor);
        true
    }

    fn start(&self, notes: Vec<Line>) -> Start<'_> {
        let options = &self.options;
        let is_held = !self.held.things.is_empty();
        Start {
            folder: &options.folder,
            branch: options.branch.as_deref(),
            pull_request: self.pull_request.as_ref(),
            held: is_held.then(|| trust::notice(&self.held)),
            notes,
            model: "",
            effort: self.effort.map(|effort| foot::effort_beside(effort, true)).unwrap_or_default(),
            payer: &self.payer,
            is_signed_out: self.is_signed_out,
            set_up: self.set_up,
            servers: servers::waiting_for_somebody(&self.servers),
            others_have: self.others_have.as_ref().map(|(what, place)| (&**what, *place)),
            is_before: false,
            model_key: self.key_for("model").filter(|key| self.has_alt || !key.contains("alt+")),
            news: &self.news,
        }
    }

    /// What changed, at the right edge of the head, and how to see it and take it back while that can be. In
    /// `room` cells, or not at all. Then whether that is all that the last turn changed.
    fn changed(&self, room: usize) -> Option<(Line, bool)> {
        let works = self.turn.is_some();
        let (files, more) = &self.work;
        let mut files = changes::count(files);
        files.changed += more;
        if files == FileCount::default() {
            return None;
        }
        let is_all = Some(files) == self.transcript.changed(works);
        // Otherwise the receipt of the turn offers to take back what it changed.
        let can_undo = is_all && self.transcript.offers_undo();
        let line = |commands: &[&str], is_short: bool| {
            let mut line = receipt::total(&files, is_short);
            for (at, command) in commands.iter().enumerate() {
                line.push(if at == 0 { GAP } else { "  " }, TEXT);
                line.push(command, ACCENT.bold());
            }
            line
        };
        let all = match (works, can_undo) {
            (true, _) => &[][..],
            (_, true) => &[DIFF, receipt::UNDO],
            _ => &[DIFF],
        };
        let last = &all[all.len().saturating_sub(1)..];
        let sizes = [line(all, false), line(last, false), line(last, true)];
        sizes.into_iter().find(|line| line.width() <= room).map(|line| (line, is_all))
    }

    /// Whose window this is and where it works, when there is room. Gives the first row after it.
    pub(super) fn draw_header(&mut self, screen: &mut Screen, place: &Place) -> usize {
        if self.is_inline || screen.rows() < HIGH {
            self.transcript.set_head(false);
            return 0;
        }
        // Where it is comes first: what has no room here stays in the receipt.
        let changed = self.changed(place.width.saturating_sub(16)).filter(|_| self.shown_agent.is_none());
        // While a turn works, the receipts above it stay as they are, and nothing jumps.
        if self.turn.is_none() {
            self.transcript.set_head(changed.as_ref().is_some_and(|(_, is_all)| *is_all));
        }
        let (changed, _) = changed.unwrap_or_default();
        let room = place.width.saturating_sub(changed.width() + 3);
        let (folder, branch) = (&self.options.folder, self.options.branch.as_deref());
        let mut line = Line::new("Blink Code", TEXT);
        line.push(GAP, TEXT);
        let before = line.width();
        line.push_line(&start::folder(folder, branch, usize::MAX, TEXT));
        let last = folder.rsplit(['/', '\\']).next().unwrap_or(folder);
        let name = text::width(&self.name);
        let is_named = name > 0 && self.shown_agent.is_none();
        let for_name = if is_named { GAP.len() + name.min(32) } else { 0 };
        if line.width() + for_name > room {
            // Somebody chose that name. Of a long path the end is enough, as long as the folder itself stands there whole.
            let branch_width = branch.map_or(0, |branch| text::width(branch) + 6);
            let least = text::width(last) * 3 / 2 + 2 + branch_width;
            let left = room.saturating_sub(before + for_name).max(least);
            line = line.slice(0, before);
            line.push_line(&start::folder(folder, branch, left, TEXT));
        }
        if line.width() > room {
            // Which program this is, one knows sooner than where it works.
            line = start::folder(last, branch, room, TEXT.bold());
        }
        // The name of the session, where there is room for enough of it to know it by.
        let left = room.saturating_sub(line.width() + GAP.len());
        if is_named && left >= name.min(16) {
            line.push(GAP, TEXT);
            line.push(&text::shorten(&self.name, left), SOFT);
        }
        put_row(screen, place, 1, &line.with_sign(signs::OURS));
        let from = place.right.saturating_sub(changed.width());
        screen.put_line(from, 1, place.right, &changed);
        let mut end = place.right;
        let mut left = &*changed.text;
        for (command, hit) in [(receipt::UNDO, Hit::Undo), (DIFF, Hit::Run(DIFF))] {
            if let Some(before) = left.strip_suffix(command) {
                screen.areas.push(Area::new(1, end - command.len()..end, hit));
                (left, end) =
                    (before.trim_end(), end - command.len() - (before.len() - before.trim_end().len()));
            }
        }
        // A blank row stands below the face.
        4
    }

    /// The person's own lines stand at the very bottom, when there is room for them. Gives where all else ends.
    fn own_lines_top(&self, screen: &Screen) -> usize {
        let count = self.own_lines.len();
        // The line of the meter keeps its place right above, without the blank row between.
        if count == 0 || screen.rows() < 16 + count { screen.rows() } else { screen.rows() - count }
    }

    /// On the same left edge as the line above them.
    fn draw_own_lines(&self, screen: &mut Screen, place: &Place, floor: usize) {
        // Right below the last row of ours. That one stands at the very end of a low window.
        let first = floor - air_below(screen);
        for (at, line) in self.own_lines.iter().enumerate().take(screen.rows() - floor) {
            screen.put_line(place.left, first + at, place.right, line);
        }
    }

    fn start_place(&self, screen: &Screen) -> Place {
        start::place(screen.cols(), self.look.text_width.unwrap_or(usize::MAX))
    }

    /// How long the large name has been moving: once, right after the start, until somebody presses a key.
    fn name_moves(&mut self) -> Option<u64> {
        if self.options.still || !self.may_move {
            return None;
        }
        let since = self.now.saturating_sub(*self.began_to_move.get_or_insert(self.now));
        self.may_move = since < wordmark::MOVES_MS;
        self.may_move.then_some(since)
    }

    pub(super) fn draw_meter(&self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        self.draw_foot(screen, place, bottom, true)
    }

    fn draw_foot(&self, screen: &mut Screen, place: &Place, bottom: usize, has_model: bool) -> usize {
        let Some(row) = bottom.checked_sub(1 + air_below(screen)) else { return 0 };
        // Nothing may move under a pointer that is about to click an answer a second time. So what is said
        // under a question takes this row, and none of its own.
        // The same while something goes on: the row that says so, and how to stop it, is never covered.
        let has_no_row = !self.questions.is_empty() || self.is_busy();
        match self.said_now(true).filter(|_| has_no_row) {
            Some(said) => {
                screen.put_line(place.left, row, place.right, &said.shortened(place.width, SOFT));
            }
            None => Foot { has_model, ..self.foot() }.draw(screen, place, row),
        }
        row
    }

    fn foot(&self) -> Foot<'_> {
        // Whoever looks at an agent wants to know what that one runs on and used.
        let agent = self.agent_in_view();
        let (meter, model) = agent.map_or((&self.meter, &self.model), |agent| (&agent.meter, &agent.model));
        Foot {
            // Better nothing than a mode that turns out to be another.
            mode: self.mode_is_known.then_some(self.mode),
            model: self.model_title(model),
            effort: self.effort.filter(|_| agent.is_none()),
            view: match self.look.view {
                View::Normal => None,
                View::Verbose => Some("verbose view"),
                View::Focus => Some("focus view"),
            },
            has_no_walls: matches!(self.sandbox, Some(Sandbox::Missing | Sandbox::NothingRuns(_))),
            agents: self.agents.running(),
            commands: self.background.count(),
            pull_request: self.pull_request.as_ref().filter(|_| agent.is_none()),
            meter,
            has_cost: self.look.cost,
            has_model: true,
            is_start: self.transcript.has_not_begun() && agent.is_none(),
            mode_key: self.key_for("mode"),
            agents_key: self.key_for("agents"),
            can_change: agent.is_none(),
        }
    }

    /// The keys of the list, or what narrows it down. It isn't the prompt and doesn't look like it.
    fn draw_agent_filter(&mut self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        // Said by its name: nobody stops another one than they mean.
        let stop = self.can_stop_marked().map(|name| {
            format!("stop {}", text::shorten(&text::exact(&name).replace('\n', " "), LONGEST_TO_STOP))
        });
        let Some(list) = &mut self.agent_list else { return bottom };
        let row = bottom.saturating_sub(1);
        let mut keys = vec![("↑↓", "move"), ("enter", "open"), ("type", "to filter"), ("esc", "back")];
        if let Some(stop) = &stop {
            keys.insert(2, ("ctrl+x", stop));
        }
        if list.filter.is_empty() {
            // How to filter and to move goes first, and what stops something last.
            let goes_first: &[usize] = if stop.is_some() { &[3, 0, 1] } else { &[2, 0] };
            put_row(screen, place, row, &choices::keys_without(&keys, goes_first, place.width));
            return row;
        }
        let end = screen.put(place.left, row, place.right, "Filter  ", ACCENT.bold());
        let back = choices::keys_of(&[("esc", "back")], place.width);
        let right = place.right.saturating_sub(back.width());
        let rows = list.filter.rows(right.saturating_sub(end + 2).max(1));
        let (col, at) = list.filter.place(&rows);
        screen.put_line(end, row, right, &rows[at].line);
        screen.put_line(right, row, place.right, &back);
        screen.cursor = Some(((end + col).min(screen.cols() - 1), row));
        row
    }

    /// Over the prompt, where they were typed: what nobody has read yet, each with the word for when that will be.
    fn draw_line(&self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        const MOST: usize = 3;
        let rows = self.rows_in_line();
        let marked = self.marked_in_line();
        let count = rows.len().min(MOST.min(bottom / 4).max(1));
        let hidden = rows.len() - count;
        // What comes first matters most, unless the keys are somewhere else.
        let first = marked.map_or(0, |at| (at + 1).saturating_sub(count));
        let top = bottom.saturating_sub(count);
        let mut before = String::new();
        for (row, (at, item)) in (top..bottom).zip(rows.iter().enumerate().skip(first)) {
            let name = match row {
                _ if row == top && count == 1 && hidden > 0 => format!("{} waiting", rows.len()),
                _ if row == top => "Waiting".to_owned(),
                _ if row + 1 == bottom && hidden > 0 => format!("{hidden} more"),
                _ => String::new(),
            };
            let when = self.when_in_words(item.when);
            // Those that are read together say it once.
            let hint = if when == before { "" } else { &*when };
            // One ground from edge to edge, also where that is only the colors turned around.
            let style = if marked == Some(at) { TEXT } else { SOFT };
            let mut line = frame::label(&name, style);
            // Of a paste of megabytes only the beginning is seen.
            let end = item.words.char_indices().nth(1_000).map_or(item.words.len(), |(at, _)| at);
            let words = text::prose(&item.words[..end]).replace('\n', " ");
            let room = place.width.saturating_sub(VERBS + text::width(&when) + 2);
            line.push(&text::shorten(&words, room), style);
            line.push(&" ".repeat(place.width.saturating_sub(line.width() + text::width(hint))), style);
            line.push(hint, style);
            screen.put_line(place.left, row, place.right, &line);
            if marked == Some(at) {
                frame::choose(screen, place, row, signs::CHOSEN);
            }
            screen.areas.push(Area::new(row, place.left..place.right, Hit::InLine(at)));
            let from = place.right.saturating_sub(text::width(hint));
            screen.areas.push(Area::new(row, from..place.right, Hit::When(at)));
            before = when;
        }
        top
    }

    fn when_in_words(&self, when: When) -> String {
        const LONGEST: usize = 20;
        // Half a command says less than none.
        let named = |what: &str| {
            let what = Some(one_line(what)).filter(|what| text::width(what) <= LONGEST);
            what.unwrap_or_else(|| "this command".to_owned())
        };
        match when {
            // No turn runs, but a command of the person's own, which may never end by itself.
            When::AfterTurn | When::Leaves if self.turn.is_none() && !self.own.is_empty() => {
                let what = self.own.last().map(|own| named(&own.command)).unwrap_or_default();
                format!("after {what}, esc stops it")
            }
            When::AfterTurn => "after this turn".to_owned(),
            When::Leaves => "after this turn, leaves this session".to_owned(),
            When::Next => match self.transcript.runs_now().as_slice() {
                _ if self.turn.as_ref().is_some_and(|turn| turn.retry.is_some()) => {
                    "when it goes on".to_owned()
                }
                [] => "after this answer".to_owned(),
                [(what, since)] => {
                    let took = format::elapsed(self.now.saturating_sub(*since));
                    format!("after {}, {took}", named(what))
                }
                several => format!("after {} calls", several.len()),
            },
        }
    }

    /// What the keys do with the one that is marked above.
    fn draw_keys_of_line(&self, screen: &mut Screen, place: &Place, row: usize) {
        let now = self.key_for_now();
        let keys =
            [("enter", "edit"), ("delete", "remove"), ("shift+↑↓", "move"), (&*now, "now"), ("esc", "back")];
        let line = choices::keys_without(&keys, &[3, 4, 2], place.width.saturating_sub(2));
        let end = screen.put_line(place.left, row, place.right, &line);
        screen.highlight(place.left, row, end, Paper::Field);
    }

    /// All steps, or in a small window one row with how far it is.
    fn draw_steps(&self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        let steps = self.transcript.steps();
        if !self.shows_steps || steps.is_empty() || bottom < 8 {
            return bottom;
        }
        let mut rows = Vec::new();
        steps.iter().for_each(|step| step_rows(step, place.width, &mut rows));
        if rows.len() > bottom / 3 {
            let is = |status: TodoStatus| move |step: &&Todo| step.status == status;
            let done = steps.iter().filter(is(TodoStatus::Done)).count();
            let now = steps.iter().find(is(TodoStatus::InProgress));
            let mut row = Line::new(&format!("{done} of {} done", steps.len()), SOFT);
            if let Some(now) = now.or_else(|| steps.iter().find(is(TodoStatus::Pending))) {
                let room = place.width.saturating_sub(row.width() + 3);
                row.push("   ", TEXT);
                row.push(&text::shorten(&text::prose(&now.text).replace('\n', " "), room), TEXT);
            }
            rows = vec![row];
        }
        let top = bottom - 1 - rows.len();
        for (at, row) in rows.iter().enumerate() {
            screen.put_line(place.left, top + at, place.right, row);
        }
        top
    }

    /// The field to write in ends right above `bottom`. Gives the first row that is used.
    fn draw_prompt(&mut self, screen: &mut Screen, place: &Place, bottom: usize, is_start: bool) -> usize {
        if let Some(action) = self.rekeying {
            return self.draw_wait_for_key(screen, place, bottom, action);
        }
        let rows = self.draft.rows(place.width);
        let (col, row) = self.draft.place(&rows);
        let is_marked = self.has_marked_words();
        // Long prompts scroll inside their part of the screen, with the cursor in view.
        let limit = (screen.rows() / 3).max(1);
        let count = rows.len().min(limit);
        let skipped = (row + 1).saturating_sub(count).min(rows.len() - count);
        let facts = self.facts_of_own(place.width, rows.len() - count);
        let pad = usize::from(is_start || screen.rows() >= HIGH || !facts.is_empty());
        // Only the place that has the keyboard carries the accent.
        let has_keyboard = self.panel.is_none() || !self.draft.is_empty();
        let sign = match (self.draft.is_own(), has_keyboard) {
            (true, _) => signs::OWN_COMMAND,
            (_, true) => signs::PROMPT,
            _ => signs::IDLE_PROMPT,
        };
        let first = frame::field(screen, place, bottom, (count, pad), sign);
        let top = first + pad;
        screen.put(place.left, bottom.saturating_sub(1), place.right, &facts, WARN.on(Paper::Field));
        // While the keys are for what waits above, they stand here, and what was being written comes back after that.
        let is_covered = self.marked_in_line().is_some();
        for (at, row) in rows.iter().skip(skipped).take(count).enumerate().filter(|_| !is_covered) {
            frame::put_in_field(screen, place, top + at, &row.line);
            if is_marked {
                let end = place.left + row.line.width();
                screen.highlight(place.left, top + at, end, Paper::Selected);
            }
        }
        if is_covered {
            self.draw_keys_of_line(screen, place, top);
        } else if self.draft.is_empty() {
            self.draw_hint(screen, place, top, is_start);
        } else if let Some(hint) =
            self.what_may_follow().filter(|_| self.menu.is_none() && place.width > col + 1)
        {
            let hint = text::shorten(&hint, place.width - col - 1);
            screen.put(place.left + col + 1, top + row - skipped, place.right, &hint, SOFT.on(Paper::Field));
        }
        if self.has_covered_draft() && rows.len() == 1 {
            const WAITS: &str = "Draft saved    esc restore";
            let from = place.right.saturating_sub(2 + text::width(WAITS));
            let used = self.what_may_follow().map_or(0, |hint| text::width(&hint) + 1);
            if place.left + col + used + 3 < from {
                screen.put(from, top, place.right, WAITS, SOFT.on(Paper::Field));
            }
        }
        // What a long one has above and below stands in the empty rows around it.
        let below = rows.len() - count - skipped;
        if pad > 0 && !self.draft.is_own() {
            let fold = if self.has_opened_paste() { FOLDS } else { "" };
            let above = if skipped > 0 { format!("{skipped} more ↑") } else { String::new() };
            let below = if below > 0 { format!("{below} more ↓") } else { String::new() };
            let gap = if fold.is_empty() || below.is_empty() { "" } else { "    " };
            for (at, words) in [(first, above), (top + count, format!("{below}{gap}{fold}"))] {
                let from = place.right.saturating_sub(2 + text::width(&words)).max(place.left);
                screen.put(from, at, place.right, &words, SOFT.on(Paper::Field));
            }
        }
        // Both would stand at the end of a row, and the paste says it only while the cursor is beside it.
        let mut taken = None;
        if self.draft.is_beside_paste() && self.menu.is_none() {
            let (from, at) = (place.right.saturating_sub(2 + text::width(TO_READ)), top + row - skipped);
            if place.left + rows[row].line.width() + 3 < from {
                let end = screen.put(from, at, place.right, TO_READ, SOFT.on(Paper::Field));
                let key = Key { ctrl: true, ..Key::new(Code::Char('o')) };
                screen.areas.push(Area::new(at, from..end, Hit::Key(key)));
                taken = Some(at);
            }
        }
        // Beside the words, and below them when they are as wide as the window. As many keys as there is room for.
        for ways in self.ways_of_prompt(is_marked).iter().filter(|ways| !ways.is_empty() && !is_covered) {
            let wide = ways.iter().map(|(key, does)| text::width(key) + 1 + text::width(does)).sum::<usize>()
                + 4 * (ways.len() - 1);
            let has_room = |words: usize| place.left + words + wide + 5 < place.right;
            let mut shown = (top..).zip(rows.iter().skip(skipped).take(count));
            let beside = shown.find(|(at, row)| taken != Some(*at) && has_room(row.line.width()));
            let below = (pad > 0 && facts.is_empty() && has_room(0)).then_some(top + count);
            let Some(at) = beside.map(|(at, _)| at).or(below) else { continue };
            let mut from = place.right - wide - 2;
            for (key, does) in ways {
                let style = if *key == "type" { SOFT } else { ACCENT.bold() };
                let after = screen.put(from, at, place.right, key, style.on(Paper::Field));
                from = screen.put(after, at, place.right, &format!(" {does}"), SOFT.on(Paper::Field)) + 4;
            }
            break;
        }
        self.places.prompt = (top, count, place.left);
        self.places.prompt_skipped = skipped;
        let above = self.draw_pictures(screen, place, first);
        let cursor = ((place.left + col).min(screen.cols() - 1), top + row - skipped);
        screen.cursor = (!is_covered).then_some(cursor);
        above
    }

    /// What the keys do with the words in the prompt, where that isn't what everybody expects. The longest first.
    fn ways_of_prompt(&self, is_marked: bool) -> Vec<Vec<(String, &'static str)>> {
        let ways = |keys: &[(&str, &'static str)]| -> Vec<(String, &'static str)> {
            keys.iter().map(|(key, does)| ((*key).to_owned(), *does)).collect()
        };
        if is_marked {
            return vec![ways(&[("type", "to replace"), ("→", "edit")])];
        }
        if self.is_editing_in_line() {
            return vec![
                ways(&[("enter", "put it back"), ("esc", "leave it as it was")]),
                ways(&[("enter", "put it back")]),
            ];
        }
        if self.has_come_back() {
            return vec![ways(&[(&self.key_that_sends(), "send"), ("ctrl+c", "clear")])];
        }
        if !self.has_ways_to_send() {
            return Vec::new();
        }
        let (enter, tab) = if self.look.enter_waits { (AFTER, NEXT) } else { (NEXT, AFTER) };
        let now = self.key_for_now();
        let sends = self.key_that_sends();
        vec![
            ways(&[(&sends, enter), (&now, "now"), ("tab", tab)]),
            ways(&[(&now, "now"), ("tab", tab)]),
            ways(&[(&now, "now")]),
        ]
    }

    /// Enter, unless the person writes new lines with it.
    fn key_that_sends(&self) -> String {
        let other = self.shortcuts.breaks_with_enter().then(|| self.key_for("send"));
        other.map_or_else(|| "enter".to_owned(), |key| key.unwrap_or_else(|| self.key_for_now()))
    }

    /// Ctrl+Enter, or what does the same where the terminal doesn't tell that from Enter.
    pub(super) fn key_for_now(&self) -> String {
        const ALWAYS: &str = "ctrl+x ctrl+s";
        let key = self.key_for("send-now").filter(|key| *key != "ctrl+enter" || self.has_ctrl_enter);
        key.unwrap_or_else(|| ALWAYS.to_owned())
    }

    /// While it works a prompt can go out at once or wait for the end, and nothing else has the end of its first row.
    fn has_ways_to_send(&self) -> bool {
        let is_prompt = !self.draft.is_blank() && !self.draft.is_own() && !self.is_command;
        let is_free = self.menu.is_none() && self.panel.is_none() && !self.has_covered_draft();
        self.turn.is_some() && self.shown_agent.is_none() && is_prompt && is_free
    }

    /// The next key is for `/keys` and writes nothing, so there is no prompt and no cursor.
    fn draw_wait_for_key(
        &mut self,
        screen: &mut Screen,
        place: &Place,
        bottom: usize,
        action: &str,
    ) -> usize {
        let pad = usize::from(screen.rows() >= HIGH);
        let first = frame::field(screen, place, bottom, (1, pad), signs::PROMPT);
        let mut line = Line::new(&format!("Press the new key to {}", key_name(action)), TEXT);
        line.push("    esc cancel", SOFT);
        frame::put_in_field(screen, place, first + pad, &line);
        self.places.prompt = (first + pad, 1, place.left);
        self.places.prompt_skipped = 0;
        first
    }

    /// Where a command of the person's own runs, and what can't be seen of it, are known before Enter.
    fn facts_of_own(&self, width: usize, away: usize) -> String {
        if !self.draft.is_own() {
            return String::new();
        }
        let folder = self.command_folder.as_ref().map(|folder| {
            let folder = text::exact(&folder.display().to_string()).into_owned();
            format!("Runs in {}", text::shorten_middle(&folder, width.saturating_sub(10)))
        });
        let away = (away > 0).then(|| format!("{away} more rows of it are above or below"));
        let facts = folder.into_iter().chain(away).collect::<Vec<_>>().join("   ");
        text::shorten(&facts, width).into_owned()
    }

    /// Behind the name of a command that takes words, as long as none are there.
    fn what_may_follow(&self) -> Option<String> {
        let text = self.draft.text();
        let name = text.strip_prefix('/').filter(|_| self.is_command)?.strip_suffix(' ')?;
        if name.contains(char::is_whitespace) || self.draft.cursor() != text.len() {
            return None;
        }
        if let Some(custom) = self.custom.iter().find(|custom| custom.name == name) {
            let has_own = !custom.argument.is_empty();
            return Some(if has_own {
                text::prose(&custom.argument).into_owned()
            } else {
                "say more, or enter".into()
            });
        }
        commands::find(name)
            .map(|builtin| builtin.argument.to_owned())
            .filter(|argument| !argument.is_empty())
    }

    /// What can be written in the empty field, and at its end how to find everything else.
    fn draw_hint(&mut self, screen: &mut Screen, place: &Place, row: usize, is_start: bool) {
        let agent = self.shown_agent.as_deref().and_then(|id| self.agents.get(id));
        let agent = agent.map(|agent| text::exact(&agent.name).into_owned());
        let is_search = self.menu.as_ref().is_some_and(|menu| menu.title().is_some());
        let hint = if is_search {
            "Type to search"
        } else if self.draft.is_own() {
            "Run a command outside the sandbox    esc back"
        } else if let Some(name) = &agent {
            &format!("Message {name}    esc back")
        } else if self.panel.is_some() {
            "Or ask for something else"
        } else if let Some(turn) = &self.turn {
            if turn.retry.is_some() { "Say more for when it goes on" } else { "Say more while it works" }
        } else if is_start || self.transcript.has_not_begun() {
            match &self.idea {
                Some(idea) => &format!("Try \"{idea}\""),
                None => "What should we work on?",
            }
        } else {
            self.next_prompt().unwrap_or("Ask a follow-up")
        };
        // The cursor stands before it, and not on it.
        let left = place.left + 1;
        let hint = text::shorten(hint, place.width.saturating_sub(1));
        let end = screen.put(left, row, place.right, &hint, SOFT.on(Paper::Field));
        if let Some(at) = hint.find("esc back") {
            let from = left + text::width(&hint[..at]);
            let cols = from..from + "esc back".len();
            screen.areas.push(Area::new(row, cols, Hit::Key(Code::Escape.into())));
        }
        // On the first screen they have a row of their own.
        if is_search || self.draft.is_own() || agent.is_some() || is_start {
            return;
        }
        let mut right = place.right.saturating_sub(2);
        if self.count_in_line() > 0 {
            // Nothing is nearer now than what waits right above.
            let now = self.key_for_now();
            for (key, does, hit) in [(&*now, " now", NOW), ("↑", " change", Code::Up.into())] {
                let from = right.saturating_sub(text::width(key) + does.len());
                if from < end + 4 {
                    break;
                }
                let after = screen.put(from, row, right, key, ACCENT.bold().on(Paper::Field));
                screen.put(after, row, right, does, SOFT.on(Paper::Field));
                screen.areas.push(Area::new(row, from..right, Hit::Key(hit)));
                right = from.saturating_sub(4);
            }
            return;
        }
        if self.next_prompt().is_some() {
            let (key, does) = ("tab", " use it");
            let from = right.saturating_sub(key.len() + does.len());
            if from >= end + 2 {
                let after = screen.put(from, row, right, key, ACCENT.bold().on(Paper::Field));
                screen.put(after, row, right, does, SOFT.on(Paper::Field));
                screen.areas.push(Area::new(row, from..right, Hit::Key(Code::Tab.into())));
            }
            return;
        }
        for (key, does) in [("?", " help"), ("/", " commands"), ("@", " files")] {
            let from = right.saturating_sub(key.len() + does.len());
            if from < end + 4 {
                break;
            }
            let after = screen.put(from, row, right, key, ACCENT.bold().on(Paper::Field));
            screen.put(after, row, right, does, SOFT.on(Paper::Field));
            let letter = Key::new(Code::Char(key.chars().next().unwrap_or(' ')));
            screen.areas.push(Area::new(row, from..right, Hit::Key(letter)));
            right = from.saturating_sub(4);
        }
    }

    /// The attached pictures, side by side above the words. Gives the first row that is used.
    fn draw_pictures(&self, screen: &mut Screen, place: &Place, top: usize) -> usize {
        let pictures = self.draft.pictures();
        let rows = pictures.iter().map(|(_, _, rows)| *rows).max().unwrap_or(0);
        // The conversation keeps most of the window.
        if rows == 0 || top < rows + 12 {
            return top;
        }
        let first = top - rows - 1;
        let mut left = place.left;
        for (id, cols, rows) in pictures {
            if left + cols > place.right {
                break;
            }
            for (row, col) in (0..rows).flat_map(|row| (0..cols).map(move |col| (row, col))) {
                screen.put(
                    left + col,
                    first + row,
                    place.right,
                    &small::piece(row, col),
                    Style::ink(Ink::Ansi(id)),
                );
            }
            left += cols + 2;
        }
        first
    }

    /// The list stands over whatever is there: in the rows `below` the field when there is room, or else
    /// above the row `above`. So the field never moves.
    fn draw_menu(&self, screen: &mut Screen, place: &Place, above: usize, below: std::ops::Range<usize>) {
        let Some(menu) = self.menu.as_ref().filter(|_| self.list_has_keyboard()) else { return };
        // By the window alone: it never changes sides while it gets shorter.
        let is_below = LEAST_ROWS + 1 < below.len();
        let room = if is_below { below.len() - 1 } else { above };
        // The title and the keys, each with a blank row, where there is room for them. What completes a word in a
        // sentence has neither: there Tab and Enter mean what they mean everywhere.
        let has_title = menu.title().is_some() && MOST_ROWS + 4 < room;
        let around = if has_title { 2 } else { 0 };
        let keys = if menu.is_search() { menu.rows_for_keys(room - around) } else { 0 };
        let most = if is_below || keys > 0 { room - around - keys } else { MOST_ROWS };
        let (rows, mark) = menu.rows(place.width.saturating_sub(2), most.min(MOST_ROWS));
        let (top, end) = if is_below {
            (below.start + 1, below.end)
        } else {
            (above.saturating_sub(rows.len() + around + keys + 1), above)
        };
        let skipped = if is_below { 0 } else { rows.len().saturating_sub(above) };
        for row in top.saturating_sub(1)..end {
            screen.paint(0, row, screen.cols(), TEXT);
            screen.areas.retain(|area| area.row != row);
        }
        if let Some(title) = menu.title().filter(|_| around > 0) {
            put_row(screen, place, top, &Line::new(&text::shorten(title, place.width), TEXT.bold()));
        }
        if keys > 0 {
            let choose = [("↑↓", "move"), ("enter", "choose"), ("esc", "back")];
            let words = choices::keys_of(&choose[if mark.is_some() { 0 } else { 2 }..], place.width);
            put_row(screen, place, top + around + rows.len() + keys - 1, &words);
        }
        let top = top + around;
        frame::put_rows(screen, place, top, rows.get(skipped..).unwrap_or_default());
        let first = menu.selected - mark.unwrap_or(menu.selected);
        for at in 0..rows.len().saturating_sub(skipped) {
            if mark.is_some() && first + skipped + at < menu.count() {
                let item = Hit::Item(first + skipped + at);
                screen.areas.push(Area::new(top + at, place.mark..place.right, item));
            }
        }
        if let Some(mark) = mark.and_then(|mark| mark.checked_sub(skipped)) {
            frame::choose(screen, place, top + mark, signs::CHOSEN);
        }
    }

    /// A question stands at the foot of the window, so that its answers are always in one place. What was said
    /// right before it stays in sight above.
    fn draw_asked(&mut self, screen: &mut Screen, place: &Place, bottom: usize) {
        let first = self.draw_header(screen, place);
        // The folder is said when nobody can see it, or when it is another one.
        self.questions.set_folder((first > 0).then(|| self.folder.clone()));
        self.questions.root.clone_from(&self.folder);
        let mut panel = self.question_panel(place, bottom.saturating_sub(first + 2));
        if self.questions.is_whole() || self.questions.hides() {
            // What somebody has to judge needs the rows more than what was said before it.
            panel = self.question_panel(place, bottom.saturating_sub(first));
        }
        let top = bottom.saturating_sub(panel.rows.len());
        self.draw_transcript(screen, place, first, top);
        self.draw_request(screen, place, first);
        // It is there to look something up, and must not call louder than the question.
        screen.fade(top);
        if let Some((col, row)) = panel.cursor {
            screen.cursor = Some(((place.left + col).min(screen.cols() - 1), top + row));
        }
        frame::put_rows(screen, place, top, &panel.rows);
        put_sign(screen, place, top, signs::QUESTION);
        screen.areas.extend(panel.areas.into_iter().map(|area| area.moved(place.left, top)));
        self.last_asked = panel.rows;
        // Once it is answered it waits for nobody, and its keys do nothing.
        if let Some(at) = panel.keys_at {
            self.last_asked[at] = Line::default();
        }
        if let Some(title) = self.last_asked.first_mut()
            && let Some(at) = title.text.find("Waiting for you")
        {
            *title = title.slice(0, at);
        }
    }

    /// One question of this step is answered, and the next one comes in a moment or not at all.
    pub(super) fn is_between(&self) -> bool {
        let is_new = self.answered_one.is_some_and(|at| self.now.saturating_sub(at) < BETWEEN_MS);
        is_new && self.questions.is_empty() && self.turn.is_some()
    }

    /// The answered question stays where it is until then, pale. Without it the prompt and the conversation would
    /// come back for a few frames between any two questions.
    fn draw_between(&mut self, screen: &mut Screen, place: &Place, bottom: usize) {
        let first = self.draw_header(screen, place);
        let top = bottom.saturating_sub(self.last_asked.len());
        self.draw_transcript(screen, place, first, top);
        self.draw_request(screen, place, first);
        frame::put_rows(screen, place, top, &self.last_asked);
        put_sign(screen, place, top, signs::QUESTION);
        screen.fade(bottom);
    }

    /// What the turn on the screen began with, in one row beside the face, when its first row is above the
    /// window. In a narrow window also how much of the answer is there.
    fn draw_request(&self, screen: &mut Screen, place: &Place, first: usize) {
        let (Some(spot), true) = (self.places.spots.first(), first > 0 && self.agent_list.is_none()) else {
            return;
        };
        // With the next prompt in sight nobody asks what the rows above it belong to.
        if self.places.spots.iter().any(|spot| self.transcript.is_prompt(spot.item)) {
            return;
        }
        let Some((request, parts)) = self.transcript.above(spot.item) else { return };
        let hint = format!("↑ {parts} more  pgup");
        let mut room = place.width;
        if parts > 0 && screen.cols() < NARROW {
            let from = place.right.saturating_sub(text::width(&hint));
            screen.put_hint(from, 2, place.right, &hint, SOFT, Code::PageUp.into());
            room = room.saturating_sub(text::width(&hint) + 2);
        }
        screen.put(place.left, 2, place.right, &text::shorten(&request, room), Style::ink(Ink::Past));
    }

    /// Somebody has scrolled up, so what is new comes below the window. While it works, the row that says so
    /// has "esc jump to latest".
    fn draw_way_down(&self, screen: &mut Screen, place: &Place, bottom: usize) {
        const DOWN: &str = "↓ end";
        let is_said = self.turn.is_some() && self.shown_agent.is_none();
        if is_said || !self.transcript.is_scrolled() || self.agent_list.is_some() || self.reading.is_some() {
            return;
        }
        let from = place.right.saturating_sub(text::width(DOWN));
        screen.put(from, bottom.saturating_sub(1), place.right, DOWN, SOFT);
        screen.areas.push(Area::new(bottom.saturating_sub(1), from..place.right, Hit::Newest));
    }

    /// The question in `height` rows: at least a little of the conversation stays above it.
    fn question_panel(&mut self, place: &Place, height: usize) -> question::Panel {
        self.questions.draw();
        self.tell_questions();
        let (mut below, mut cursor) = (self.sent_rows(place.width, height), None);
        let keyboard = self.questions.keyboard();
        if !self.draft.is_empty() || keyboard == Keyboard::NextWords {
            // What was typed meanwhile isn't lost, and isn't an answer. Its row is the one that is written in, and it
            // is as bright as the next letter is for it.
            let mut line = frame::label("Draft", SOFT);
            let sign = if self.draft.is_own() { "! " } else { "" };
            line.push(sign, WARN);
            let rows = self.draft.rows(place.width.saturating_sub(VERBS + sign.len()));
            let (mut col, mut row) = self.draft.place(&rows);
            // On a new line there is nothing to read yet, so the one before it stands there.
            while row > 0 && rows[row].line.text.trim().is_empty() {
                row -= 1;
                col = rows[row].line.width();
            }
            let is_written = keyboard.is_for_words();
            cursor = is_written.then_some(line.width() + col);
            line.push(&rows[row].line.text, if is_written { TEXT } else { SOFT });
            below.extend(below.is_empty().then(Line::default));
            below.push(line);
        }
        let mut panel = self.questions.rows(place.width, height.saturating_sub(below.len()));
        if cursor.is_some()
            && panel.keys_at.is_none()
            && let Some(line) = below.last_mut()
        {
            // No row names the keys, so how to get to the question stands in the place of the label.
            let mut keys = choices::keys_of(&[("↑", "answer")], VERBS);
            keys.push(&" ".repeat(VERBS.saturating_sub(keys.width())), SOFT);
            keys.push_line(&line.slice(VERBS, line.text.len()));
            *line = keys;
        }
        if let Some(col) = cursor {
            panel.cursor = Some((col, panel.rows.len() + below.len() - 1));
        }
        panel.rows.extend(below);
        panel
    }

    /// What was sent while this question stands there. The agent reads it after the answer, and nobody should wonder
    /// where their sentence went.
    fn sent_rows(&self, width: usize, height: usize) -> Vec<Line> {
        // In a low window what is asked needs every row.
        if height < choices::FOR_KEYS + 2 {
            return Vec::new();
        }
        // In a narrow window the words themselves matter more.
        let hint = if width < 60 { "" } else { "waits for your answer" };
        let (count, Some(sent)) = (self.on_its_way().count(), self.on_its_way().last()) else {
            return Vec::new();
        };
        let words = Words::of(&sent.parts.iter().collect::<Vec<_>>()).into_text();
        let words = if words.trim().is_empty() { "a picture" } else { &words };
        // Of a paste of megabytes only the beginning is seen.
        let end = words.char_indices().nth(1_000).map_or(words.len(), |(at, _)| at);
        let text = text::prose(&words[..end]).replace('\n', " ");
        let mut line = frame::label("Sent", SOFT);
        if count > 1 {
            line.push(&format!("{count} messages, the last: "), SOFT);
        }
        line.push(&text::shorten(&text, width.saturating_sub(line.width() + hint.len() + 2)), SOFT);
        line.push(&" ".repeat(width.saturating_sub(line.width() + hint.len())), SOFT);
        line.push(hint, SOFT);
        vec![Line::default(), line]
    }

    /// What is happening, for how long, and how to stop it. The mark beats when the model
    /// sends something, and only then.
    fn draw_now(&self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        // A blank row stands below it, where there is room.
        let air = usize::from(screen.rows() >= LOW);
        let Some(row) = bottom.checked_sub(1 + air) else { return 0 };
        if let Some(said) = self.passing().filter(|_| !self.is_busy()) {
            let none = Line::default();
            let mut rows = Vec::new();
            wrap(&said, place.width, &none, &none, &mut rows);
            rows.truncate(4);
            let top = row.saturating_sub(rows.len() - 1);
            for (at, line) in rows.iter().enumerate() {
                screen.put_line(place.left, top + at, place.right, line);
            }
            return top;
        }
        let agent = self.agent_in_view();
        let own = self.own.last().filter(|_| agent.is_none());
        let mut command = Line::default();
        let ((what, since), heard) = match (agent, own, &self.turn) {
            (None, Some(own), _) => {
                let what = if own.is_stopping { "Stopping" } else { "Running" };
                // The clock and the keys that end it stand beside it.
                let verb = if place.width < 70 { what.len() + 1 } else { VERBS };
                let room = place.width.saturating_sub(verb + if place.width < 60 { 24 } else { 49 }).max(8);
                command = Line::new(&" ".repeat(verb - what.len()), TEXT);
                command.push(&text::shorten(&one_line(&own.command), room), TEXT);
                ((what.to_owned(), Some(own.since)), own.heard)
            }
            (Some(agent), ..) if agent.ended.is_none() => {
                (self.state(Some(&agent.id), agent.started, agent.heard), agent.heard)
            }
            (None, None, Some(turn)) => (self.doing(turn), turn.heard),
            // Asked for between two prompts, it belongs to no turn.
            (None, None, None) if self.waits.summarises_since().is_some() => {
                let since = self.waits.summarises_since();
                ((waiting::SUMMARISING.to_owned(), since), self.now)
            }
            // Nothing is said here when nothing goes on.
            _ => return bottom,
        };
        let steady = own.is_none().then_some(&self.steady);
        let what = steady.and_then(|steady| steady.word()).map_or(what, str::to_owned);
        let alive = self.options.still || self.now.saturating_sub(heard) < BEAT_MS;
        put_sign(screen, place, row, if alive { signs::ALIVE } else { signs::SILENT });

        let mut line = Line::new(&text::shorten(&what, place.width), ACCENT.bold());
        line.push_line(&command);
        if let Some(since) = since {
            let gap = if what.ends_with(" for") { " " } else { "    " };
            line.push(&format!("{gap}{}", format::elapsed(self.now.saturating_sub(since))), SOFT);
        }
        let mut end = screen.put_line(place.left, row, place.right, &line);
        let back = Key { ctrl: true, ..Key::new(Code::Char('b')) };
        let escape = match agent {
            Some(_) => " back",
            None if self.transcript.is_scrolled() => " jump to latest",
            None => " stop",
        };
        let more = match own {
            Some(_) => Some(("ctrl+b", " background", back)),
            None => self.waits_to_retry().then(|| ("enter", " retry now", Code::Enter.into())),
        };
        // Over the list of agents they do something else, and the last row says what.
        let keys = [("esc", escape, Code::Escape.into())].into_iter().chain(more);
        for (name, does, key) in keys.filter(|_| self.agent_list.is_none()) {
            if end + GAP.len() + 1 + name.len() + does.len() > place.right {
                break;
            }
            let from = end + GAP.len() + 1;
            let after = screen.put(from, row, place.right, name, ACCENT.bold());
            end = screen.put(after, row, place.right, does, SOFT);
            screen.areas.push(Area::new(row, from..end, Hit::Key(key)));
        }
        // The blank row below is there anyway, so nothing moves when a tip comes or goes.
        if air > 0
            && let Some((label, words)) = self.tip_in_view()
        {
            let mut tip = Line::new(&text::shorten(label, 20), SOFT);
            tip.push(&format!("   {words}"), SOFT);
            if tip.width() <= place.width {
                screen.put_line(place.left, row + 1, place.right, &tip);
                self.tip_is_there.set(true);
            }
        }
        // Behind the clock and the keys, so that those never move while it writes. Less than this says nothing.
        let from = end + GAP.len() + 1;
        let room = place.right.saturating_sub(from);
        if let Some(thought) = steady.and_then(|one| one.sentence()).filter(|_| room >= LEAST_THOUGHT) {
            screen.put(from, row, place.right, &text::shorten_words(thought, room), SOFT.italic());
        }
        row
    }

    /// What goes on round after round, for as long as it does or could.
    fn draw_goal(&self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        let air = usize::from(screen.rows() >= LOW);
        let Some(row) = bottom.checked_sub(1 + air).filter(|row| *row > 2) else { return bottom };
        let goal = self.goals.row(self.now, place.width).filter(|_| self.shown_agent.is_none());
        let Some(goal) = goal else { return bottom };
        screen.put_line(place.left, row, place.right, &goal);
        row
    }

    /// Somebody pays on a page, and the prompt goes out by itself after that.
    fn draw_waiting(&self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        let air = usize::from(screen.rows() >= LOW);
        let Some(row) = bottom.checked_sub(1 + air).filter(|row| *row > 2) else { return bottom };
        let Some((left, page)) = self.waits_for_money() else { return bottom };
        put_sign(screen, place, row, signs::ALIVE);
        let end = screen.put_line(place.left, row, place.right, &payer::waiting(left));
        if end + 21 <= place.right {
            let after = screen.put(end + 4, row, place.right, "esc", ACCENT.bold());
            screen.put(after, row, place.right, " stops waiting", SOFT);
            screen.areas.push(Area::new(row, end + 4..after + 14, Hit::Key(Code::Escape.into())));
        }
        let page = Line::new(&text::shorten(page, place.width), TEXT.underline());
        screen.put_line(place.left, row - 1, place.right, &page);
        row - 1
    }

    /// The row above the prompt says what goes on.
    fn is_busy(&self) -> bool {
        self.is_at_work() || self.shown_agent.is_none() && !self.own.is_empty()
    }

    fn keep_steady(&mut self) {
        let what = match (self.agent_in_view(), &self.turn) {
            (Some(agent), _) if agent.ended.is_none() => {
                self.state(Some(&agent.id), agent.started, agent.heard).0
            }
            (None, Some(turn)) => self.doing(turn).0,
            _ => String::new(),
        };
        let thought = self.transcript.thought();
        self.steady.see(self.shown_agent.as_deref(), &what, thought, self.now);
    }

    fn doing(&self, turn: &Turn) -> (String, Option<u64>) {
        if let Some(retry) = turn.retry.as_ref().filter(|retry| retry.at > self.now) {
            // Rounded up, as every countdown: at 0 it happens.
            let wait = format::elapsed((retry.at.saturating_sub(self.now) + 999).max(1_000));
            let count =
                if retry.of > 0 { format!(", {} of {}", retry.attempt, retry.of) } else { String::new() };
            let why = if retry.is_offline { "Offline. " } else { "" };
            return (format!("{why}Trying again in {wait}{count}"), None);
        }
        if turn.is_stopping {
            return ("Stopping".to_owned(), Some(turn.since));
        }
        // No event says that a try has begun. Once its time has come, the silence is its own.
        self.state(None, turn.since, turn.retry.as_ref().map_or(turn.heard, |retry| retry.at))
    }

    /// While somebody is asked, the time is theirs and not that of the turn.
    fn rest_the_clock(&mut self) {
        if !self.questions.is_empty() {
            self.asked_since.get_or_insert(self.now);
        } else if let Some(since) = self.asked_since.take()
            && let Some(turn) = &mut self.turn
        {
            let waited = self.now.saturating_sub(since);
            self.waits.rest(waited);
            (turn.since, turn.heard) = (turn.since + waited, (turn.heard + waited).min(self.now));
        }
    }

    /// The agent whose conversation is on screen.
    fn agent_in_view(&self) -> Option<&Agent> {
        self.shown_agent.as_deref().and_then(|id| self.agents.find(id))
    }

    /// What this agent is at, or what it waits for, and since when.
    fn state(&self, who: Option<&str>, since: u64, heard: u64) -> (String, Option<u64>) {
        if let Some((what, since)) = self.waits.of(who, self.now) {
            return (what, Some(since));
        }
        let called = self.turn.as_ref().filter(|_| who.is_none()).and_then(|turn| turn.silent.as_ref());
        if let Some((provider, is_connecting)) = called {
            let provider = text::exact(provider);
            let what = match is_connecting {
                true => format!("Connecting to {provider} for"),
                false => format!("Sent to {provider}, nothing back for"),
            };
            return (what, Some(heard));
        }
        let silent = self.now.saturating_sub(heard) >= SILENCE_MS;
        let (what, since) = match self.transcript.doing() {
            Doing::Working => ("Working", since),
            _ if silent => ("Nothing from the model for", heard),
            Doing::Writing => ("Writing", since),
            Doing::Thinking => ("Thinking", since),
        };
        (what.to_owned(), Some(since))
    }

    fn draw_transcript(&mut self, screen: &mut Screen, place: &Place, first: usize, bottom: usize) {
        self.go_on_selecting();
        self.places.spots.clear();
        self.places.transcript = (first, 0);
        (self.places.left, self.places.width) = (place.left, place.width);
        // One blank row stays below it.
        let Some(height) = bottom.checked_sub(first + 1).filter(|height| *height > 0) else { return };
        if self.agent_list.is_some() {
            return self.draw_agents(screen, place, first, height);
        }
        let (armed, keyboard) = (self.panel_takes_keys(), self.keyboard_of_panel());
        if let Some(Panel { what: What::Takeover(_, Some(shown)), .. }) = &mut self.panel {
            return frame::put_rows(screen, place, first, &shown.rows(place.width, height));
        }
        if let Some(Panel { what: What::Takeover(offer, None), selected, .. }) = &self.panel {
            let (mut rows, mark) = takeover::rows(offer, *selected, armed, self.now, place.width);
            let keys = keyboard.keys(("choose", "start fresh"), "send what you wrote", armed, place.width);
            choices::end(&mut rows, keys, height);
            let top = frame::card(screen, place, first + height, (rows, mark), (*selected, 3));
            return put_sign(screen, place, top, signs::QUESTION);
        }
        let is_start = self.transcript.has_not_begun();
        if self.transcript.is_empty() {
            if let Some(agent) = self.agent_in_view() {
                let task = text::prose(&agent.task).replace('\n', " ");
                let row = ledger("Task", SOFT, &task, TEXT, &Line::default(), place.width);
                screen.put_line(place.left, first + height - 1, place.right, &row);
            } else {
                self.draw_name(screen, place, first, first + height);
            }
            return;
        }
        self.places.transcript.1 = height;
        let is_scrolled = self.transcript.is_scrolled();
        let mut view = Reader {
            now: self.now,
            still: self.options.still,
            marked: self.reading.as_ref().map(|reading| reading.item),
            wanted: self.reading.as_ref().map_or("", |reading| reading.wanted.as_str()),
            place: self.reading.as_ref().and_then(|reading| reading.place),
            selected: None,
        };
        self.transcript.at_time(self.now);
        self.transcript.holds = !self.is_inline && (self.turn.is_some() || !self.own.is_empty());
        let rows = self.transcript.view(place.width, height);
        // It begins at the top as on a page. In the terminal's own scrollback it stands next to the prompt.
        let top = first + if self.is_inline { height - rows.len() } else { 0 };
        self.places.transcript = (top, rows.len());
        self.places.spots = rows.iter().map(|row| Point { item: row.item, row: row.row, col: 0 }).collect();
        view.selected = self.selecting.marked(&self.places, is_scrolled);
        conversation::draw(screen, place, top, &rows, &view);
        if is_start && self.is_inline {
            self.draw_name(screen, place, 0, top.saturating_sub(1));
        }
    }

    /// The name and the folder while something else than the first prompt is asked, and in the terminal's own
    /// scrollback.
    fn draw_name(&self, screen: &mut Screen, place: &Place, first: usize, end: usize) {
        let rows = self.start(Vec::new()).head(place.width);
        if first > 0 || rows.len() > end {
            return;
        }
        let top = if self.is_inline { end - rows.len() } else { usize::from(rows.len() < end) };
        frame::put_rows(screen, place, top, &rows);
    }
}
