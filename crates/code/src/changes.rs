//! The Changes view of a project: a tab for each agent's checkout, its changed files or commits on
//! the left, and the chosen file on the right. It reads on threads and changes nothing itself: what
//! the owner wants done is taken with [`Changes::take_wish`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use g1::doc::{DocumentView, Look};
use g1::ui::{
    Align, Color, Cx, Edges, Element, ElementId, Key, OverlayOptions, Side as Edge, TextField,
    Visual, Waker, checkbox, column, div, label, row, scroll_rows, scroll_y, spacer,
};
use g1::uic::{
    Size, TextArea, Tone, UiIcon, Variant, alert_dialog, badge, btn, btn_primary, callout,
    current_theme, diff_view, empty_state, muted, popover_menu, resizable_split, search_input,
    segmented, text_area, text_field, tone_text, tr, trn, ui_icon, ui_icon_button, ui_icon_muted,
};

use crate::loaded::Loaded;
use crate::model::{self, ModelView};
use crate::plugin::Viewer;
use crate::sample;
use crate::work::{
    self, Branch, Change, Checkout, Commit, How, Op, Opened, Page, Side, Span, State,
};

/// The least time between two looks at the checkouts, while they are shown and while only the counts
/// in the agents' columns are.
const REFRESH: Duration = Duration::from_secs(2);
const REFRESH_COUNTS: Duration = Duration::from_secs(6);
const ROW: f32 = 28.0;
const COMMIT_ROW: f32 = 46.0;
/// The width the list keeps in a small window until the owner drags its edge.
const LEFT: f32 = 250.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
enum List {
    /// Everything an agent did since its branch began.
    #[default]
    All,
    Uncommitted,
    History,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Shown {
    #[default]
    Diff,
    Before,
    After,
    Preview,
}

impl Shown {
    const ALL: [Shown; 4] = [Shown::Diff, Shown::Before, Shown::After, Shown::Preview];

    fn label(self) -> String {
        match self {
            Shown::Diff => tr!("Diff"),
            Shown::Before => tr!("Before"),
            Shown::After => tr!("After"),
            Shown::Preview => tr!("Preview"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Menu {
    Branches,
    Merge,
}

/// A question before something that is hard to take back.
#[derive(Debug, Clone, PartialEq)]
struct Question {
    title: String,
    text: String,
    confirm: String,
    danger: bool,
    op: Op,
}

/// What the owner wants done.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Wish {
    Do(Checkout, Op),
    /// A message for the agent that works in a checkout.
    Tell {
        agent: String,
        text: String,
    },
}

/// What the view needs to know of the app.
pub(crate) struct Scene<'a> {
    pub checkouts: &'a [Checkout],
    /// The agents on other devices. Their worktrees here are copies, so nothing changes in them.
    pub away: &'a [String],
    /// The agents whose program runs.
    pub running: &'a [String],
    /// Something is being done, so nothing else can start.
    pub busy: bool,
}

impl Scene<'_> {
    fn is_copy(&self, checkout: &Checkout) -> bool {
        self.away.contains(&checkout.agent)
    }
}

/// The file that is open: where, from which list, and what tells that it changed since.
#[derive(Debug, Clone, PartialEq)]
struct FileKey {
    path: PathBuf,
    list: List,
    commit: Option<String>,
    change: Change,
    base: String,
    stamp: Option<(SystemTime, u64)>,
}

impl FileKey {
    fn span(&self) -> Result<Span, String> {
        match &self.commit {
            Some(id) => Span::commit(&self.path, id),
            None => Span::uncommitted(&self.path, &self.base),
        }
    }
}

type States = Vec<(PathBuf, Result<State, String>)>;

#[derive(Default)]
pub(crate) struct Changes {
    /// Shows samples.
    simulate: bool,
    agent: String,
    folder: String,
    list: List,
    commit: Option<Commit>,
    file: Option<String>,
    shown: Shown,
    model_shown: Option<Shown>,
    model: Loaded<(FileKey, bool), ModelView>,
    split: bool,
    /// The preview shows the file before.
    page_before: bool,
    ratio: Option<f32>,
    /// The files that are not to be committed.
    left_out: HashSet<(PathBuf, String)>,
    summary: TextField,
    description: TextArea,
    menu: Option<Menu>,
    search: TextField,
    question: Option<Question>,
    wish: Option<Wish>,

    states: HashMap<PathBuf, Result<State, String>>,
    reading: Loaded<u64, (States, Duration)>,
    /// Counts the times the checkouts were read, and the last one that was taken over.
    round: u64,
    seen: u64,
    /// When the next look is due.
    due: Option<Instant>,
    opened: Loaded<FileKey, Opened>,
    /// The previews of the open file, before and after, and what they were made of.
    pages: [Option<DocumentView>; 2],
    pages_of: Option<FileKey>,
    log: Loaded<(PathBuf, State, usize), Vec<Commit>>,
    commits: usize,
    committed: Loaded<(PathBuf, String), Vec<Change>>,
    branches: Loaded<(PathBuf, u64), Vec<Branch>>,
}

/// Whether a press elsewhere or Escape closes the menu `menu`, which `anchor` opens.
pub(crate) fn dismissed(cx: &Cx, anchor: &str, menu: &str) -> bool {
    let at = cx.mouse_position();
    let over = |id: &str| cx.rect_of(id).is_some_and(|rect| rect.contains(at));
    let pressed = cx.mouse_just_pressed() && !over(anchor) && !over(menu);
    pressed
        || cx
            .key_presses()
            .iter()
            .any(|press| press.key == Key::Escape)
}

/// A menu below the element `anchor`.
pub(crate) fn menu_below(anchor: &str, menu: &str, width: f32, items: Vec<Element>) -> Element {
    let options = OverlayOptions {
        side: Edge::Below,
        gap: 4.0,
        ..OverlayOptions::default()
    };
    popover_menu(width, items).id(menu).overlay(anchor, options)
}

/// `+12 −3` in the colors of a diff.
pub(crate) fn counts((added, removed): (usize, usize)) -> Element {
    let palette = current_theme().palette;
    let count = |text: String, color| label(text).text_size(11.5).text_color(color).nowrap();
    row()
        .gap(5.0)
        .align_center()
        .shrink(0.0)
        .child(count(format!("+{added}"), palette.success))
        .child(count(format!("−{removed}"), palette.danger))
}

/// The name the code view knows a file's language by.
fn language(path: &str) -> &str {
    let end = path.rsplit(['.', '/']).next().unwrap_or("");
    match end {
        "yml" => "yaml",
        "zsh" | "fish" | "conf" | "PKGBUILD" | "Makefile" | "Dockerfile" => "sh",
        _ => end,
    }
}

impl Changes {
    pub(crate) fn new(simulate: bool) -> Changes {
        Changes {
            simulate,
            ..Changes::default()
        }
    }

    /// Shows the tab of an agent.
    pub(crate) fn show(&mut self, agent: &str) {
        if self.agent != agent {
            self.agent = agent.into();
            self.list = List::All;
            self.start_over();
        }
    }

    fn start_over(&mut self) {
        self.commit = None;
        self.file = None;
        self.menu = None;
        self.commits = 0;
    }

    pub(crate) fn take_wish(&mut self) -> Option<Wish> {
        self.wish.take()
    }

    /// The checkouts may have changed: they are read again at once.
    pub(crate) fn look_again(&mut self) {
        self.due = None;
    }

    /// The commit was made, so its message is used up.
    pub(crate) fn committed(&mut self) {
        self.summary.set_text("");
        self.description.set_text("");
        self.left_out.clear();
    }

    pub(crate) fn state(&self, checkout: &Checkout) -> Option<&State> {
        self.states.get(&checkout.path)?.as_ref().ok()
    }

    /// The lines an agent changed in all of its checkouts, and whether anything changed.
    pub(crate) fn lines(&self, checkouts: &[Checkout], agent: &str) -> ((usize, usize), bool) {
        let mut sum = (0, 0);
        let mut any = false;
        for checkout in checkouts.iter().filter(|checkout| checkout.agent == agent) {
            if let Some(state) = self.state(checkout) {
                let changes = if checkout.origin.is_some() {
                    &state.all
                } else {
                    &state.uncommitted
                };
                let lines = work::lines(changes);
                sum = (sum.0 + lines.0, sum.1 + lines.1);
                any |= !changes.is_empty();
            }
        }
        (sum, any)
    }

    #[cfg(test)]
    pub(crate) fn write_summary(&mut self, text: &str) {
        self.summary.set_text(text);
    }

    fn waker(&self, cx: &Cx) -> Option<Waker> {
        (!self.simulate).then(|| cx.waker())
    }

    /// Reads the checkouts again when it is time.
    pub(crate) fn refresh(&mut self, cx: &mut Cx, checkouts: &[Checkout], in_view: bool) {
        let now = Instant::now();
        if self.seen == self.round && self.due.is_none_or(|due| due <= now) {
            self.round += 1;
        }
        let waker = self.waker(cx);
        let (all, simulate) = (checkouts.to_vec(), self.simulate);
        self.reading.want(waker.as_ref(), self.round, move || {
            let started = Instant::now();
            let read = all.into_iter().map(|checkout| {
                let state = if simulate {
                    Ok(sample::state(&checkout))
                } else {
                    work::read(&checkout)
                };
                (checkout.path, state)
            });
            Ok((read.collect(), started.elapsed()))
        });
        if let Some((round, answer)) = self.reading.get()
            && *round != self.seen
        {
            self.seen = *round;
            let took = answer.map_or(Duration::ZERO, |(states, took)| {
                self.states.extend(states.iter().cloned());
                *took
            });
            let least = if in_view { REFRESH } else { REFRESH_COUNTS };
            self.due = Some(now + least.max(took * 10));
            cx.request_redraw();
        }
        if let Some(due) = self.due.filter(|_| !self.simulate) {
            cx.request_redraw_after(due.saturating_duration_since(now));
        }
    }

    /// What decides which elements there are.
    pub(crate) fn shape(&self) -> impl PartialEq + use<> {
        (
            (self.agent.clone(), self.folder.clone(), self.list),
            (self.commit.clone(), self.file.clone()),
            (
                self.shown,
                self.model_shown,
                self.split,
                self.page_before,
                self.menu,
            ),
            (self.question.clone(), self.wish.clone(), self.seen),
            (self.left_out.len(), self.summary.text.is_empty()),
        )
    }

    fn ask(&mut self, scene: &Scene, checkout: &Checkout, mut question: Question) {
        // Merging into the project's folder changes the files of the agent that works there.
        let there = match question.op {
            Op::Deliver => scene.checkouts.first().map(|first| &first.agent),
            _ => Some(&checkout.agent),
        };
        let disturbed = there.filter(|agent| scene.running.contains(agent));
        if question.op.moves_files()
            && let Some(agent) = disturbed
        {
            if !question.text.is_empty() {
                question.text.push(' ');
            }
            question.text += &tr!(
                "{agent} runs in this folder and its files change.",
                agent = agent
            );
        }
        if question.text.is_empty() {
            self.wish = Some(Wish::Do(checkout.clone(), question.op));
        } else {
            self.question = Some(question);
        }
    }

    /// Asks only if an agent would be disturbed.
    fn ask_simply(
        &mut self,
        scene: &Scene,
        checkout: &Checkout,
        title: String,
        confirm: String,
        op: Op,
    ) {
        let question = Question {
            title,
            text: String::new(),
            confirm,
            danger: false,
            op,
        };
        self.ask(scene, checkout, question);
    }

    pub(crate) fn dialog(&mut self, checkouts: &[Checkout]) -> Option<Element> {
        let question = self.question.clone()?;
        let mut open = true;
        let dialog = alert_dialog(
            "git-question",
            &question.title,
            &question.text,
            &question.confirm,
            question.danger,
            &mut open,
        );
        if dialog.changed() {
            self.wish = self
                .checkout(checkouts)
                .map(|checkout| Wish::Do(checkout, question.op));
        }
        if dialog.changed() || !open {
            self.question = None;
        }
        Some(dialog)
    }

    /// The checkout that is shown. The first one when the chosen one is gone.
    fn checkout(&self, checkouts: &[Checkout]) -> Option<Checkout> {
        let mine = |checkout: &&Checkout| checkout.agent == self.agent;
        let chosen = checkouts
            .iter()
            .filter(mine)
            .find(|checkout| checkout.folder == self.folder);
        let chosen = chosen.or_else(|| checkouts.iter().find(mine));
        chosen.or(checkouts.first()).cloned()
    }

    pub(crate) fn view(&mut self, cx: &mut Cx, scene: &Scene) -> Element {
        self.refresh(cx, scene.checkouts, true);
        let Some(checkout) = self.checkout(scene.checkouts) else {
            return column().grow(1.0).justify_center().child(empty_state(
                &tr!("No repository"),
                &tr!("None of this project's folders is the top folder of a git repository."),
                None,
            ));
        };
        self.agent.clone_from(&checkout.agent);
        if self.folder != checkout.folder {
            self.folder.clone_from(&checkout.folder);
            self.start_over();
        }
        let page = column()
            .id("changes-page")
            .grow(1.0)
            .full_width()
            .gap(8.0)
            .child(self.tabs(scene));
        let state = match self.states.get(&checkout.path) {
            None => return page.child(muted(&tr!("Looking at the changes…"))),
            Some(Err(error)) => {
                return page.child(callout(
                    &tr!("Git can't read this folder"),
                    error,
                    Tone::Danger,
                ));
            }
            Some(Ok(state)) => state.clone(),
        };
        if checkout.origin.is_none() && self.list == List::All {
            self.list = List::Uncommitted;
        }
        let bar = self.bar(cx, scene, &checkout, &state);
        let left = self.left(cx, scene, &checkout, &state);
        let right = self.right(cx, scene, &checkout, &state);
        let theme = current_theme();
        let room = cx.rect_of("changes-page").map_or(1000.0, |rect| rect.width);
        let mut ratio = self.ratio.unwrap_or((LEFT / room.max(1.0)).clamp(0.3, 0.5));
        let split = resizable_split("changes-split", &mut ratio, false, left, right);
        if split.changed() {
            self.ratio = Some(ratio);
        }
        page.child(bar)
            .children(self.merging(scene, &checkout, &state))
            .child(
                column()
                    .grow(1.0)
                    .full_width()
                    .clip()
                    .rounded(theme.style.radius)
                    .background(theme.palette.surface)
                    .border(theme.style.border_width.max(1.0), theme.palette.line)
                    .child(split),
            )
    }

    fn tabs(&mut self, scene: &Scene) -> Element {
        let palette = current_theme().palette;
        let radius = current_theme().style.radius;
        let mut agents: Vec<&Checkout> = Vec::new();
        for checkout in scene.checkouts {
            if agents.iter().all(|known| known.agent != checkout.agent) {
                agents.push(checkout);
            }
        }
        let several = agents.len() > 1;
        let mut tabs = row().gap(6.0).full_width().shrink(0.0).clip();
        for (index, checkout) in agents.into_iter().enumerate() {
            let agent = checkout.agent.as_str();
            let active = agent == self.agent;
            let (lines, any) = self.lines(scene.checkouts, agent);
            let name = if agent.is_empty() {
                tr!("Project")
            } else {
                agent.to_owned()
            };
            let mut tab = row()
                .id(ElementId::new(&format!("tab {agent}")))
                .height(30.0)
                .padding_xy(12.0, 0.0)
                .gap(8.0)
                .align_center()
                .rounded(radius)
                .background(if active {
                    palette.accent.with_alpha(0.16)
                } else {
                    Color::TRANSPARENT
                })
                .hover(Visual::background(palette.accent.with_alpha(0.10)))
                .focusable()
                .child(label(name).medium().truncate());
            if index == 0 && several {
                tab = tab.child(badge(&tr!("Boss"), Tone::Accent));
            }
            tab = tab.child(if any {
                counts(lines)
            } else {
                ui_icon_muted(UiIcon::Check, 13.0)
            });
            if tab.clicked() {
                let agent = agent.to_owned();
                self.show(&agent);
            }
            tabs = tabs.child(tab);
        }
        tabs
    }

    /// The repository, its branch, and what can be done with it as a whole.
    fn bar(&mut self, cx: &mut Cx, scene: &Scene, checkout: &Checkout, state: &State) -> Element {
        let mut bar = row().gap(8.0).align_center().full_width().shrink(0.0);
        let mine = scene.checkouts.iter();
        let folders: Vec<&str> = mine
            .filter(|other| other.agent == checkout.agent)
            .map(|other| other.folder.as_str())
            .collect();
        if folders.len() > 1 {
            let at = folders.iter().position(|name| *name == checkout.folder);
            let choice = segmented("repositories", &folders, at.unwrap_or(0)).shrink(0.0);
            if let Some(at) = choice.selected() {
                self.folder = folders[at].into();
                self.start_over();
            }
            bar = bar.child(choice);
        }
        if checkout.origin.is_some() {
            return self.worktree_bar(bar, scene, checkout, state);
        }
        let merge_label = tr!("Merge");
        for (menu, id, icon, text) in [
            (Menu::Branches, "branches", UiIcon::GitBranch, state.place()),
            (Menu::Merge, "merge", UiIcon::GitMerge, merge_label.as_str()),
        ] {
            let button = btn("", Variant::Outline, Size::Sm)
                .id(id)
                .gap(6.0)
                .disabled(scene.busy)
                .child(ui_icon(icon, 14.0))
                .child(label(text).text_size(12.5).max_width(220.0).truncate())
                .child(ui_icon_muted(UiIcon::ChevronDown, 12.0));
            if button.clicked() {
                self.menu = (self.menu != Some(menu)).then_some(menu);
                self.search.set_text("");
                self.round_of_branches(cx, checkout);
                cx.focus(self.search.id());
            }
            bar = bar.child(button);
            if self.menu == Some(menu) {
                bar = bar.children(self.branch_menu(cx, scene, checkout, menu, id));
            }
        }
        bar = bar.child(spacer());
        if state.remotes.is_empty() {
            return bar;
        }
        let action = |text: &str, id: &str, variant| {
            btn(text, variant, Size::Sm)
                .id(ElementId::new(id))
                .disabled(scene.busy)
        };
        let fetch = action(&tr!("Fetch"), "fetch", Variant::Ghost);
        if fetch.clicked() {
            self.wish = Some(Wish::Do(checkout.clone(), Op::Fetch));
        }
        bar = bar.child(fetch);
        if state.behind > 0 {
            let pull = action(
                &tr!("Pull {count} ↓", count = state.behind),
                "pull",
                Variant::Outline,
            );
            if pull.clicked() {
                self.ask_simply(scene, checkout, tr!("Pull?"), tr!("Pull"), Op::Pull);
            }
            bar = bar.child(pull);
        }
        let push = match (&state.upstream, state.ahead) {
            (None, _) if state.branch.is_some() && !state.head.is_empty() => {
                Some(tr!("Publish branch"))
            }
            (Some(_), 1..) => Some(tr!("Push {count} ↑", count = state.ahead)),
            _ => None,
        };
        if let Some(text) = push {
            let push = action(&text, "push", Variant::Outline);
            if push.clicked() {
                self.wish = Some(Wish::Do(checkout.clone(), Op::Push));
            }
            bar = bar.child(push);
        }
        bar
    }

    /// An agent's worktree stays on its branch, which goes to and gets from the project's.
    fn worktree_bar(
        &mut self,
        bar: Element,
        scene: &Scene,
        checkout: &Checkout,
        state: &State,
    ) -> Element {
        let main = scene
            .checkouts
            .iter()
            .find(|other| Some(&other.path) == checkout.origin.as_ref())
            .and_then(|main| self.state(main))
            .map_or_else(|| tr!("the project"), |main| main.place().to_owned());
        let deliver = btn(
            &tr!("Merge into {main}", main = main),
            Variant::Outline,
            Size::Sm,
        )
        .id("deliver")
        .disabled(scene.busy || state.unmerged == 0 || state.merging);
        if deliver.clicked() {
            let title = tr!(
                "Merge {place} into {main}?",
                place = state.place(),
                main = main
            );
            self.ask_simply(scene, checkout, title, tr!("Merge"), Op::Deliver);
        }
        let update = btn(
            &tr!("Update from {main}", main = main),
            Variant::Ghost,
            Size::Sm,
        )
        .id("update")
        .disabled(scene.busy || state.merging);
        if update.clicked() {
            let title = tr!(
                "Merge {main} into {place}?",
                main = main,
                place = state.place()
            );
            self.ask_simply(scene, checkout, title, tr!("Merge"), Op::Update);
        }
        let waiting = match state.unmerged {
            0 => tr!("Everything is merged"),
            count => trn!(count as u64, "{n} commit to merge", "{n} commits to merge"),
        };
        bar.child(ui_icon_muted(UiIcon::GitBranch, 14.0))
            .child(label(state.place()).text_size(12.5).truncate())
            .child(deliver)
            .children((!scene.is_copy(checkout)).then_some(update))
            .child(spacer())
            .child(muted(&waiting))
    }

    /// Reads the branches anew, now and in the menu that opens.
    fn round_of_branches(&mut self, cx: &Cx, checkout: &Checkout) {
        let round = self.branches.get().map_or(0, |((_, round), _)| *round);
        self.want_branches(cx, checkout, round + 1);
    }

    fn want_branches(&mut self, cx: &Cx, checkout: &Checkout, round: u64) {
        let waker = self.waker(cx);
        let (dir, simulate) = (checkout.path.clone(), self.simulate);
        let key = (dir.clone(), round);
        self.branches.want(waker.as_ref(), key, move || {
            if simulate {
                Ok(sample::branches())
            } else {
                work::branches(&dir)
            }
        });
    }

    fn branch_menu(
        &mut self,
        cx: &mut Cx,
        scene: &Scene,
        checkout: &Checkout,
        menu: Menu,
        anchor: &str,
    ) -> Option<Element> {
        const ID: &str = "branch-menu";
        if dismissed(cx, anchor, ID) {
            self.menu = None;
            return None;
        }
        let round = self.branches.get().map_or(1, |((_, round), _)| *round);
        self.want_branches(cx, checkout, round);
        let search = search_input("branch-search", &mut self.search, "");
        let typed = self.search.text.trim().replace(' ', "-");
        let mut list = scroll_y("branch-list").max_height(320.0);
        let (branches, problem) = match self.branches.get() {
            Some(((path, _), Ok(branches))) if *path == checkout.path => (branches.clone(), None),
            Some((_, Err(error))) => (Vec::new(), Some(error.to_owned())),
            _ => (Vec::new(), None),
        };
        let taken = branches.iter().any(|branch| branch.name == typed);
        if menu == Menu::Branches && !typed.is_empty() && !taken {
            let create = self.branch_row(
                "create branch",
                &tr!("Create “{typed}”", typed = typed),
                "",
                true,
            );
            if create.clicked() {
                self.menu = None;
                self.wish = Some(Wish::Do(checkout.clone(), Op::Create(typed.clone())));
            }
            list = list.child(create);
        }
        let wanted = typed.to_lowercase();
        let fitting = branches
            .iter()
            .filter(|branch| branch.name.to_lowercase().contains(&wanted));
        for branch in fitting {
            let name = &branch.name;
            let stays = menu == Menu::Branches && branch.elsewhere;
            let hint = if stays {
                tr!("in another folder")
            } else {
                String::new()
            };
            let mut line = self.branch_row(&format!("branch {name}"), name, &hint, !stays);
            if line.clicked() && !stays {
                self.menu = None;
                let (title, confirm, op) = match menu {
                    Menu::Branches => {
                        let title = tr!("Switch to {name}?", name = name);
                        (title, tr!("Switch"), Op::Switch(branch.clone()))
                    }
                    Menu::Merge => {
                        let title = tr!("Merge {name}?", name = name);
                        (title, tr!("Merge"), Op::Merge(name.clone()))
                    }
                };
                self.ask_simply(scene, checkout, title, confirm, op);
            }
            if menu == Menu::Branches && !branch.remote && !stays {
                let delete = format!("delete branch {name}");
                let delete = ui_icon_button(&delete, UiIcon::Trash, Variant::Ghost, Size::Sm)
                    .id(ElementId::new(&delete));
                if delete.clicked() {
                    self.menu = None;
                    let question = Question {
                        title: tr!("Delete the branch {name}?", name = name),
                        text: tr!("Commits that no other branch has are lost."),
                        confirm: tr!("Delete"),
                        danger: true,
                        op: Op::Delete(name.clone()),
                    };
                    self.ask(scene, checkout, question);
                }
                line = line.child(delete);
            }
            list = list.child(line);
        }
        if let Some(problem) = problem {
            list = list.child(muted(&problem));
        } else if branches.is_empty() {
            list = list.child(muted(&tr!("No other branches")).padding(8.0));
        }
        Some(menu_below(anchor, ID, 320.0, vec![search, list]))
    }

    fn branch_row(&self, id: &str, text: &str, hint: &str, enabled: bool) -> Element {
        let palette = current_theme().palette;
        let row = row()
            .id(ElementId::new(id))
            .height(32.0)
            .full_width()
            .shrink(0.0)
            .padding_xy(8.0, 0.0)
            .gap(8.0)
            .align_center()
            .rounded(4.0)
            .child(ui_icon_muted(UiIcon::GitBranch, 13.0))
            .child(label(text).text_size(13.0).truncate().grow(1.0))
            .child(muted(hint).nowrap());
        if enabled {
            row.hover(Visual::background(palette.field)).focusable()
        } else {
            row.opacity(0.6)
        }
    }

    /// What to do about a merge that isn't finished.
    fn merging(&mut self, scene: &Scene, checkout: &Checkout, state: &State) -> Option<Element> {
        let files: Vec<&str> = state.conflicts().map(|file| file.path.as_str()).collect();
        if !state.merging && files.is_empty() {
            return None;
        }
        let palette = current_theme().palette;
        let text = if files.is_empty() {
            tr!("The merge has no conflicts left. Commit it to finish.")
        } else {
            trn!(
                files.len() as u64,
                "The merge has conflicts in {n} file.",
                "The merge has conflicts in {n} files."
            )
        };
        let abort = btn(&tr!("Abort the merge"), Variant::Ghost, Size::Sm)
            .id("abort merge")
            .disabled(scene.busy);
        if abort.clicked() {
            self.question = Some(Question {
                title: tr!("Abort the merge?"),
                text: tr!("The files go back to how they were before it."),
                confirm: tr!("Abort"),
                danger: true,
                op: Op::Abort,
            });
        }
        let mut banner = row()
            .full_width()
            .shrink(0.0)
            .padding_xy(12.0, 6.0)
            .gap(8.0)
            .align_center()
            .rounded(current_theme().style.radius)
            .background(palette.warning.with_alpha(0.14))
            .child(ui_icon(UiIcon::Warning, 15.0))
            .child(label(text).text_size(13.0).truncate().grow(1.0));
        if !files.is_empty() && scene.running.contains(&checkout.agent) {
            let ask = tr!("Ask {agent} to resolve", agent = checkout.agent);
            let ask = btn(&ask, Variant::Outline, Size::Sm).id("resolve");
            if ask.clicked() {
                let text = format!(
                    "The owner asks you to resolve the conflicts of the merge in {}, keeping what \
                     both sides meant, and then to commit it. These files have conflicts:\n{}",
                    checkout.path.display(),
                    files.join("\n")
                );
                self.wish = Some(Wish::Tell {
                    agent: checkout.agent.clone(),
                    text,
                });
            }
            banner = banner.child(ask);
        }
        if state.merging {
            banner = banner.child(abort);
        }
        Some(banner)
    }

    fn left(&mut self, cx: &mut Cx, scene: &Scene, checkout: &Checkout, state: &State) -> Element {
        let lists: Vec<(List, String)> = if checkout.origin.is_some() {
            vec![
                (List::All, tr!("All work")),
                (List::Uncommitted, tr!("Uncommitted")),
                (List::History, tr!("History")),
            ]
        } else {
            vec![
                (List::Uncommitted, tr!("Changes")),
                (List::History, tr!("History")),
            ]
        };
        let names: Vec<&str> = lists.iter().map(|(_, name)| name.as_str()).collect();
        let at = lists.iter().position(|(list, _)| *list == self.list);
        let choice = segmented("change lists", &names, at.unwrap_or(0)).shrink(0.0);
        if let Some(at) = choice.selected() {
            self.list = lists[at].0;
            self.commit = None;
            self.file = None;
        }
        let side = column()
            .full_size()
            .child(row().padding(8.0).shrink(0.0).child(choice));
        match self.list {
            List::All => side.child(self.files(&state.all, None)),
            List::Uncommitted => {
                if scene.is_copy(checkout) {
                    return side.child(self.files(&state.uncommitted, None));
                }
                let files = self.files(&state.uncommitted, Some((scene, checkout)));
                side.child(files)
                    .children(self.message(scene, checkout, state))
            }
            List::History => match self.commit.clone() {
                Some(commit) => side.child(self.one_commit(cx, checkout, &commit)),
                None => side.child(self.history(cx, checkout, state)),
            },
        }
    }

    /// The changed files. With `choose` the ones to commit can be chosen and discarded.
    fn files(&mut self, files: &[Change], choose: Option<(&Scene, &Checkout)>) -> Element {
        if files.is_empty() {
            return column()
                .grow(1.0)
                .padding(16.0)
                .align_center()
                .child(muted(&tr!("No changes")));
        }
        if !files
            .iter()
            .any(|file| Some(&file.path) == self.file.as_ref())
        {
            self.file = Some(files[0].path.clone());
        }
        let mut head = row()
            .height(ROW)
            .padding_xy(10.0, 0.0)
            .gap(6.0)
            .align_center()
            .shrink(0.0);
        if let Some((scene, checkout)) = choose {
            let key = |file: &Change| (checkout.path.clone(), file.path.clone());
            let chosen: Vec<&Change> = files
                .iter()
                .filter(|file| !self.left_out.contains(&key(file)))
                .collect();
            let mut all = chosen.len() == files.len();
            let every = checkbox("", &mut all).id("choose all").shrink(0.0);
            if every.clicked() {
                for file in files {
                    if chosen.len() == files.len() {
                        self.left_out.insert(key(file));
                    } else {
                        self.left_out.remove(&key(file));
                    }
                }
            }
            let text = if chosen.len() == files.len() {
                trn!(files.len() as u64, "{n} file", "{n} files")
            } else {
                trn!(
                    files.len() as u64,
                    "{chosen} of {n} file",
                    "{chosen} of {n} files",
                    chosen = chosen.len()
                )
            };
            let discard = ui_icon_button("discard", UiIcon::Undo, Variant::Ghost, Size::Sm)
                .id("discard")
                .disabled(scene.busy || chosen.is_empty());
            if discard.clicked() {
                let files = chosen.into_iter().cloned().collect();
                self.discard(files);
            }
            head = head.child(every).child(muted(&text)).child(spacer());
            head = head.child(tip(
                "discard tip",
                &tr!("Discard the chosen changes"),
                discard,
            ));
        } else {
            head = head
                .child(muted(&trn!(files.len() as u64, "{n} file", "{n} files")))
                .child(spacer())
                .child(counts(work::lines(files)));
        }
        let palette = current_theme().palette;
        let list = scroll_rows("changed files", files.len(), ROW, |at| {
            let file = &files[at];
            let active = Some(&file.path) == self.file.as_ref();
            let mut line = row()
                .id(ElementId::new(&format!("file {}", file.path)))
                .full_width()
                .padding_xy(10.0, 0.0)
                .gap(7.0)
                .align_center()
                .background(if active {
                    palette.accent.with_alpha(0.16)
                } else {
                    Color::TRANSPARENT
                })
                .hover(Visual::background(palette.accent.with_alpha(0.10)))
                .interactive();
            if line.clicked() {
                self.file = Some(file.path.clone());
            }
            if let Some((_, checkout)) = choose {
                let key = (checkout.path.clone(), file.path.clone());
                let mut chosen = !self.left_out.contains(&key);
                let id = ElementId::new(&format!("choose {}", file.path));
                let choice = checkbox("", &mut chosen).id(id).shrink(0.0);
                if choice.clicked() && !self.left_out.remove(&key) {
                    self.left_out.insert(key);
                }
                line = line.child(choice);
            }
            let (folder, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
            line = line
                .child(letter(file.how))
                .child(label(name).text_size(13.0).nowrap())
                .child(muted(folder).truncate().grow(1.0));
            line.children(file.lines.map(counts))
        });
        column()
            .grow(1.0)
            .full_width()
            .child(head)
            .child(list.grow(1.0).full_width())
    }

    fn discard(&mut self, files: Vec<Change>) {
        let new = files.iter().filter(|file| file.how == How::Added).count();
        let title = match &files[..] {
            [one] => tr!("Discard the changes in {path}?", path = one.path),
            _ => trn!(
                files.len() as u64,
                "Discard the changes in {n} file?",
                "Discard the changes in {n} files?"
            ),
        };
        let mut text = tr!("They go back to the last commit. This can't be undone.");
        if new > 0 {
            text.push(' ');
            text += &trn!(
                new as u64,
                "{n} file that no commit has: deleted.",
                "{n} files that no commit has: deleted."
            );
        }
        self.question = Some(Question {
            title,
            text,
            confirm: tr!("Discard"),
            danger: true,
            op: Op::Discard(files),
        });
    }

    /// The message of the next commit.
    fn message(&mut self, scene: &Scene, checkout: &Checkout, state: &State) -> Option<Element> {
        if state.uncommitted.is_empty() && !state.merging {
            return None;
        }
        let all = state.uncommitted.iter();
        let chosen: Vec<Change> = all
            .filter(|file| {
                let key = (checkout.path.clone(), file.path.clone());
                state.merging || !self.left_out.contains(&key)
            })
            .cloned()
            .collect();
        self.summary.placeholder = tr!("Summary");
        self.description.placeholder = tr!("Description");
        let summary = text_field(&mut self.summary);
        let description = text_area(&mut self.description, 64.0);
        let text = if state.merging {
            tr!("Commit the merge")
        } else {
            trn!(
                chosen.len() as u64,
                "Commit {n} file to {place}",
                "Commit {n} files to {place}",
                place = state.place()
            )
        };
        let nothing = chosen.is_empty() || self.summary.text.trim().is_empty();
        let blocked = state.conflicts().next().is_some() || (nothing && !state.merging);
        let commit = btn_primary(&text)
            .id("commit")
            .full_width()
            .disabled(scene.busy || blocked);
        if commit.clicked() {
            let op = Op::Commit {
                files: chosen,
                summary: self.summary.text.clone(),
                description: self.description.text.clone(),
            };
            self.wish = Some(Wish::Do(checkout.clone(), op));
        }
        let line = current_theme().palette.line;
        Some(
            column()
                .full_width()
                .shrink(0.0)
                .child(div().full_width().height(1.0).background(line))
                .child(
                    column()
                        .full_width()
                        .padding(10.0)
                        .gap(8.0)
                        .child(summary)
                        .child(description)
                        .child(commit),
                ),
        )
    }

    fn history(&mut self, cx: &mut Cx, checkout: &Checkout, state: &State) -> Element {
        let count = self.commits.max(work::PAGE);
        // Only what the history depends on, so that an edited file doesn't read it again.
        let about = State {
            head: state.head.clone(),
            ahead: state.ahead,
            upstream: state.upstream.clone(),
            ..State::default()
        };
        let waker = self.waker(cx);
        let (dir, simulate, now) = (checkout.path.clone(), self.simulate, about.clone());
        let key = (dir.clone(), about, count);
        self.log.want(waker.as_ref(), key, move || {
            if simulate {
                Ok(sample::log())
            } else {
                work::log(&dir, &now, count)
            }
        });
        let commits = match self.log.get() {
            Some(((path, ..), Ok(commits))) if *path == checkout.path => commits,
            Some((_, Err(error))) => return muted(error).padding(16.0),
            _ => return muted(&tr!("Reading the commits…")).padding(16.0),
        };
        if commits.is_empty() {
            return column()
                .grow(1.0)
                .padding(16.0)
                .child(muted(&tr!("No commits")));
        }
        let more = commits.len() == count;
        let palette = current_theme().palette;
        let mut chosen = None;
        let mut wants_more = false;
        let rows = commits.len() + usize::from(more);
        let list = scroll_rows("commits", rows, COMMIT_ROW, |at| {
            let Some(commit) = commits.get(at) else {
                let button = btn(&tr!("Show more"), Variant::Ghost, Size::Sm).id("more commits");
                wants_more |= button.clicked();
                return row()
                    .full_width()
                    .align_center()
                    .justify_center()
                    .child(button);
            };
            let line = column()
                .id(ElementId::new(&format!("commit {}", commit.id)))
                .full_width()
                .padding_xy(12.0, 0.0)
                .gap(2.0)
                .justify_center()
                .hover(Visual::background(palette.accent.with_alpha(0.10)))
                .interactive();
            if line.clicked() {
                chosen = Some(commit.clone());
            }
            let mut below = row().gap(6.0).align_center();
            if commit.local {
                below = below.child(badge(&tr!("Not pushed"), Tone::Neutral));
            }
            let about = format!("{} · {}", commit.author, commit.when);
            line.child(label(&*commit.subject).text_size(13.0).truncate())
                .child(below.child(muted(&about).truncate()))
        });
        if wants_more {
            self.commits = count + work::PAGE;
        }
        if chosen.is_some() {
            self.commit = chosen;
            self.file = None;
        }
        column()
            .grow(1.0)
            .full_width()
            .child(list.grow(1.0).full_width())
    }

    fn one_commit(&mut self, cx: &mut Cx, checkout: &Checkout, commit: &Commit) -> Element {
        let waker = self.waker(cx);
        let (dir, simulate) = (checkout.path.clone(), self.simulate);
        let (shown, id) = (checkout.clone(), commit.id.clone());
        let key = (dir.clone(), id.clone());
        self.committed.want(waker.as_ref(), key, move || {
            if simulate {
                return Ok(sample::state(&shown).uncommitted);
            }
            work::changes(&dir, &Span::commit(&dir, &id)?)
        });
        let back = btn(&tr!("Back"), Variant::Ghost, Size::Sm).id("all commits");
        if back.clicked() {
            self.commit = None;
            self.file = None;
        }
        let about = format!("{} · {}", commit.author, commit.when);
        let head = column()
            .full_width()
            .shrink(0.0)
            .padding_xy(12.0, 4.0)
            .gap(4.0)
            .child(
                row()
                    .align_center()
                    .gap(8.0)
                    .child(back)
                    .child(muted(commit.id.get(..8).unwrap_or(&commit.id))),
            )
            .child(label(&*commit.subject).medium())
            .child(muted(&about));
        let head = if commit.body.is_empty() {
            head
        } else {
            let body = label(&*commit.body).text_size(12.5);
            head.child(scroll_y("commit text").max_height(140.0).child(body))
        };
        let files = match self.committed.get() {
            Some(((_, id), Ok(files))) if *id == commit.id => files.clone(),
            Some((_, Err(error))) => return head.child(muted(error)),
            _ => return head.child(muted(&tr!("Reading the commit…"))),
        };
        column()
            .grow(1.0)
            .full_width()
            .child(head)
            .child(self.files(&files, None))
    }

    /// The change that is chosen in the list that is shown.
    fn chosen(&self, state: &State) -> Option<Change> {
        let files = match self.list {
            List::All => &state.all,
            List::Uncommitted => &state.uncommitted,
            List::History => {
                let commit = self.commit.as_ref()?;
                let ((_, id), files) = self.committed.get()?;
                files.ok().filter(|_| *id == commit.id)?
            }
        };
        let path = self.file.as_ref()?;
        files.iter().find(|file| file.path == *path).cloned()
    }

    fn right(&mut self, cx: &mut Cx, scene: &Scene, checkout: &Checkout, state: &State) -> Element {
        let Some(change) = self.chosen(state) else {
            let (title, text) = if self.list == List::History {
                (
                    tr!("No file chosen"),
                    tr!("Choose a commit to see what it changed."),
                )
            } else {
                (
                    tr!("No changes"),
                    tr!("What is changed in this folder shows up here."),
                )
            };
            return column()
                .full_size()
                .justify_center()
                .child(empty_state(&title, &text, None));
        };
        let takes = |name: &str| (model::PLUGIN.takes)(Path::new(name));
        let models = [
            change.how != How::Added && takes(change.from.as_deref().unwrap_or(&change.path)),
            change.how != How::Deleted && takes(&change.path),
        ];
        let model = models.contains(&true);
        let has_page = model || Page::of(&change.path).is_some();
        let all = if has_page {
            &Shown::ALL[..]
        } else {
            &Shown::ALL[..3]
        };
        let labels: Vec<String> = all.iter().map(|s| s.label()).collect();
        let names: Vec<&str> = labels.iter().map(String::as_str).collect();
        // A picture has nothing else to show.
        let mut shown = self.shown;
        if model {
            shown = self.model_shown.unwrap_or(Shown::Preview);
        } else if Page::of(&change.path) == Some(Page::Picture) && !change.path.ends_with(".svg") {
            shown = Shown::Preview;
        } else if !has_page && shown == Shown::Preview {
            shown = Shown::Diff;
        }
        let at = all.iter().position(|one| *one == shown).unwrap_or(0);
        let choice = segmented("shown", &names, at).shrink(0.0);
        if let Some(at) = choice.selected() {
            if model {
                self.model_shown = Some(all[at]);
            } else {
                self.shown = all[at];
            }
        }
        let name = match &change.from {
            Some(from) => format!("{from} → {}", change.path),
            None => change.path.clone(),
        };
        let mut head = row()
            .full_width()
            .shrink(0.0)
            .padding_xy(12.0, 8.0)
            .gap(10.0)
            .align_center()
            .child(letter(change.how))
            .child(label(name).medium().truncate())
            .children(change.lines.map(counts))
            .child(spacer());
        let mut controls = row().gap(10.0).align_center().shrink(0.0);
        if self.list == List::Uncommitted {
            controls = controls.children(self.file_actions(scene, checkout, &change));
        }
        controls = controls.child(choice);
        if shown == Shown::Diff {
            let look = if self.split {
                Variant::Secondary
            } else {
                Variant::Ghost
            };
            let split = ui_icon_button("split", UiIcon::Columns, look, Size::Sm).id("split");
            if split.clicked() {
                self.split = !self.split;
            }
            controls = controls.child(tip("split tip", &tr!("Side by side"), split));
        }
        // In a narrow window the name gets a line of its own.
        let narrow = cx
            .rect_of("file-view")
            .is_some_and(|rect| rect.width < 520.0);
        let below = if narrow {
            Some(controls.padding_edges(Edges {
                left: 12.0,
                bottom: 8.0,
                ..Edges::default()
            }))
        } else {
            head = head.child(controls);
            None
        };
        let key = self.file_key(checkout, state, &change);
        let content = if model && shown == Shown::Preview {
            self.model_preview(cx, key, models)
        } else {
            self.read_file(cx, key);
            self.content(cx, checkout, &change, shown)
        };
        let line = current_theme().palette.line;
        column()
            .id("file-view")
            .full_size()
            .child(head)
            .children(below)
            .child(div().full_width().height(1.0).shrink(0.0).background(line))
            .child(content)
    }

    fn file_actions(
        &mut self,
        scene: &Scene,
        checkout: &Checkout,
        change: &Change,
    ) -> Option<Element> {
        if scene.is_copy(checkout) {
            return None;
        }
        if change.how == How::Conflict {
            let done = btn(&tr!("Mark as resolved"), Variant::Outline, Size::Sm)
                .id("resolved")
                .disabled(scene.busy);
            if done.clicked() {
                let op = Op::Resolve(change.path.clone());
                self.wish = Some(Wish::Do(checkout.clone(), op));
            }
            return Some(done);
        }
        let discard = ui_icon_button("discard file", UiIcon::Undo, Variant::Ghost, Size::Sm)
            .id("discard file")
            .disabled(scene.busy);
        if discard.clicked() {
            self.discard(vec![change.clone()]);
        }
        Some(tip(
            "discard file tip",
            &tr!("Discard the changes in this file"),
            discard,
        ))
    }

    fn file_key(&self, checkout: &Checkout, state: &State, change: &Change) -> FileKey {
        let commit = self.commit.as_ref().filter(|_| self.list == List::History);
        let commit = commit.map(|commit| commit.id.clone());
        let info = std::fs::symlink_metadata(checkout.path.join(&change.path));
        let info = info.ok().filter(|_| commit.is_none());
        FileKey {
            path: checkout.path.clone(),
            list: self.list,
            base: match self.list {
                List::All => state.base.clone().unwrap_or_else(|| state.head.clone()),
                List::Uncommitted => state.head.clone(),
                List::History => String::new(),
            },
            commit,
            change: change.clone(),
            stamp: info.and_then(|info| Some((info.modified().ok()?, info.len()))),
        }
    }

    fn model_preview(&mut self, cx: &mut Cx, key: FileKey, there: [bool; 2]) -> Element {
        let before = (self.page_before && there[0]) || !there[1];
        let mut content = column().grow(1.0).full_width();
        if there == [true; 2] {
            content = content.child(self.side_choice(before));
        }
        let wanted = (key.clone(), before);
        self.model
            .want(self.waker(cx).as_ref(), wanted.clone(), move || {
                work::model(&key.path, &key.span()?, &key.change, before).map(ModelView::snapshot)
            });
        let view = match self.model.get() {
            Some((key, Err(error))) if *key == wanted => {
                empty_state(&tr!("No preview"), error, None)
            }
            Some((key, Ok(_))) if *key == wanted => self
                .model
                .value_mut()
                .expect("loaded model")
                .view(cx, "changes"),
            _ => muted(&tr!("Reading model…")),
        };
        content.child(view)
    }

    fn side_choice(&mut self, before: bool) -> Element {
        let before_label = tr!("Before");
        let after_label = tr!("After");
        let choice = segmented(
            "page side",
            &[before_label.as_str(), after_label.as_str()],
            usize::from(!before),
        );
        if let Some(at) = choice.selected() {
            self.page_before = at == 0;
        }
        row().padding(8.0).shrink(0.0).child(choice)
    }

    fn read_file(&mut self, cx: &Cx, key: FileKey) {
        let waker = self.waker(cx);
        let simulate = self.simulate;
        self.opened.want(waker.as_ref(), key.clone(), move || {
            if simulate {
                return Ok(sample::open(&key.change));
            }
            work::open(&key.path, &key.span()?, &key.change)
        });
        self.make_pages();
    }

    /// Documents are read on the thread, and their views belong to this one.
    fn make_pages(&mut self) {
        let Some((key, Ok(_))) = self.opened.get() else {
            return;
        };
        if self.pages_of.as_ref() == Some(key) {
            return;
        }
        let key = key.clone();
        let look = match Page::of(&key.change.path) {
            Some(Page::Html) => Look::Page,
            _ => Look::Reader,
        };
        if let Some(opened) = self.opened.value_mut() {
            self.pages = opened.pages.each_mut().map(|page| {
                let mut view = DocumentView::new(page.take()?);
                view.look = look;
                Some(view)
            });
            self.pages_of = Some(key);
        }
    }

    fn content(
        &mut self,
        cx: &mut Cx,
        checkout: &Checkout,
        change: &Change,
        shown: Shown,
    ) -> Element {
        let say = |title: &str, text: &str| {
            column()
                .grow(1.0)
                .full_width()
                .justify_center()
                .child(empty_state(title, text, None))
        };
        match self.opened.get() {
            Some((key, Err(error))) if key.change == *change => {
                return say(&tr!("Git can't show this file"), error);
            }
            Some((key, Ok(_)))
                if key.path == checkout.path
                    && key.list == self.list
                    && key.change.path == change.path => {}
            _ => {
                return column()
                    .grow(1.0)
                    .padding(16.0)
                    .child(muted(&tr!("Reading…")));
            }
        }
        let lang = language(&change.path);
        // Each file and version keeps its own place while others are looked at.
        let id = format!("{shown:?} {} {}", checkout.path.display(), change.path);
        let split = self.split;
        let mut before = self.page_before;
        let Some((_, Ok(file))) = self.opened.get() else {
            return column();
        };
        let side = |side: &Side, missing: &str| match side {
            Side::Missing => say(&tr!("No file"), missing),
            Side::Other(why) => say(&tr!("Not shown"), why),
            Side::Text(diff) if diff.lines().is_empty() => say(
                &tr!("Nothing to show"),
                &tr!("No lines differ, or the file is empty."),
            ),
            Side::Text(diff) => diff_view(&id, lang, diff, split && shown == Shown::Diff),
        };
        match shown {
            Shown::Diff => side(&file.diff, ""),
            Shown::Before => side(&file.sides[0], &tr!("The file is new.")),
            Shown::After => side(&file.sides[1], &tr!("The file was deleted.")),
            Shown::Preview => {
                let there = self.pages.each_ref().map(Option::is_some);
                before = (before && there[0]) || !there[1];
                let Some(page) = &mut self.pages[usize::from(!before)] else {
                    return say(
                        &tr!("No preview"),
                        &tr!("The file is too large or can't be read."),
                    );
                };
                // Links lead out of what is previewed.
                drop(page.take_link());
                let view = page.view(cx, &format!("{id} {before}"));
                let content = column().grow(1.0).full_width();
                if there != [true; 2] {
                    return content.child(view);
                }
                content.child(self.side_choice(before)).child(view)
            }
        }
    }
}

/// `child` with a hint while the mouse is over it.
pub(crate) fn tip(id: &str, text: &str, child: Element) -> Element {
    g1::uic::tooltip(id, text, "", child).shrink(0.0)
}

fn letter(how: How) -> Element {
    let theme = current_theme();
    let tone = match how {
        How::Added => Tone::Success,
        How::Deleted | How::Conflict => Tone::Danger,
        How::Modified => Tone::Warning,
        How::Renamed => Tone::Accent,
    };
    row()
        .width(14.0)
        .shrink(0.0)
        .align(Align::Center)
        .justify_center()
        .child(
            label(how.letter())
                .text_size(12.0)
                .medium()
                .text_color(tone_text(&theme, tone)),
        )
}

/// The checkouts of a project: for each agent the folders that are repositories, at the places
/// `places` gives, or the project's own when it has no agents.
pub(crate) fn checkouts(
    folders: &[(String, PathBuf)],
    agents: &[String],
    places: impl Fn(&str) -> Vec<PathBuf>,
    is_repository: impl Fn(&Path) -> bool,
) -> Vec<Checkout> {
    let nobody = [String::new()];
    let agents = if agents.is_empty() {
        &nobody[..]
    } else {
        agents
    };
    let mut found = Vec::new();
    for (index, agent) in agents.iter().enumerate() {
        for ((name, own), path) in folders.iter().zip(places(agent)) {
            let is_own = path == *own;
            // Folders that aren't repositories are shared, and the first agent has them already.
            if (is_own && index > 0) || !is_repository(&path) {
                continue;
            }
            found.push(Checkout {
                agent: agent.clone(),
                folder: name.clone(),
                origin: (!is_own).then(|| own.clone()),
                path,
            });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_agent_has_the_repositories_it_works_in() {
        let folders = ["app", "notes"].map(|name| (name.to_owned(), PathBuf::from(name)));
        let places = |agent: &str| match agent {
            "two" => vec!["trees/two/app".into(), "notes".into()],
            _ => vec!["app".into(), "notes".into()],
        };
        let is_repository = |path: &Path| path != Path::new("notes");
        let agents = ["one".to_owned(), "two".to_owned()];
        let found = checkouts(&folders, &agents, places, is_repository);
        let shape: Vec<_> = found
            .iter()
            .map(|c| (c.agent.as_str(), c.path.to_str(), c.origin.is_some()))
            .collect();
        assert_eq!(
            shape,
            [
                ("one", Some("app"), false),
                ("two", Some("trees/two/app"), true)
            ]
        );
        let alone = checkouts(&folders, &[], places, is_repository);
        assert!(alone.len() == 1 && alone[0].agent.is_empty());
    }

    #[test]
    fn the_language_comes_from_the_name() {
        let names = ["src/a.rs", "x.yml", "pkg/PKGBUILD", ".github/a.b/c"];
        assert_eq!(names.map(language), ["rs", "yaml", "sh", "c"]);
    }
}
