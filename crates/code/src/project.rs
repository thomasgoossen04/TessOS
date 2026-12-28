//! Projects and settings on disk. A project is a folder in `~/.local/share/tessos/code/projects` with
//! its `project.conf`, the files for agents in `files/` and the agents' `worktrees/`.

use g1::uic::tr;
use std::path::{Path, PathBuf};

use tess_ui::Appearance;

use crate::files;
use crate::git;
use crate::keys::Shortcuts;
use crate::kind::{Kind, Own};
use crate::tidy::Rules;

/// The least and most of the strip a column takes.
pub(crate) const WIDTHS: std::ops::RangeInclusive<f32> = 0.2..=1.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Folder {
    /// Its name in `files/` and `worktrees/`.
    pub name: String,
    pub path: PathBuf,
}

/// Where an agent runs that isn't on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Away {
    pub device: String,
    /// Its name there, which no other agent ever had, so that it never finds the work of another.
    pub id: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Agent {
    pub name: String,
    pub kind: Kind,
    pub session: String,
    /// The one the owner chose, or nothing for the one the program would take.
    pub model: String,
    /// Whether it ran before, so that there is a conversation to resume.
    pub started: bool,
    /// Its share of the strip's width.
    pub width: f32,
    pub away: Option<Away>,
}

/// The first agent works in the project's folders and is the boss of the others, which have worktrees.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Project {
    /// The name of its folder.
    pub id: String,
    pub name: String,
    pub folders: Vec<Folder>,
    pub agents: Vec<Agent>,
    /// The devices its agents may use.
    pub devices: Vec<String>,
    /// The ids of the plugins its agents may use.
    pub plugins: Vec<String>,
    /// Its agents get no pictures of the 3D models they make.
    pub unseen_models: bool,
}

/// `text` as a name for a file, a branch and a line in `project.conf`.
pub(crate) fn slug(text: &str) -> String {
    let text: String = text
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let text = text.trim_matches('-');
    if text.is_empty() { "project" } else { text }.to_owned()
}

/// `base`, or `base-2` and so on until `taken` says no.
fn unique(base: &str, taken: impl Fn(&str) -> bool) -> String {
    (1..)
        .map(|n| {
            if n == 1 {
                base.to_owned()
            } else {
                format!("{base}-{n}")
            }
        })
        .find(|name| !taken(name))
        .unwrap_or_default()
}

impl Project {
    pub(crate) fn parse(id: &str, text: &str) -> Project {
        let mut project = Project {
            id: id.into(),
            name: id.into(),
            ..Project::default()
        };
        for line in text.lines() {
            let Some((key, value)) = line.split_once(" = ") else {
                continue;
            };
            if key == "name" {
                project.name = value.into();
            } else if key == "devices" {
                project.devices = value.split_whitespace().map(str::to_owned).collect();
            } else if key == "plugins" {
                project.plugins = value.split_whitespace().map(str::to_owned).collect();
            } else if key == "unseen-models" {
                project.unseen_models = value == "yes";
            } else if let Some(name) = key.strip_prefix("agent-device.") {
                // It follows the line of its agent.
                if let Some((device, id)) = value.split_once(' ')
                    && let Some(agent) = project.agents.iter_mut().find(|a| a.name == name)
                {
                    agent.away = Some(Away {
                        device: device.into(),
                        id: id.into(),
                    });
                }
            } else if let Some(name) = key.strip_prefix("agent-model.") {
                if let Some(agent) = project.agents.iter_mut().find(|a| a.name == name) {
                    agent.model = value.into();
                }
            } else if let Some(name) = key.strip_prefix("folder.") {
                project.folders.push(Folder {
                    name: name.into(),
                    path: value.into(),
                });
            } else if let Some(name) = key.strip_prefix("agent.") {
                let words: Vec<&str> = value.split_whitespace().collect();
                if let [kind, session, started, width] = words[..] {
                    project.agents.push(Agent {
                        name: name.into(),
                        kind: Kind::from_id(kind),
                        session: session.into(),
                        model: String::new(),
                        started: started == "started",
                        width: width
                            .parse()
                            .unwrap_or(0.5_f32)
                            .clamp(*WIDTHS.start(), *WIDTHS.end()),
                        away: None,
                    });
                }
            }
        }
        project
    }

    pub(crate) fn file(&self) -> String {
        let mut text = format!("name = {}\n", self.name);
        for folder in &self.folders {
            text += &format!("folder.{} = {}\n", folder.name, folder.path.display());
        }
        for agent in &self.agents {
            text += &format!(
                "agent.{} = {} {} {} {:.3}\n",
                agent.name,
                agent.kind.id(),
                agent.session,
                if agent.started { "started" } else { "new" },
                agent.width
            );
            if !agent.model.is_empty() {
                text += &format!("agent-model.{} = {}\n", agent.name, agent.model);
            }
            if let Some(away) = &agent.away {
                text += &format!(
                    "agent-device.{} = {} {}\n",
                    agent.name, away.device, away.id
                );
            }
        }
        if !self.devices.is_empty() {
            text += &format!("devices = {}\n", self.devices.join(" "));
        }
        if !self.plugins.is_empty() {
            text += &format!("plugins = {}\n", self.plugins.join(" "));
        }
        if self.unseen_models {
            text += "unseen-models = yes\n";
        }
        text
    }

    pub(crate) fn is_boss(&self, agent: &str) -> bool {
        self.agents.first().is_some_and(|first| first.name == agent)
    }
}

/// The branch of an agent's worktrees.
pub(crate) fn branch(agent: &str) -> String {
    format!("code/{agent}")
}

/// Where the projects are.
#[derive(Debug, Clone)]
pub(crate) struct Store {
    pub root: PathBuf,
}

impl Store {
    /// The folder of the owner's other devices.
    pub(crate) fn devices(&self) -> PathBuf {
        self.root.join("devices")
    }

    fn dir(&self, project: &str) -> PathBuf {
        self.root.join("projects").join(project)
    }

    /// The files for agents of one folder of a project.
    pub(crate) fn files(&self, project: &str, folder: &Folder) -> PathBuf {
        self.dir(project).join("files").join(&folder.name)
    }

    pub(crate) fn worktree(&self, project: &str, agent: &str, folder: &Folder) -> PathBuf {
        self.dir(project)
            .join("worktrees")
            .join(agent)
            .join(&folder.name)
    }

    pub(crate) fn load(&self) -> Vec<Project> {
        let mut projects: Vec<Project> = std::fs::read_dir(self.root.join("projects"))
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let text = std::fs::read_to_string(entry.path().join("project.conf")).ok()?;
                Some(Project::parse(entry.file_name().to_str()?, &text))
            })
            .collect();
        projects.sort_by_key(|project| project.name.to_lowercase());
        projects
    }

    pub(crate) fn save(&self, project: &Project) -> Result<(), String> {
        let dir = self.dir(&project.id);
        std::fs::create_dir_all(&dir).map_err(|e| {
            tr!(
                "can't make {path}: {error}",
                path = dir.display(),
                error = e
            )
        })?;
        g1::fs::write_atomic(dir.join("project.conf"), project.file().as_bytes())
            .map_err(|e| tr!("can't save the project: {error}", error = e))
    }

    /// A project named `name`, or after its first folder.
    pub(crate) fn create(&self, name: &str, first: &Path) -> Result<Project, String> {
        let mut project = Project::default();
        self.add_folder(&mut project, first)?;
        project.name = match name.trim() {
            "" => project.folders[0].name.clone(),
            name => name.into(),
        };
        project.id = unique(&slug(&project.name), |id| self.dir(id).exists());
        self.save(&project)?;
        self.link(&project)?;
        Ok(project)
    }

    pub(crate) fn add_folder(&self, project: &mut Project, path: &Path) -> Result<(), String> {
        let path = path
            .canonicalize()
            .ok()
            .filter(|path| path.is_dir())
            .ok_or_else(|| tr!("There is no folder {path}.", path = path.display()))?;
        if path.to_str().is_none_or(|text| text.contains('\n')) {
            return Err(tr!("The name of that folder can't be written down."));
        }
        if project.folders.iter().any(|folder| folder.path == path) {
            return Err(tr!("The project has that folder already."));
        }
        git::is_repository(&path)?;
        let base = slug(&path.file_name().unwrap_or_default().to_string_lossy());
        let name = unique(&base, |name| project.folders.iter().any(|f| f.name == name));
        project.folders.push(Folder { name, path });
        Ok(())
    }

    /// Links the files for agents into one folder of a project and the worktrees of it.
    fn link_folder(&self, project: &str, folder: &Folder) -> Result<Vec<String>, String> {
        let trees = std::fs::read_dir(self.dir(project).join("worktrees"));
        let mut checkouts = vec![folder.path.clone()];
        checkouts.extend(
            trees
                .into_iter()
                .flatten()
                .filter_map(|agent| Some(agent.ok()?.path().join(&folder.name)))
                .filter(|tree| tree.is_dir()),
        );
        files::link(&checkouts, &self.files(project, folder), project)
    }

    /// Links the files for agents into the project's folders. Returns what has a file of its own in
    /// the way, as `folder/name`.
    pub(crate) fn link(&self, project: &Project) -> Result<Vec<String>, String> {
        let mut blocked = Vec::new();
        for folder in &project.folders {
            let names = self.link_folder(&project.id, folder)?;
            blocked.extend(names.iter().map(|name| format!("{}/{name}", folder.name)));
        }
        Ok(blocked)
    }

    /// Takes a folder out of the project and puts its files for agents back into it.
    pub(crate) fn remove_folder(&self, project: &mut Project, name: &str) -> Result<(), String> {
        if let Some(at) = project.folders.iter().position(|f| f.name == name) {
            let folder = &project.folders[at];
            let files = self.files(&project.id, folder);
            if folder.path.is_dir() {
                files::restore(&folder.path, &files, &project.id)?;
            } else if std::fs::read_dir(&files).is_ok_and(|mut left| left.next().is_some()) {
                return Err(tr!(
                    "{folder} is gone. Its files for agents are in {files}.",
                    folder = folder.path.display(),
                    files = files.display()
                ));
            }
            drop(std::fs::remove_dir(&files));
            project.folders.remove(at);
        }
        Ok(())
    }

    /// Forgets a project without agents. Its folders keep everything.
    pub(crate) fn remove(&self, project: &mut Project) -> Result<(), String> {
        if !project.agents.is_empty() {
            return Err(tr!("Close the project's agents first."));
        }
        while let Some(folder) = project.folders.first() {
            let name = folder.name.clone();
            self.remove_folder(project, &name)?;
            self.save(project)?;
        }
        let dir = self.dir(&project.id);
        std::fs::remove_file(dir.join("project.conf"))
            .map_err(|e| tr!("can't remove the project: {error}", error = e))?;
        // Only empty folders go; work that was kept stays.
        for inner in ["files", "worktrees", "agents", ""] {
            drop(std::fs::remove_dir(dir.join(inner)));
        }
        Ok(())
    }

    /// A free name for a new agent. Branches of closed agents whose work was kept count as taken.
    pub(crate) fn agent_name(&self, project: &Project, kind: &Kind) -> String {
        unique(kind.id(), |name| {
            project.agents.iter().any(|agent| agent.name == name)
                || self.dir(&project.id).join("worktrees").join(name).exists()
                || project
                    .folders
                    .iter()
                    .any(|folder| git::has_branch(&folder.path, &branch(name)))
        })
    }

    /// Per-agent runtime configuration outside the project's repositories.
    pub(crate) fn agent_dir(&self, project: &str, agent: &str) -> PathBuf {
        self.dir(project).join("agents").join(agent)
    }

    /// Where an agent works, folder by folder. Folders that aren't repositories are shared.
    pub(crate) fn places(&self, project: &Project, agent: &str) -> Vec<PathBuf> {
        project
            .folders
            .iter()
            .map(|folder| {
                let tree = self.worktree(&project.id, agent, folder);
                if project.is_boss(agent) || !tree.exists() {
                    folder.path.clone()
                } else {
                    tree
                }
            })
            .collect()
    }

    /// Makes the worktrees of a new agent that isn't the boss.
    pub(crate) fn make_worktrees(&self, project: &Project, agent: &str) -> Result<(), String> {
        for folder in &project.folders {
            if !git::is_repository(&folder.path)? {
                continue;
            }
            let tree = self.worktree(&project.id, agent, folder);
            let made = tree
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .map_err(|e| e.to_string())
                .and_then(|()| git::add_worktree(&folder.path, &branch(agent), &tree))
                .and_then(|()| self.link_folder(&project.id, folder).map(drop));
            if let Err(error) = made {
                drop(self.remove_worktrees(project, agent));
                return Err(tr!(
                    "No worktree of {folder}: {error}",
                    folder = folder.name,
                    error = error
                ));
            }
        }
        Ok(())
    }

    /// The folder with the worktrees of an agent.
    pub(crate) fn worktrees(&self, project: &str, agent: &str) -> PathBuf {
        self.dir(project).join("worktrees").join(agent)
    }

    /// The closed agents that still have worktrees.
    pub(crate) fn leftovers(&self, project: &Project) -> Vec<String> {
        let all = std::fs::read_dir(self.dir(&project.id).join("worktrees"));
        let mut left: Vec<String> = all
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| project.agents.iter().all(|agent| agent.name != *name))
            .collect();
        left.sort();
        left
    }

    /// The work that would be lost with the worktrees of an agent, a line for each folder.
    pub(crate) fn unmerged_work(&self, project: &Project, agent: &str) -> Vec<String> {
        let mut work = Vec::new();
        for folder in &project.folders {
            let tree = self.worktree(&project.id, agent, folder);
            match git::unmerged_work(&folder.path, &branch(agent), &tree) {
                Ok(lost) => work.extend(lost),
                Err(why) => work.push(why),
            }
        }
        let trees = std::fs::read_dir(self.worktrees(&project.id, agent));
        for tree in trees.into_iter().flatten().flatten() {
            if project
                .folders
                .iter()
                .all(|folder| *folder.name != *tree.file_name())
            {
                work.push(tr!(
                    "Of no folder of the project: {path}",
                    path = tree.path().display()
                ));
            }
        }
        work
    }

    /// Deletes the worktrees and branches of a closed agent with all work in them.
    pub(crate) fn discard(&self, project: &Project, agent: &str) -> Result<(), String> {
        if project.agents.iter().any(|open| open.name == agent) {
            return Err(tr!("{agent} is open.", agent = agent));
        }
        for folder in &project.folders {
            let tree = self.worktree(&project.id, agent, folder);
            if tree.exists() {
                let tree = tree.to_string_lossy();
                git::git(&folder.path, &["worktree", "remove", "--force", &tree])?;
            }
            if git::has_branch(&folder.path, &branch(agent)) {
                git::git(&folder.path, &["branch", "-D", &branch(agent)])?;
            }
        }
        drop(std::fs::remove_dir_all(self.agent_dir(&project.id, agent)));
        let trees = self.worktrees(&project.id, agent);
        match std::fs::remove_dir_all(&trees) {
            Err(e) if trees.exists() => Err(tr!(
                "can't delete {path}: {error}",
                path = trees.display(),
                error = e
            )),
            _ => Ok(()),
        }
    }

    /// Removes the worktrees of an agent, except those with work that would be lost. Returns why
    /// they stay.
    pub(crate) fn remove_worktrees(&self, project: &Project, agent: &str) -> Vec<String> {
        let mut kept = Vec::new();
        for folder in &project.folders {
            let tree = self.worktree(&project.id, agent, folder);
            let branch = branch(agent);
            if !tree.exists() && !git::has_branch(&folder.path, &branch) {
                continue;
            }
            if let Err(why) = git::remove_worktree(&folder.path, &branch, &tree) {
                kept.push(tr!(
                    "{why}. It stays in {folder}.",
                    why = why,
                    folder = tree.display()
                ));
            }
        }
        drop(std::fs::remove_dir(self.worktrees(&project.id, agent)));
        drop(std::fs::remove_dir_all(self.agent_dir(&project.id, agent)));
        kept
    }
}

/// What the owner chose, in `~/.config/tessos/code.conf`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Settings {
    /// The width of a new column, in percent of the strip.
    pub width: i64,
    pub font_size: i64,
    /// Opening a project again goes on with its agents' conversations, instead of new ones.
    pub keep_conversations: bool,
    /// Build folders over the limit are emptied.
    pub empty_builds: bool,
    /// The limit in gigabytes.
    pub build_limit: i64,
    /// The names of build folders, with a space between them.
    pub build_names: String,
    /// The theme on a system that has none for its desktop.
    pub look: Appearance,
    /// Arguments for the known programs, in the order of [`Kind::KNOWN`].
    pub arguments: [String; Kind::COUNT],
    /// The programs the owner added.
    pub own: Vec<Own>,
    pub shortcuts: Shortcuts,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            width: 50,
            font_size: 13,
            keep_conversations: true,
            empty_builds: true,
            build_limit: 50,
            build_names: "target".into(),
            look: Appearance::default(),
            arguments: Default::default(),
            own: Vec::new(),
            shortcuts: Shortcuts::default(),
        }
    }
}

impl Settings {
    pub(crate) fn parse(text: &str) -> Settings {
        let mut settings = Settings {
            look: Appearance::parse(text),
            ..Settings::default()
        };
        for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
            let (key, value) = (key.trim(), value.trim());
            match key {
                "width" => settings.width = value.parse().unwrap_or(50).clamp(20, 100),
                "font-size" => settings.font_size = value.parse().unwrap_or(13).clamp(8, 32),
                "conversations" => settings.keep_conversations = value != "new",
                "empty-build-folders" => settings.empty_builds = value != "off",
                "build-folder-limit" => {
                    settings.build_limit = value.parse().unwrap_or(50).clamp(5, 1000);
                }
                "build-folders" => settings.build_names = value.into(),
                _ => {
                    let Some((what, id)) = key.split_once('.') else {
                        continue;
                    };
                    let known = Kind::KNOWN.iter().position(|kind| kind.id() == id);
                    let own = settings.own.iter_mut().find(|own| own.id == id);
                    match (what, known, own) {
                        ("shortcut", _, _) => settings.shortcuts.read(id, value),
                        ("arguments", Some(at), _) => settings.arguments[at] = value.into(),
                        ("program", None, None) if slug(id) == id => settings.own.push(Own {
                            id: id.into(),
                            name: value.into(),
                            ..Own::default()
                        }),
                        ("command", _, Some(own)) => own.command = value.into(),
                        ("resume", _, Some(own)) => own.resume = value.into(),
                        _ => {}
                    }
                }
            }
        }
        settings
    }

    pub(crate) fn file(&self) -> String {
        let mut text = format!(
            "width = {}\nfont-size = {}\nconversations = {}\nempty-build-folders = {}\n\
             build-folder-limit = {}\nbuild-folders = {}\n{}",
            self.width,
            self.font_size,
            if self.keep_conversations {
                "keep"
            } else {
                "new"
            },
            if self.empty_builds { "on" } else { "off" },
            self.build_limit,
            self.build_names.trim(),
            self.look.file()
        );
        for (kind, arguments) in Kind::KNOWN.iter().zip(&self.arguments) {
            if !arguments.trim().is_empty() {
                text += &format!("arguments.{} = {}\n", kind.id(), arguments.trim());
            }
        }
        for own in &self.own {
            text += &format!("program.{} = {}\n", own.id, own.name);
            text += &format!("command.{} = {}\n", own.id, own.command.trim());
            if own.resumes() {
                text += &format!("resume.{} = {}\n", own.id, own.resume.trim());
            }
        }
        text + &self.shortcuts.file()
    }

    /// Adds a program of the owner's. Its id comes from its name, so that adding it again brings back
    /// the agents that ran it.
    pub(crate) fn add_own(&mut self, name: &str, command: &str, resume: &str) {
        let id = unique(&slug(&name.trim().to_lowercase()), |id| {
            !matches!(Kind::from_id(id), Kind::Own(_)) || self.own(id).is_some()
        });
        self.own.push(Own {
            id,
            name: name.trim().into(),
            command: command.trim().into(),
            resume: resume.trim().into(),
        });
    }

    /// Which build folders are emptied, and when.
    pub(crate) fn rules(&self) -> Rules {
        let names = self.build_names.split_whitespace();
        Rules {
            names: names.map(str::to_owned).collect(),
            limit: self
                .empty_builds
                .then_some(self.build_limit as u64 * 1_000_000_000),
        }
    }

    fn own(&self, id: &str) -> Option<&Own> {
        self.own.iter().find(|own| own.id == id)
    }

    pub(crate) fn name(&self, kind: &Kind) -> String {
        let own = self.own(kind.id()).map(|own| own.name.as_str());
        own.unwrap_or(kind.name()).to_owned()
    }

    /// Whether the program can go on with a conversation.
    pub(crate) fn resumes(&self, kind: &Kind) -> bool {
        match kind {
            Kind::Own(id) => self.own(id).is_some_and(Own::resumes),
            Kind::Claude | Kind::Codex | Kind::Antigravity | Kind::OpenCode => true,
        }
    }

    /// The name of a program on another device, and the owner's arguments for it.
    pub(crate) fn program_elsewhere(
        &self,
        kind: &Kind,
        resume: bool,
    ) -> Option<(String, Vec<String>)> {
        if let Kind::Own(id) = kind {
            return self.own(id)?.words(resume);
        }
        Some((kind.id().to_owned(), self.arguments(kind)))
    }

    /// The names of all programs, for looking which of them a device has.
    pub(crate) fn program_names(&self) -> Vec<String> {
        let own = self.own.iter().map(|own| Kind::Own(own.id.clone()));
        let all = Kind::KNOWN.into_iter().chain(own);
        all.filter_map(|kind| Some(self.program_elsewhere(&kind, false)?.0))
            .collect()
    }

    fn arguments(&self, kind: &Kind) -> Vec<String> {
        let given = Kind::KNOWN.iter().zip(&self.arguments);
        given
            .filter(|(known, _)| *known == kind)
            .flat_map(|(_, arguments)| arguments.split_whitespace())
            .map(str::to_owned)
            .collect()
    }

    /// The path of a program and the owner's arguments for it.
    pub(crate) fn program(
        &self,
        kind: &Kind,
        resume: bool,
    ) -> Result<(PathBuf, Vec<String>), String> {
        let missing = || tr!("{program} isn't installed.", program = self.name(kind));
        if let Kind::Own(id) = kind {
            let own = self.own(id).ok_or_else(|| {
                tr!(
                    "{id} isn't one of the programs. Add it under Settings to go on.",
                    id = id
                )
            })?;
            return own.start(resume).ok_or_else(missing);
        }
        Ok((kind.find().ok_or_else(missing)?, self.arguments(kind)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::{Scratch, commit};

    fn agent(name: &str) -> Agent {
        Agent {
            name: name.into(),
            kind: Kind::Claude,
            session: "s".into(),
            model: String::new(),
            started: true,
            width: 0.5,
            away: None,
        }
    }

    #[test]
    fn a_project_and_the_settings_survive_their_files() {
        let project = Project {
            id: "p".into(),
            name: "My = project".into(),
            folders: vec![Folder {
                name: "app".into(),
                path: "/home/alex/a = b".into(),
            }],
            agents: vec![
                agent("claude"),
                Agent {
                    kind: Kind::Own("gone".into()),
                    ..agent("gone")
                },
                Agent {
                    away: Some(Away {
                        device: "mac".into(),
                        id: "claude-2-ab12".into(),
                    }),
                    model: "opus".into(),
                    ..agent("claude-2")
                },
            ],
            devices: vec!["mac".into(), "pc".into()],
            plugins: vec!["preview".into(), "gone".into()],
            unseen_models: true,
        };
        assert_eq!(Project::parse("p", &project.file()), project);
        let mut settings = Settings {
            width: 70,
            empty_builds: false,
            build_limit: 80,
            build_names: "target node_modules".into(),
            look: Appearance::parse("theme=Zen\nmode=light\nseed=Teal\n"),
            ..Settings::default()
        };
        settings.arguments[1] = "--model a=b".into();
        assert_ne!(settings.look, Appearance::default());
        settings.add_own(" Qwen 3 ", "sh -c a=b", "--continue");
        settings.add_own("Claude", "claude --bare", "");
        settings.shortcuts.read("next", "Ctrl+= F6");
        assert_eq!(Settings::parse(&settings.file()), settings);
        assert_eq!(Settings::parse("width = 9000\n").width, 100);
    }

    #[test]
    fn programs_of_the_owner_have_ids_of_their_own() {
        let mut settings = Settings::default();
        settings.add_own("Qwen 3", "sh -c true", "");
        settings.add_own("qwen 3", "sh", "--continue");
        settings.add_own("Claude", "/nonexistent/claude", "");
        let ids: Vec<&str> = settings.own.iter().map(|own| own.id.as_str()).collect();
        assert_eq!(ids, ["qwen-3", "qwen-3-2", "claude-2"]);
        let kind = |id: &str| Kind::from_id(id);
        assert_eq!(settings.name(&kind("qwen-3")), "Qwen 3");
        assert_eq!(settings.name(&kind("claude")), "Claude Code");
        assert!(!settings.resumes(&kind("qwen-3")) && settings.resumes(&kind("qwen-3-2")));
        let (_, arguments) = settings.program(&kind("qwen-3"), false).expect("a shell");
        assert_eq!(arguments, ["-c", "true"]);
        assert!(settings.program(&kind("claude-2"), false).is_err());
        assert!(settings.program(&kind("gemini"), false).is_err());
    }

    #[test]
    fn only_later_agents_get_worktrees_of_every_repository() {
        let scratch = Scratch::new("project");
        let store = Store {
            root: scratch.0.join("data"),
        };
        let app = scratch.repository("app");
        let notes = scratch.0.join("notes");
        std::fs::create_dir(&notes).expect("notes");
        let mut project = store.create("", &app).expect("project");
        assert_eq!(project.name, "app");
        store.add_folder(&mut project, &notes).expect("folder");
        assert!(store.add_folder(&mut project, &notes).is_err());
        project.agents = vec![agent("claude"), agent("claude-2")];
        assert_eq!(store.agent_name(&project, &Kind::Claude), "claude-3");

        store.make_worktrees(&project, "claude-2").expect("trees");
        assert_eq!(
            store.places(&project, "claude"),
            [app.clone(), notes.clone()]
        );
        let places = store.places(&project, "claude-2");
        assert!(places[0].starts_with(&store.root) && places[0].join("readme").exists());
        assert_eq!(places[1], notes);

        commit(&places[0], "work", "x");
        assert_eq!(store.remove_worktrees(&project, "claude-2").len(), 1);
        project.agents.pop();
        assert_eq!(
            store.agent_name(&project, &Kind::Claude),
            "claude-3",
            "work was kept"
        );
        git::merge(&app, &branch("claude-2")).expect("merge");
        assert!(store.remove_worktrees(&project, "claude-2").is_empty());

        assert!(store.remove(&mut project).is_err(), "an agent is open");
        project.agents.clear();
        store.remove(&mut project).expect("remove");
        assert!(store.load().is_empty() && app.join("readme").exists());
    }
}
