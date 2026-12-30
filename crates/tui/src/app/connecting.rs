//! `/connect` over the prompt, and going on with the model that was chosen there.

use blinkcode_protocol::{Command, Secret};

use super::{App, Effect};
use crate::connect::{Connect, Did, Page, Step};

impl App {
    /// With an address or a name behind the command, that is the first step.
    pub(super) fn open_connect(&mut self, rest: &str) {
        if rest.contains(char::is_whitespace) {
            // A prompt is kept for later ones, and there may be a key in an example.
            return self.say("Write /connect alone, and paste the example there");
        }
        self.steps += 1;
        self.connecting = Some(Connect::open(self.steps));
        let step = if rest.is_empty() { Step::Open } else { Step::Read(Secret::new(rest)) };
        self.effects.push(Effect::Connect { asked: self.steps, step });
    }

    pub(super) fn did_connect(&mut self, did: Did) {
        match did {
            Did::Nothing => {}
            Did::Leave => {
                self.connecting = None;
                self.effects.push(Effect::Connect { asked: self.steps, step: Step::Close });
            }
            Did::Step(step) => {
                self.steps += 1;
                if let Some(connect) = &mut self.connecting {
                    connect.wait(self.steps);
                }
                self.effects.push(Effect::Connect { asked: self.steps, step });
            }
        }
    }

    /// The program has the next page.
    pub fn connect_page(&mut self, asked: u64, page: Page) {
        let Some(connect) = self.connecting.as_mut().filter(|connect| connect.asked == asked) else { return };
        match page {
            Page::SignIn => {
                self.connecting = None;
                self.effects.push(Effect::SignIn);
            }
            Page::Done { words, model } => {
                self.connecting = None;
                // The same way as `/model`, which finds the provider in the settings as they are now.
                self.commands.extend(model.map(|model| Command::SetModel { model }));
                self.say(&words);
            }
            page => connect.show(page),
        }
    }
}
