//! Which model the editor and the writer use, and how much effort it spends. The programs list their
//! models, and the owner can type the name of any other.

use crate::Writer;
use g1::ui::{Cx, Element, TextField, column};
use g1::uic::{field, muted, select_scrolling, text_field};
use std::{
    process::Command,
    sync::mpsc::{self, Receiver, TryRecvError},
};
use tess_code::Model;

/// What `--effort` takes. Codex names its own for each model.
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// The program of each provider. Tess has its model in Settings.
const PROGRAMS: [&str; 4] = ["", "codex", "agy", "claude"];

/// The model and effort of one role. An empty one is left to the program.
#[derive(Clone, Default)]
pub(crate) struct Pick {
    pub model: String,
    pub effort: String,
}

impl Pick {
    pub(crate) fn apply(&self, provider: usize, command: &mut Command) {
        if !self.model.is_empty() {
            command.args(["--model", &self.model]);
        }
        if self.effort.is_empty() {
            return;
        }
        if provider == 1 {
            command
                .arg("-c")
                .arg(format!("model_reasoning_effort=\"{}\"", self.effort));
        } else {
            command.args(["--effort", &self.effort]);
        }
    }
}

#[derive(Default)]
struct Choice {
    pick: Pick,
    /// Whether the owner types the name of the model, into `name`.
    typed: bool,
    name: TextField,
}

impl Choice {
    fn pick(&self) -> Pick {
        let mut pick = self.pick.clone();
        if self.typed {
            pick.model = self.name.text.trim().to_owned();
        }
        pick
    }
}

type List = Result<Vec<Model>, String>;

#[derive(Default)]
pub(crate) struct Models {
    /// By role, editor then writer, and by provider.
    choices: [[Choice; 4]; 2],
    /// The models of each provider, once its program has listed them.
    lists: [Option<List>; 4],
    listing: [Option<Receiver<List>>; 4],
    /// The menu that is open.
    open: &'static str,
}

impl Models {
    fn list(&mut self, cx: &Cx, provider: usize) {
        if self.lists[provider].is_some() {
            return;
        }
        let Some(listing) = &self.listing[provider] else {
            let (tx, rx) = mpsc::channel();
            let wake = cx.waker();
            self.listing[provider] = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(tess_code::program_models(PROGRAMS[provider]));
                wake.wake();
            });
            return;
        };
        let list = match listing.try_recv() {
            Ok(list) => list,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("Listing the models stopped.".into()),
        };
        self.listing[provider] = None;
        self.lists[provider] = Some(list);
    }

    fn menu(&mut self, id: &'static str, open: bool) {
        if open {
            self.open = id;
        } else if self.open == id {
            self.open = "";
        }
    }
}

/// The efforts to offer for `model`, which is none when the program or the owner names it.
fn efforts(provider: usize, model: Option<&Model>) -> Vec<&str> {
    match model {
        // The names of agy's models say their effort.
        Some(_) if provider == 2 => Vec::new(),
        Some(model) if !model.efforts.is_empty() => {
            model.efforts.iter().map(String::as_str).collect()
        }
        _ => EFFORTS.to_vec(),
    }
}

impl Writer {
    pub(crate) fn picks(&self) -> [Pick; 2] {
        let [editor, writer] = &self.models.choices;
        [editor[self.editor].pick(), writer[self.writer].pick()]
    }

    /// The menus for the model and effort of a role: 0 is the editor and 1 the writer.
    pub(crate) fn model_picker(&mut self, cx: &mut Cx, role: usize, provider: usize) -> Element {
        if provider == 0 {
            return muted("Tess uses the model chosen in Settings → AI.").text_size(12.);
        }
        let models = &mut self.models;
        models.list(cx, provider);
        let (model_id, effort_id) = [
            ("editor-model", "editor-effort"),
            ("writer-model", "writer-effort"),
        ][role];
        let listed = match &models.lists[provider] {
            Some(Ok(list)) => list.as_slice(),
            _ => &[],
        };
        let choice = &mut models.choices[role][provider];

        let mut names = vec!["Default"];
        names.extend(listed.iter().map(|model| model.name.as_str()));
        names.push("Another model…");
        let other = names.len() - 1;
        let mut at = if choice.typed {
            other
        } else {
            let found = listed
                .iter()
                .position(|model| model.id == choice.pick.model);
            found.map_or(0, |i| i + 1)
        };
        let mut model_open = models.open == model_id;
        let menu = select_scrolling(model_id, &names, &mut at, &mut model_open, 8);
        if menu.changed() {
            choice.typed = at == other;
            let model = at.checked_sub(1).and_then(|i| listed.get(i));
            choice.pick.model = model.map_or_else(String::new, |model| model.id.clone());
            cx.request_redraw();
        }
        let mut body = column().gap(12.).child(field("Model", "", menu));
        if choice.typed {
            body = body.child(field(
                "Model name",
                "As its program takes it.",
                text_field(&mut choice.name),
            ));
        }

        let model = listed
            .iter()
            .find(|model| !choice.typed && model.id == choice.pick.model);
        let offered = efforts(provider, model);
        let mut effort_open = models.open == effort_id;
        if offered.is_empty() {
            choice.pick.effort.clear();
        } else {
            let mut names = vec!["Default"];
            names.extend(&offered);
            let found = offered.iter().position(|&e| e == choice.pick.effort);
            if found.is_none() {
                choice.pick.effort.clear();
            }
            let mut at = found.map_or(0, |i| i + 1);
            let menu = select_scrolling(effort_id, &names, &mut at, &mut effort_open, 8);
            if menu.changed() {
                let effort = at.checked_sub(1).and_then(|i| offered.get(i));
                choice.pick.effort = effort.map_or_else(String::new, |e| (*e).to_owned());
                cx.request_redraw();
            }
            body = body.child(field("Effort", "", menu));
        }
        match &models.lists[provider] {
            None => body = body.child(muted("Listing its models…").text_size(12.)),
            Some(Err(why)) => body = body.child(muted(why).text_size(12.)),
            Some(Ok(_)) => {}
        }
        models.menu(model_id, model_open);
        models.menu(effort_id, effort_open);
        body
    }
}

#[cfg(test)]
impl Models {
    /// Lists for tests, which run no program. The writer's Codex gets a typed name.
    pub(crate) fn sample(&mut self) {
        let model = Model {
            id: "a-model-with-a-long-name".into(),
            name: "A model with a name too long for the panel it is chosen in".into(),
            efforts: vec!["low".into()],
        };
        self.lists = std::array::from_fn(|_| Some(Ok(vec![model.clone()])));
        let choice = &mut self.choices[1][1];
        choice.typed = true;
        choice.name.text = " exact-1 ".into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_role_keeps_its_own_choice_per_provider() {
        let mut app = Writer {
            editor: 1,
            writer: 1,
            ..Default::default()
        };
        app.models.sample();
        app.models.choices[0][1].pick.effort = "low".into();
        let [editor, writer] = app.picks();
        assert_eq!((editor.model.as_str(), editor.effort.as_str()), ("", "low"));
        assert_eq!(writer.model, "exact-1");
        app.writer = 3;
        assert_eq!(app.picks()[1].model, "");
        assert_eq!(efforts(2, None), EFFORTS);
    }
}
