//! What the Changes view shows of the sample projects.

use g1::doc::{Document, markdown};
use g1::uic::Diff;

use crate::work::{Branch, Change, Checkout, Commit, How, Opened, Page, Side, State};

const RUST_BEFORE: &str = "//! Beds and what grows in them.

pub struct Bed {
    pub name: String,
    pub plants: Vec<Plant>,
}

impl Bed {
    /// How much water the bed needs in a day, in liters.
    pub fn water(&self) -> f32 {
        self.plants.iter().map(|plant| plant.water).sum()
    }
}
";
const RUST_PATCH: &str = "@@ -1,13 +1,17 @@
 //! Beds and what grows in them.
 
 pub struct Bed {
     pub name: String,
     pub plants: Vec<Plant>,
+    /// Liters of rain since the bed was watered.
+    pub rain: f32,
 }
 
 impl Bed {
-    /// How much water the bed needs in a day, in liters.
+    /// How much water the bed needs today, in liters.
     pub fn water(&self) -> f32 {
-        self.plants.iter().map(|plant| plant.water).sum()
+        let thirst: f32 = self.plants.iter().map(|plant| plant.water).sum();
+        (thirst - self.rain).max(0.0)
     }
 }
";
const NOTES: &str = "# Garden

Plans a garden and says **what to water**.

| Plant | Water |
|-------|------:|
| Basil | 0.3 l |
| Tomato | 1.2 l |

- [x] Count the rain
- [ ] Remind in the morning
";

fn change(path: &str, how: How, lines: (usize, usize)) -> Change {
    Change {
        path: path.into(),
        how,
        lines: Some(lines),
        untracked: how == How::Added,
        unstaged: true,
        ..Change::default()
    }
}

pub(crate) fn state(checkout: &Checkout) -> State {
    let changes = vec![
        change("NOTES.md", How::Added, (11, 0)),
        change("src/bed.rs", How::Modified, (5, 2)),
    ];
    let head = "3f9c2ab17d".to_owned();
    if checkout.origin.is_some() {
        return State {
            branch: Some(format!("code/{}", checkout.agent)),
            head,
            uncommitted: changes[..1].to_vec(),
            base: Some("9ac01be442".into()),
            all: changes,
            unmerged: 1,
            ..State::default()
        };
    }
    State {
        branch: Some("main".into()),
        head,
        upstream: Some("origin/main".into()),
        ahead: 1,
        uncommitted: changes,
        remotes: vec!["origin".into()],
        ..State::default()
    }
}

pub(crate) fn log() -> Vec<Commit> {
    let commit = |id: &str, subject: &str, when: &str, local| Commit {
        id: id.into(),
        subject: subject.into(),
        author: "Alex".into(),
        when: when.into(),
        local,
        ..Commit::default()
    };
    vec![
        commit("3f9c2ab17d", "Count the rain", "2 hours ago", true),
        commit("9ac01be442", "Give beds a name", "yesterday", false),
        commit("77d0e4f1c3", "Start the garden", "3 days ago", false),
    ]
}

pub(crate) fn branches() -> Vec<Branch> {
    let branch = |name: &str, remote, elsewhere| Branch {
        name: name.into(),
        remote,
        elsewhere,
    };
    vec![
        branch("code/codex", false, true),
        branch("greenhouse", false, false),
        branch("origin/compost", true, false),
    ]
}

/// The page beside the agent of the sample project that has one.
pub(crate) fn page() -> Document {
    Document::html(&markdown(NOTES))
}

pub(crate) fn open(change: &Change) -> Opened {
    if Page::of(&change.path).is_some() {
        return Opened {
            diff: Side::Text(Diff::file(NOTES)),
            sides: [Side::Missing, Side::Text(Diff::file(NOTES))],
            pages: [None, Some(page())],
        };
    }
    let diff = Diff::parse(RUST_PATCH);
    let after: String = diff
        .lines()
        .iter()
        .filter(|line| line.new.is_some())
        .map(|line| line.text.clone() + "\n")
        .collect();
    Opened {
        diff: Side::Text(diff),
        sides: [
            Side::Text(Diff::file(RUST_BEFORE)),
            Side::Text(Diff::file(&after)),
        ],
        pages: [None, None],
    }
}
