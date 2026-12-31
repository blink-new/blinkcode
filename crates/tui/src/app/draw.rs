//! From the state to a frame.

use blinkcode_protocol::event::{Todo, TodoStatus};

use super::*;
use crate::{
    areas::Hit,
    quiet::QUIET_MS,
    search,
    style::{GOOD, Ink, OWN, Paper},
    transcript::{MOMENT_MS, Moment, Row, counted, ledger, one_line, step_rows},
};

impl App {
    /// Draw the state a moment later, when an open question takes answers.
    pub fn settle_for_picture(&mut self, screen: &mut Screen) {
        self.draw(screen);
        self.shown_at(self.now.saturating_sub(QUIET_MS));
        self.set_time(self.now);
        self.draw(screen);
    }

    /// What will not change any more, drawn for the terminal's own scrollback. Everything, when
    /// the session `is_over`.
    pub fn settled(&mut self, cols: usize, is_over: bool) -> Option<Screen> {
        let place = Place::new(cols, self.look.text_width.unwrap_or(MAX_TEXT).max(20));
        if place.width == 0 {
            return None;
        }
        let works = self.turn.is_some();
        let mut transcript = std::mem::take(&mut self.transcript);
        let rows = transcript.take_settled(place.width, works, is_over);
        let screen = (!rows.is_empty()).then(|| {
            let mut screen = Screen::new(cols, rows.len());
            let view = View { now: self.now, still: true, marked: None, wanted: "", selected: None };
            draw_conversation(&mut screen, &place, 0, &rows, &view);
            screen
        });
        self.transcript = transcript;
        screen
    }

    /// Draw the whole frame. The caller sends it to the terminal and then calls [`Self::shown`].
    pub fn draw(&mut self, screen: &mut Screen) {
        screen.clear();
        let place = Place::new(screen.cols(), self.look.text_width.unwrap_or(MAX_TEXT).max(20));
        if place.width == 0 || screen.rows() == 0 {
            return;
        }
        if self.is_searching() {
            self.go_on_searching();
        }
        let is_free = self.questions.is_empty();
        if let Some(panel) = &mut self.panel {
            // The offer stands where the conversation is, and the others where the prompt is.
            panel.in_frame = is_free
                && (!matches!(panel.what, What::Takeover(..)) || self.agent_list.is_none())
                && !matches!(panel.what, What::Takeover(_, Some(_)));
        }
        let mut bottom = self.draw_own_lines(screen, &place);
        bottom = self.draw_meter(screen, &place, bottom);
        let count = self.panel.as_ref().map_or(0, |panel| panel.what.count());
        bottom = match &self.panel {
            _ if !self.questions.is_empty() => self.draw_question(screen, &place, bottom),
            Some(Panel { what: What::Undo(plan), selected, .. }) => {
                let height = bottom.saturating_sub(5);
                let rows = undo::rows(plan, *selected, self.panel_is_armed(), place.width, height);
                draw_rows(screen, &place, bottom, rows, (*selected, count))
            }
            Some(Panel { what: What::Trust(question), selected, .. }) => {
                let height = bottom.saturating_sub(5);
                let rows = question.rows(*selected, self.panel_is_armed(), place.width, height);
                draw_rows(screen, &place, bottom, rows, (*selected, count))
            }
            Some(Panel { what: What::Payer(question), selected, .. }) => {
                let rows = question.rows(*selected, self.panel_is_armed(), place.width);
                draw_rows(screen, &place, bottom, rows, (*selected, count))
            }
            Some(Panel { what: What::Server(server, scroll), selected, .. }) => {
                let height = bottom.saturating_sub(5);
                let rows = server.rows(*selected, *scroll, self.panel_is_armed(), place.width, height);
                draw_rows(screen, &place, bottom, rows, (*selected, count))
            }
            _ if self.agent_list.is_some() => self.draw_agent_filter(screen, &place, bottom),
            _ if self.reading.is_some() => self.draw_reading(screen, &place, bottom),
            _ => self.draw_prompt(screen, &place, bottom),
        };
        bottom = self.draw_rule(screen, &place, bottom);
        let above_rule = bottom;
        if !self.queue.is_empty() {
            bottom = self.draw_queue(screen, &place, bottom.saturating_sub(1));
        }
        bottom = self.draw_steps(screen, &place, bottom);
        bottom = self.draw_now(screen, &place, bottom);
        self.draw_transcript(screen, &place, bottom);
        self.draw_menu(screen, &place, above_rule);
        self.places.areas.clone_from(&screen.areas);
        self.draw_pointer(screen);
    }

    /// The person's own lines stand at the very bottom, when there is room for them.
    fn draw_own_lines(&self, screen: &mut Screen, place: &Place) -> usize {
        let count = self.own_lines.len();
        if count == 0 || screen.rows() < 16 + count {
            return screen.rows();
        }
        let top = screen.rows() - count - 1;
        for (at, line) in self.own_lines.iter().enumerate() {
            screen.put_line(place.left, top + at, place.right, line);
        }
        // The line of the meter keeps its place right above, without the blank row between.
        top + 1
    }

    fn draw_meter(&self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        let Some(row) = bottom.checked_sub(if bottom > 16 { 2 } else { 1 }) else { return 0 };
        // Whoever looks at an agent wants to know what that one runs on and used.
        let agent = self.agent_in_view();
        let (meter, model) = agent.map_or((&self.meter, &self.model), |agent| (&agent.meter, &agent.model));
        let effort = self.effort.filter(|_| agent.is_none());
        // Better nothing than a mode that turns out to be another.
        let mode = if self.mode_is_known { mode_name(self.mode) } else { "" };
        let mut left = Line::new(mode, mode_style(self.mode));
        // An amount that is cut off is a wrong amount, so all others make room for it.
        let most = place.width.saturating_sub(meter.line(0).width() + 3);
        let model = text::exact(model.rsplit('/').next().unwrap_or(model));
        left.push("   ", TEXT);
        left.push(&text::shorten(&model, most.saturating_sub(left.width())), TEXT);
        let agents = self.agents.running();
        let agents = if agents > 0 { format::plural(agents, "agent", "agents") } else { String::new() };
        let effort = effort.map(|effort| format!(" {}", effort_name(effort))).unwrap_or_default();
        let model_width = left.width() - text::width(mode) - 3;
        let (mut effort_name, mut agents_at, mut pull_at) = (String::new(), None, None);
        let walls = if self.has_no_sandbox { "no sandbox".to_owned() } else { String::new() };
        let pull = self.pull_request.as_ref().filter(|_| agent.is_none());
        let (pull, how) = pull.map(PullRequest::in_short).unwrap_or_default();
        let parts =
            [("", effort, SOFT, 0), ("   ", walls, SOFT, 1), ("   ", agents, TEXT, 2), ("   ", pull, how, 3)];
        for (gap, words, style, which) in parts {
            if words.is_empty() || left.width() + gap.len() + words.len() > most {
                continue;
            }
            left.push(gap, TEXT);
            let from = left.width();
            left.push(&words, style);
            match which {
                0 => effort_name = words,
                2 => agents_at = Some(from..left.width()),
                3 => pull_at = Some(from..left.width()),
                _ => {}
            }
        }
        let room = place.width.saturating_sub(left.width() + 3);
        let right = meter.line(room);
        let end = screen.put_line(place.left, row, place.right, &left);
        let mode = text::width(mode);
        let model = mode + 3..mode + 3 + model_width;
        let mut parts = vec![(0..mode, Hit::List("/mode ")), (model.clone(), Hit::List("/model "))];
        parts.extend(
            (!effort_name.is_empty())
                .then(|| (model.end + 1..model.end + effort_name.len(), Hit::List("/effort "))),
        );
        parts.extend(agents_at.map(|cols| (cols, Hit::Agents)));
        let address = self.pull_request.as_ref().map(|pull| Hit::Address(pull.url.clone()));
        parts.extend(pull_at.zip(address));
        // An agent has its own model, and nothing of it can be changed from here.
        for (cols, hit) in parts.into_iter().filter(|(_, hit)| agent.is_none() || *hit == Hit::Agents) {
            screen.areas.push(Area::new(row, place.left + cols.start..place.left + cols.end, hit));
        }
        let start = (place.right.saturating_sub(right.width())).max(end + 1);
        screen.put_line(start, row, place.right, &right);
        row
    }

    /// Typing narrows the list down.
    fn draw_agent_filter(&mut self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        let Some(list) = &mut self.agent_list else { return bottom };
        let row = bottom.saturating_sub(2);
        let rows = list.filter.rows(place.width);
        let (col, at) = list.filter.place(&rows);
        if list.filter.is_empty() {
            let keys = "Type to filter   ↑↓ move   enter open   ctrl+x stop   esc back";
            screen.put(place.left, row, place.right, &text::shorten(keys, place.width), SOFT);
        } else {
            screen.put_line(place.left, row, place.right, &rows[at].line);
        }
        screen.put(place.mark, row, place.left, "›", ACCENT);
        screen.cursor = Some(((place.left + col).min(screen.cols() - 1), row));
        row
    }

    /// Prompts for after this turn, over the line, where they were typed.
    fn draw_queue(&self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        const MOST: usize = 3;
        let shown = self.queue.len().min(MOST).min(bottom / 4);
        let mut row = bottom;
        for (at, queued) in self.queue.iter().enumerate().rev().take(shown) {
            row -= 1;
            let mut line = Line::new(&format!("{:<VERBS$}", if at == 0 { "Next" } else { "Then" }), SOFT);
            let text = text::prose(&queued.for_editor()).replace('\n', " ");
            let hint = if at + 1 == self.queue.len() { "up takes it back" } else { "" };
            line.push(&text::shorten(&text, place.width.saturating_sub(VERBS + hint.len() + 2)), TEXT);
            line.push(&" ".repeat(place.width.saturating_sub(line.width() + hint.len())), TEXT);
            line.push(hint, SOFT);
            screen.put_line(place.left, row, place.right, &line);
            if !hint.is_empty() {
                let cols = place.right.saturating_sub(hint.len())..place.right;
                screen.areas.push(Area::new(row, cols, Hit::Key(Code::Up.into())));
            }
        }
        row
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

    fn draw_prompt(&mut self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        let rows = self.draft.rows(place.width);
        let (col, row) = self.draft.place(&rows);
        // Long prompts scroll inside their part of the screen, with the cursor in view.
        let limit = (screen.rows() / 3).max(1);
        let count = rows.len().min(limit);
        let skipped = (row + 1).saturating_sub(count).min(rows.len() - count);
        let top = bottom.saturating_sub(count + 1);
        if self.draft.is_own() {
            // Where it runs and what can't be seen of it are known before Enter.
            let folder = self.command_folder.as_ref().map(|folder| {
                let folder = text::exact(&folder.display().to_string()).into_owned();
                format!("Runs in {}", text::shorten_middle(&folder, place.width.saturating_sub(10)))
            });
            let away = rows.len() - count;
            let away = (away > 0).then(|| format!("{away} more rows of it are above or below"));
            let facts = folder.into_iter().chain(away).collect::<Vec<_>>().join("   ");
            screen.put(
                place.left,
                bottom.saturating_sub(1),
                place.right,
                &text::shorten(&facts, place.width),
                WARN,
            );
        }
        for (at, row) in rows.iter().skip(skipped).take(count).enumerate() {
            screen.put_line(place.left, top + at, place.right, &row.line);
        }
        if self.draft.is_empty() {
            let agent = self
                .shown_agent
                .as_deref()
                .and_then(|id| self.agents.get(id))
                .map(|agent| agent.name.clone());
            let hint = if self.draft.is_own() {
                "A command of your own, outside the sandbox. esc goes back"
            } else if let Some(name) = &agent {
                &format!("Tell {} something, esc goes back", text::exact(name))
            } else if self.panel.is_some() {
                "Or ask for something else"
            } else if self.turn.is_some() {
                "Say more while it works"
            } else {
                "Ask for anything, / for commands, ? for help"
            };
            let hint = text::shorten(hint, place.width);
            screen.put(place.left, top, place.right, &hint, SOFT);
            if let Some(at) = hint.find("esc goes back") {
                let from = place.left + text::width(&hint[..at]);
                let cols = from..from + "esc goes back".len();
                screen.areas.push(Area::new(top, cols, Hit::Key(Code::Escape.into())));
            }
        }
        // Only the place that has the keyboard carries the accent.
        let has_keyboard = self.panel.is_none() || !self.draft.is_empty();
        let (sign, style) = if self.draft.is_own() { ("!", OWN) } else { ("›", ACCENT) };
        screen.put(place.mark, top, place.left, sign, if has_keyboard { style } else { FAINT });
        self.places.prompt = (top, count, place.left);
        self.places.prompt_skipped = skipped;
        let above = self.draw_pictures(screen, place, top);
        screen.cursor = Some(((place.left + col).min(screen.cols() - 1), top + row - skipped));
        above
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

    /// The list stands over the conversation, above the line, so the prompt never moves.
    fn draw_menu(&self, screen: &mut Screen, place: &Place, bottom: usize) {
        let Some(menu) = self.menu.as_ref().filter(|_| self.questions.is_empty()) else { return };
        let (rows, mark) = menu.rows(place.width);
        let top = bottom.saturating_sub(rows.len() + 1);
        let skipped = rows.len().saturating_sub(bottom);
        for row in top.saturating_sub(1)..bottom {
            screen.paint(0, row, screen.cols(), TEXT);
        }
        for (at, line) in rows.iter().skip(skipped).enumerate() {
            screen.put_line(place.left, top + at, place.right, line);
        }
        let first = menu.selected - mark.unwrap_or(menu.selected);
        for at in 0..rows.len().saturating_sub(skipped) {
            // What is under the list can't be clicked through it.
            screen.areas.retain(|area| area.row != top + at);
            if mark.is_some() && first + skipped + at < menu.count() {
                let item = Hit::Item(first + skipped + at);
                screen.areas.push(Area::new(top + at, place.mark..place.right, item));
            }
        }
        if let Some(mark) = mark.and_then(|mark| mark.checked_sub(skipped)) {
            screen.put(place.mark, top + mark, place.left, menu::MARK.0, menu::MARK.1);
        }
    }

    fn draw_question(&mut self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        self.questions.draw();
        // The rule, the line above it and at least a little of the conversation stay.
        let height = bottom.saturating_sub(if screen.rows() > 24 { 6 } else { 3 });
        let mut panel = self.questions.rows(place.width, height.saturating_sub(2));
        if !self.draft.is_empty() {
            // What was typed meanwhile isn't lost, and isn't an answer.
            let draft = text::prose(&self.draft.full_text()).replace('\n', " ");
            let mut line = Line::new(&format!("{:<VERBS$}", "Draft"), SOFT);
            let sign = if self.draft.is_own() { "! " } else { "" };
            line.push(sign, OWN);
            line.push(&text::shorten(&draft, place.width.saturating_sub(VERBS + sign.len())), TEXT);
            panel.rows.extend([Line::default(), line]);
        }
        let top = bottom.saturating_sub(panel.rows.len() + 1);
        if let Some((col, row)) = panel.cursor {
            screen.cursor = Some(((place.left + col).min(screen.cols() - 1), top + row));
        }
        for (at, line) in panel.rows.iter().enumerate() {
            screen.put_line(place.left, top + at, place.right, line);
        }
        if let Some(mark) = panel.mark {
            screen.put(place.mark, top + mark, place.left, question::MARK.0, question::MARK.1);
        }
        screen.areas.extend(panel.areas.into_iter().map(|area| area.moved(place.left, top)));
        top
    }

    fn draw_rule(&self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        let Some(row) = bottom.checked_sub(if bottom > 12 { 2 } else { 1 }) else { return 0 };
        let row = self.draw_waiting(screen, place, row);
        let width = place.right - place.mark;
        let agent = self.agent_in_view();
        let meter = agent.map_or(&self.meter, |agent| &agent.meter);
        screen.put_line(place.mark, row, place.right, &meter.rule(width));
        row
    }

    /// What is happening, for how long, and how to stop it. The mark beats when the model
    /// sends something, and only then.
    fn draw_now(&self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        let Some(row) = bottom.checked_sub(if bottom > 12 { 2 } else { 1 }) else { return 0 };
        if let Some((said, _)) = self.said.as_ref().filter(|(_, until)| *until > self.now) {
            let none = Line::default();
            let mut rows = Vec::new();
            wrap(&Line::new(&text::prose(said), SOFT), place.width, &none, &none, &mut rows);
            rows.truncate(4);
            let top = row.saturating_sub(rows.len() - 1);
            for (at, line) in rows.iter().enumerate() {
                screen.put_line(place.left, top + at, place.right, line);
            }
            return top;
        }
        let agent = self.agent_in_view();
        let asks = !self.questions.is_empty();
        let own = self.own.last().filter(|_| agent.is_none());
        let (state, heard) = match (agent, own, &self.turn) {
            (None, Some(own), _) => {
                let what = if own.is_stopping { "Stopping" } else { "Running" };
                // The clock and the keys that end it stand beside it.
                let room = place.width.saturating_sub(if place.width < 70 { 32 } else { 60 }).max(8);
                let command = one_line(&own.command);
                let command = text::shorten(&command, room);
                ((format!("{what} {command}"), Some(own.since)), own.heard)
            }
            (Some(agent), ..) if agent.ended.is_none() => {
                (self.state(agent.started, agent.heard), agent.heard)
            }
            (None, None, Some(turn)) => (self.doing(turn), turn.heard),
            // A row less than while it works: nothing is said here when nothing goes on.
            _ if !asks => return row,
            _ => ((String::new(), None), 0),
        };
        let (what, since) = if asks { ("Waiting for you".to_owned(), None) } else { state };
        let alive = asks || self.options.still || self.now.saturating_sub(heard) < BEAT_MS;
        screen.put(place.mark, row, place.left, "▍", if alive { ACCENT } else { FAINT });

        // How to go on matters more than the end of a long reason.
        let keys = if self.waits_to_retry() && place.width > 60 { 34 } else { 0 };
        let mut line = Line::new(&text::shorten(&what, place.width - keys), TEXT);
        if let Some(since) = since {
            line.push(&format!("  {}", format::elapsed(self.now.saturating_sub(since))), SOFT);
            if self.tokens_this_turn > 0 && agent.is_none() && own.is_none() {
                line.push(&format!("  {} tokens written", format::count(self.tokens_this_turn)), SOFT);
            }
        }
        let end = screen.put_line(place.left, row, place.right, &line);
        let hint = match agent {
            Some(_) => "esc goes back",
            None if self.transcript.is_scrolled() => "esc to the newest",
            None => "esc to stop",
        };
        let hint_at = place.right.saturating_sub(hint.len());
        if !asks && hint_at > end + 2 {
            screen.put_hint(hint_at, row, place.right, hint, Code::Escape.into());
            let other = if own.is_some() {
                let key = Key { ctrl: true, ..Key::new(Code::Char('b')) };
                Some(("ctrl+b to the background   ", key))
            } else {
                self.waits_to_retry().then(|| ("enter to try now   ", Code::Enter.into()))
            };
            if let Some((other, key)) = other.filter(|(other, _)| hint_at > end + 2 + other.len()) {
                screen.put_hint(hint_at - other.len(), row, hint_at, other.trim_end(), key);
            }
        }
        row
    }

    /// The address stays while money is waited for: over SSH a person has to copy it. Returns the
    /// row above.
    fn draw_waiting(&self, screen: &mut Screen, place: &Place, row: usize) -> usize {
        let Some((left, page)) = self.waits_for_money().filter(|_| row > 2) else { return row };
        screen.put(place.mark, row, place.left, "▍", ACCENT);
        let end = screen.put_line(place.left, row, place.right, &payer::waiting(left));
        let hint = "esc stops waiting";
        let hint_at = place.right.saturating_sub(hint.len());
        if hint_at > end + 2 {
            screen.put(hint_at, row, place.right, hint, SOFT);
        }
        let page = Line::new(&text::shorten(page, place.width), TEXT.underline());
        screen.put_line(place.left, row - 1, place.right, &page);
        row - 2
    }

    fn doing(&self, turn: &Turn) -> (String, Option<u64>) {
        if let Some(retry) = turn.retry.as_ref().filter(|retry| retry.at > self.now) {
            // Rounded up, as every countdown: at 0 it happens.
            let wait = format::elapsed((retry.at.saturating_sub(self.now) + 999).max(1_000));
            let reason = text::exact(&retry.reason);
            return (format!("Trying again in {wait}, {} of {}: {reason}", retry.attempt, retry.of), None);
        }
        if turn.is_stopping {
            return ("Stopping".to_owned(), Some(turn.since));
        }
        // No event says that a try has begun. Once its time has come, the silence is its own.
        self.state(turn.since, turn.retry.as_ref().map_or(turn.heard, |retry| retry.at))
    }

    /// The agent whose conversation is on screen.
    fn agent_in_view(&self) -> Option<&Agent> {
        self.shown_agent.as_deref().and_then(|id| self.agents.find(id))
    }

    /// What the conversation on screen is at, and since when.
    fn state(&self, since: u64, heard: u64) -> (String, Option<u64>) {
        let silent = self.now.saturating_sub(heard) >= SILENCE_MS;
        let (what, since) = match self.transcript.doing() {
            Doing::Working => ("Working", since),
            _ if silent => ("Nothing from the model for", heard),
            Doing::Writing => ("Writing", since),
            Doing::Thinking => ("Thinking", since),
        };
        (what.to_owned(), Some(since))
    }

    fn draw_transcript(&mut self, screen: &mut Screen, place: &Place, bottom: usize) {
        self.go_on_selecting();
        self.places.spots.clear();
        (self.places.left, self.places.width) = (place.left, place.width);
        let Some(height) = bottom.checked_sub(1).filter(|height| *height > 0) else { return };
        if self.agent_list.is_some() {
            return self.draw_agents(screen, place, height);
        }
        let armed = self.panel_is_armed() && self.draft.is_empty();
        if let Some(Panel { what: What::Takeover(_, Some(shown)), .. }) = &mut self.panel {
            for (at, line) in shown.rows(place.width, height).iter().enumerate() {
                screen.put_line(place.left, at, place.right, line);
            }
            return;
        }
        if let Some(Panel { what: What::Takeover(offer, None), selected, .. }) = &self.panel {
            let (rows, mark) = takeover::rows(offer, *selected, armed, self.now, place.width);
            let top = height.saturating_sub(rows.len());
            screen.put(place.mark, top, place.left, takeover::MARK.0, takeover::MARK.1);
            draw_rows(screen, place, height + 1, (rows, mark), (*selected, 3));
            return;
        }
        let mut is_welcome = self.transcript.has_not_begun();
        if self.transcript.is_empty() {
            if let Some(agent) = self.agent_in_view() {
                let task = text::prose(&agent.task).replace('\n', " ");
                let row = ledger("Task", SOFT, &task, TEXT, &Line::default(), place.width);
                screen.put_line(place.left, height.saturating_sub(1), place.right, &row);
                return;
            }
            return self.draw_welcome(screen, place, height);
        }
        self.places.transcript.1 = height;
        let is_scrolled = self.transcript.is_scrolled();
        let mut view = View {
            now: self.now,
            still: self.options.still,
            marked: self.reading.as_ref().map(|reading| reading.item),
            wanted: self.reading.as_ref().map_or("", |reading| reading.wanted.as_str()),
            selected: None,
        };
        let rows = self.transcript.view(place.width, height);
        // The newest text is always next to the prompt, where the eyes are.
        let top = height - rows.len();
        self.places.transcript = (top, rows.len());
        self.places.spots = rows.iter().map(|row| Point { item: row.item, row: row.row, col: 0 }).collect();
        view.selected = self.selecting.marked(&self.places, is_scrolled);
        // With no room left above the notes, they matter more.
        is_welcome &= top > 8;
        draw_conversation(screen, place, top, &rows, &view);
        if is_welcome {
            self.draw_welcome(screen, place, top - 1);
        }
    }

    /// The first thing a person sees: what this is, where it is, and what it may do.
    fn draw_welcome(&self, screen: &mut Screen, place: &Place, height: usize) {
        let mut title = Line::new("Blink Code", TEXT.bold());
        title.push(&format!("   {}", env!("CARGO_PKG_VERSION")), SOFT);
        let mut rows = vec![title];
        let mut place_line = Line::new(&text::exact(&self.options.folder), TEXT);
        if let Some(branch) = &self.options.branch {
            place_line.push("   ", TEXT);
            place_line.push(&text::exact(branch), SOFT);
        }
        rows.push(place_line);
        rows.push(Line::default());
        let mut fact = |name: &str, value: &str, note: Option<&str>| {
            let label = Line::new(&format!("{name:<VERBS$}"), SOFT);
            let mut line = Line::new(&text::exact(value), TEXT);
            if let Some(note) = note {
                line.push("   ", TEXT);
                line.push(&text::exact(note), SOFT);
            }
            wrap(&line, place.width, &label, &Line::new(&" ".repeat(VERBS), SOFT), &mut rows);
        };
        let model = self.model.rsplit('/').next().unwrap_or(&self.model);
        fact("Model", model, self.options.price.as_deref());
        if let Some(safety) = &self.options.safety {
            fact("Sandbox", safety, None);
        }
        if !self.held.things.is_empty() {
            fact("Trust", &trust::notice(&self.held), None);
        }
        if self.options.can_undo {
            fact("Undo", "/undo takes back changes to files, also those a command made", None);
        }
        for (index, idea) in self.options.ideas.iter().enumerate() {
            fact(if index == 0 { "Try" } else { "" }, idea, None);
        }
        rows.push(Line::default());
        rows.push(Line::new("Screen reader? Start with --plain", SOFT));
        let top = height.saturating_sub(rows.len());
        for (at, line) in rows.iter().take(height).enumerate() {
            screen.put_line(place.left, top + at, place.right, line);
        }
        screen.put(place.mark, top, place.left, "▍", ACCENT);
    }
}

/// How the conversation is looked at.
struct View<'a> {
    now: u64,
    still: bool,
    /// The block that is marked, and the word that is searched for.
    marked: Option<usize>,
    wanted: &'a str,
    /// Text marked with the mouse, both ends included.
    selected: Option<(Point, Point)>,
}

fn draw_conversation(screen: &mut Screen, place: &Place, top: usize, rows: &[Row<'_>], view: &View<'_>) {
    let mut has_mark = false;
    for (at, row) in rows.iter().enumerate() {
        if row.is_prompt {
            screen.put(place.mark, top + at, place.left, "›", ACCENT);
        }
        screen.put_line(place.left, top + at, place.right, row.line);
        if view.marked == Some(row.item) && row.line.width() > 0 {
            // Of a block that begins above the window, the first row that can be seen.
            let is_mark = !std::mem::replace(&mut has_mark, true);
            screen.put(place.mark, top + at, place.left, if is_mark { "▸" } else { " " }, ACCENT);
        }
        for (from, to) in find_words(&row.line.text, view.wanted) {
            let paper = if view.marked == Some(row.item) { Paper::CurrentMatch } else { Paper::Match };
            screen.highlight(place.left + from, top + at, place.left + to, paper);
        }
        if let Some(cols) = &row.undo {
            let cols = place.left + cols.start..place.left + cols.end;
            screen.areas.push(Area::new(top + at, cols, Hit::Undo));
        }
        if let Some((from, to)) = view.selected {
            let here = (row.item, row.row);
            let start = if here == (from.item, from.row) { from.col } else { 0 };
            let start = start.max(text::width(&row.line.text[..row.line.skip.min(row.line.text.len())]));
            let end = if here == (to.item, to.row) { to.col + 1 } else { usize::MAX };
            let end = end.min(row.line.width());
            if (from.item, from.row) <= here && here <= (to.item, to.row) && start < end {
                screen.highlight(place.left + start, top + at, place.left + end, Paper::Selected);
            }
        }
        if let Some(moment) = row.moment.filter(|_| !view.still) {
            draw_moment(screen, place, top + at, moment, view.now);
        }
        if let Some(since) = row.since {
            let clock = format::elapsed(view.now.saturating_sub(since));
            let col = place.right.saturating_sub(clock.len());
            screen.put(col, top + at, place.right, &clock, SOFT);
        }
    }
}

/// The columns of a word in a row.
fn find_words(line: &str, wanted: &str) -> Vec<(usize, usize)> {
    if wanted.is_empty() || !search::contains(line, wanted) {
        return Vec::new();
    }
    let ranges = search::fold(line).find(wanted);
    let column = |at: usize| text::width(&line[..at.min(line.len())]);
    ranges.into_iter().map(|(from, to)| (column(from), column(to))).collect()
}

/// Drawn over the finished row, so that without motion, or after it, the row is simply there.
fn draw_moment(screen: &mut Screen, place: &Place, row: usize, moment: Moment, now: u64) {
    match moment {
        Moment::Proved { since } if now.saturating_sub(since) < MOMENT_MS => {
            let light = place.width / 6;
            let head = eased(now - since) * (place.width + light) / 1_000;
            // Behind the light the line is green, before it still grey.
            screen.put(place.left + head.min(place.width), row, place.right, &"─".repeat(place.width), FAINT);
            let from = place.left + head.saturating_sub(light);
            let to = place.left + head.min(place.width);
            screen.put(from.min(to), row, to, &"━".repeat(light), GOOD);
        }
        Moment::Counted { count, since } if now.saturating_sub(since) < MOMENT_MS => {
            let so_far = count * eased(now - since) as u64 / 1_000;
            let mut line = Line::new(
                &format!("{:>1$}", format::thousands(so_far), format::thousands(count).len()),
                TEXT.bold(),
            );
            let whole = counted(count);
            line.push_line(&whole.slice(format::thousands(count).len(), whole.text.len()));
            screen.put_line(place.left, row, place.right, &line);
        }
        _ => {}
    }
}

/// From 0 to 1,000: quick at first, slow at the end.
fn eased(ms: u64) -> usize {
    let left = MOMENT_MS.saturating_sub(ms) as f64 / MOMENT_MS as f64;
    ((1.0 - left.powi(3)) * 1_000.0) as usize
}

/// Draw rows that end one row above `bottom`, with the mark beside one of them.
/// Rows with choices at their end, of which number `selected` of `count` carries the mark.
fn draw_rows(
    screen: &mut Screen,
    place: &Place,
    bottom: usize,
    (rows, mark): (Vec<Line>, usize),
    (selected, count): (usize, usize),
) -> usize {
    let top = bottom.saturating_sub(rows.len() + 1);
    let skipped = (rows.len() + 1).saturating_sub(bottom);
    for (at, line) in rows.iter().skip(skipped).enumerate() {
        screen.put_line(place.left, top + at, place.right, line);
    }
    if let Some(mark) = mark.checked_sub(skipped) {
        screen.put(place.mark, top + mark, place.left, question::MARK.0, question::MARK.1);
    }
    for choice in 0..count {
        if let Some(row) = (top + mark + choice).checked_sub(selected + skipped) {
            screen.areas.push(Area::new(row, place.mark..place.right, Hit::Choice(choice)));
        }
    }
    top
}

/// The columns everything keeps to: marks, then one left edge and one right edge for all.
pub(super) struct Place {
    pub mark: usize,
    pub left: usize,
    pub right: usize,
    pub width: usize,
}

impl Place {
    fn new(cols: usize, widest: usize) -> Self {
        let margin = if cols < 60 { 2 } else { MARGIN };
        let width = cols.saturating_sub(margin * 2).min(widest);
        let left = (cols - width) / 2;
        Self { mark: left.saturating_sub(2), left, right: left + width, width }
    }
}

pub(super) fn mode_name(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Default => "Asks first",
        PermissionMode::AcceptEdits => "Edits freely",
        PermissionMode::Plan => "Plans only",
        PermissionMode::Auto => "Auto",
        PermissionMode::DontAsk => "Never asks",
        PermissionMode::Bypass => "No questions",
    }
}

fn mode_style(mode: PermissionMode) -> Style {
    match mode {
        PermissionMode::Bypass => BAD.bold(),
        _ => SOFT,
    }
}

pub(super) fn effort_name(effort: Effort) -> &'static str {
    match effort {
        Effort::Off => "no thinking",
        Effort::Minimal => "minimal",
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::Xhigh => "extra high",
        Effort::Max => "max",
    }
}
