//! The crates of a g1 checkout: their items, how names resolve, and what each block exports.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use g1::HashMap;

use crate::parse::{Import, Item, Kind, parse_file};

/// Chains of re-exports longer than this are cycles.
const MAX_DEPTH: usize = 8;

g1::error! {
    /// Why a checkout can't be read.
    pub(crate) enum Error {
        Read { path: PathBuf, cause: std::io::Error } => "can't read {path:?}: {cause}",
        NoBlocks { path: PathBuf } => "no g1 crates in {path:?}",
    }
}

pub(crate) struct SourceFile {
    /// Relative to the root of the checkout, with `/`.
    pub(crate) path: String,
    pub(crate) text: String,
}

impl SourceFile {
    /// The 1-based line of byte `at`.
    pub(crate) fn line(&self, at: usize) -> usize {
        self.text[..at].matches('\n').count() + 1
    }
}

pub(crate) struct Crate {
    /// The folder in `crates/`, which is also the module in `g1`.
    pub(crate) block: String,
    pub(crate) version: String,
    pub(crate) description: String,
    pub(crate) files: Vec<SourceFile>,
    /// Item 0 is the crate's root module.
    pub(crate) items: Vec<Item>,
    /// For each type or trait, its impls in this crate.
    pub(crate) impls: HashMap<usize, Vec<usize>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ItemId {
    pub(crate) krate: usize,
    pub(crate) item: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Target {
    Item(ItemId),
    /// Something from a crate outside g1, by its path.
    External(String),
}

/// A name users of a block can write.
#[derive(Clone, Debug)]
pub(crate) struct Export {
    pub(crate) krate: usize,
    /// The path within the block: `TextField` or `store::Scope`.
    pub(crate) path: String,
    pub(crate) target: Target,
    pub(crate) feature: Option<String>,
}

pub(crate) struct Library {
    pub(crate) root: PathBuf,
    pub(crate) crates: Vec<Crate>,
    pub(crate) exports: Vec<Export>,
}

impl Library {
    pub(crate) fn open(root: &Path) -> Result<Library, Error> {
        let folder = root.join("crates");
        let mut dirs = list(&folder)?;
        dirs.retain(|dir| dir.join("src/lib.rs").is_file() && !dir.ends_with("g1"));
        if dirs.is_empty() {
            return Err(Error::NoBlocks { path: folder });
        }
        let crates = g1::parallel_map(&dirs, |dir| read_crate(root, dir));
        let mut library = Library {
            root: root.to_path_buf(),
            crates: crates.into_iter().collect::<Result<_, _>>()?,
            exports: Vec::new(),
        };
        library
            .crates
            .sort_by_key(|krate| (krate.block != "core", krate.block.clone()));
        library.link_impls();
        for krate in library.blocks() {
            let mut exports = Vec::new();
            library.collect_exports(ItemId { krate, item: 0 }, "", krate, 0, &mut exports);
            let mut seen = HashSet::new();
            exports.retain(|e: &Export| seen.insert((e.path.clone(), e.target.clone())));
            library.exports.extend(exports);
        }
        Ok(library)
    }

    /// The building blocks: every crate but the ones that hold a block's proc macros.
    pub(crate) fn blocks(&self) -> Vec<usize> {
        (0..self.crates.len())
            .filter(|i| !self.crates[*i].block.ends_with("-macros"))
            .collect()
    }

    pub(crate) fn block(&self, name: &str) -> Option<usize> {
        self.blocks()
            .into_iter()
            .find(|i| self.crates[*i].block == name)
    }

    pub(crate) fn item(&self, id: ItemId) -> &Item {
        &self.crates[id.krate].items[id.item]
    }

    pub(crate) fn file(&self, id: ItemId) -> &SourceFile {
        &self.crates[id.krate].files[self.item(id).file]
    }

    /// `crates/ui/src/cx.rs:12`
    pub(crate) fn location(&self, id: ItemId) -> String {
        let file = self.file(id);
        format!("{}:{}", file.path, file.line(self.item(id).start))
    }

    pub(crate) fn source(&self, id: ItemId) -> String {
        crate::parse::dedent(&self.file(id).text, self.item(id).span.clone())
    }

    pub(crate) fn exports_of(&self, krate: usize) -> impl Iterator<Item = &Export> {
        self.exports.iter().filter(move |e| e.krate == krate)
    }

    /// `ui::TextField`, the form every command takes.
    pub(crate) fn path_of(&self, export: &Export) -> String {
        format!("{}::{}", self.crates[export.krate].block, export.path)
    }

    /// The module an item is written in and its name: `ui::controls::TextField`.
    pub(crate) fn internal_path(&self, id: ItemId) -> String {
        let krate = &self.crates[id.krate];
        let mut names = Vec::new();
        let mut at = id.item;
        while at != 0 {
            names.push(krate.items[at].name.as_str());
            at = krate.items[at].parent;
        }
        names.push(&krate.block);
        names.reverse();
        names.join("::")
    }

    fn children(&self, id: ItemId) -> impl Iterator<Item = ItemId> + '_ {
        let children = self.item(id).children.iter();
        children.map(move |item| ItemId { item: *item, ..id })
    }

    /// The impl blocks of a type.
    pub(crate) fn impls(&self, id: ItemId) -> Vec<ItemId> {
        let impls = self.crates[id.krate].impls.get(&id.item);
        impls
            .into_iter()
            .flatten()
            .map(|item| ItemId { item: *item, ..id })
            .collect()
    }

    /// The impl blocks of a trait in its own crate, as indices of its items.
    pub(crate) fn impls_of_trait(&self, id: ItemId) -> Vec<usize> {
        let items = self.crates[id.krate].items.iter().enumerate();
        let named = items.filter(|(_, item)| {
            item.kind == Kind::Impl && item.trait_path.last() == Some(&self.item(id).name)
        });
        named
            .filter(|(_, item)| {
                let module = ItemId {
                    item: item.parent,
                    ..id
                };
                let found = self.resolve(module, &item.trait_path, 0);
                found.contains(&Target::Item(id))
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// The fields, variants, methods and constants users can reach through an item.
    pub(crate) fn members(&self, id: ItemId) -> Vec<ItemId> {
        let is_trait = self.item(id).kind == Kind::Trait;
        let mut members: Vec<ItemId> = self.children(id).collect();
        if !is_trait && self.item(id).kind != Kind::Mod {
            for block in self.impls(id) {
                if self.item(block).trait_path.is_empty() {
                    members.extend(self.children(block));
                }
            }
        }
        members.retain(|member| {
            let item = self.item(*member);
            (item.public || is_trait) && !item.hidden && !matches!(item.kind, Kind::Use)
        });
        members
    }

    fn link_impls(&mut self) {
        for krate in 0..self.crates.len() {
            let mut links = Vec::new();
            for (i, item) in self.crates[krate].items.iter().enumerate() {
                if item.kind != Kind::Impl {
                    continue;
                }
                let module = ItemId {
                    krate,
                    item: item.parent,
                };
                for target in self.resolve(module, &item.self_path, 0) {
                    if let Target::Item(id) = target
                        && id.krate == krate
                        && self.item(id).kind.is_type()
                    {
                        links.push((id.item, i));
                        break;
                    }
                }
            }
            for (item, block) in links {
                self.crates[krate]
                    .impls
                    .entry(item)
                    .or_default()
                    .push(block);
            }
        }
    }

    /// What `path` names when written in `module`. A name can be a type and a macro at once.
    pub(crate) fn resolve(&self, module: ItemId, path: &[String], depth: usize) -> Vec<Target> {
        let Some((first, rest)) = path.split_first() else {
            return Vec::new();
        };
        if depth > MAX_DEPTH {
            return Vec::new();
        }
        let root = ItemId { item: 0, ..module };
        let mut found = match first.as_str() {
            "crate" => vec![Target::Item(root)],
            "self" => vec![Target::Item(module)],
            "super" => vec![Target::Item(ItemId {
                item: self.item(module).parent,
                ..module
            })],
            name => self.lookup(module, name, depth),
        };
        if found.is_empty() {
            let block = first.strip_prefix("g1_").unwrap_or("").replace('_', "-");
            match self.crates.iter().position(|krate| krate.block == block) {
                Some(krate) => found.push(Target::Item(ItemId { krate, item: 0 })),
                None => return vec![Target::External(path.join("::"))],
            }
        }
        for name in rest {
            let mut next = Vec::new();
            for target in found {
                match target {
                    Target::Item(id) if self.item(id).kind == Kind::Mod => {
                        next.extend(self.lookup(id, name, depth));
                    }
                    Target::External(path) => {
                        next.push(Target::External(format!("{path}::{name}")));
                    }
                    Target::Item(_) => {}
                }
            }
            found = next;
        }
        let mut seen = HashSet::new();
        found.retain(|target| seen.insert(target.clone()));
        found
    }

    fn lookup(&self, module: ItemId, name: &str, depth: usize) -> Vec<Target> {
        let mut found = Vec::new();
        for id in self.children(module) {
            let item = self.item(id);
            match item.kind {
                Kind::Impl => {}
                Kind::Use => {
                    for import in &item.imports {
                        if import.name == name {
                            found.extend(self.resolve(module, &import.path, depth + 1));
                        } else if import.glob {
                            for target in self.resolve(module, &import.path, depth + 1) {
                                if let Target::Item(id) = target
                                    && self.item(id).kind == Kind::Mod
                                    && id != module
                                {
                                    found.extend(self.lookup(id, name, depth + 1));
                                }
                            }
                        }
                    }
                }
                _ if item.name == name => found.push(Target::Item(id)),
                _ => {}
            }
        }
        found
    }

    fn collect_exports(
        &self,
        module: ItemId,
        prefix: &str,
        krate: usize,
        depth: usize,
        out: &mut Vec<Export>,
    ) {
        if depth > MAX_DEPTH {
            return;
        }
        for id in self.children(module) {
            let item = self.item(id);
            if !item.public || item.hidden {
                continue;
            }
            match item.kind {
                Kind::Impl => {}
                Kind::Use => {
                    for import in &item.imports {
                        self.export_import(module, import, prefix, krate, depth, item, out);
                    }
                }
                _ => {
                    let export = Export {
                        krate,
                        path: format!("{prefix}{}", item.name),
                        target: Target::Item(id),
                        feature: item.feature.clone(),
                    };
                    self.push_export(export, depth, out);
                }
            }
        }
        if module.item == 0 && prefix.is_empty() {
            for (i, item) in self.crates[krate].items.iter().enumerate() {
                if item.exported_macro && item.parent != 0 && !item.hidden {
                    out.push(Export {
                        krate,
                        path: item.name.clone(),
                        target: Target::Item(ItemId { krate, item: i }),
                        feature: item.feature.clone(),
                    });
                }
            }
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn export_import(
        &self,
        module: ItemId,
        import: &Import,
        prefix: &str,
        krate: usize,
        depth: usize,
        item: &Item,
        out: &mut Vec<Export>,
    ) {
        for target in self.resolve(module, &import.path, 0) {
            if import.glob {
                if let Target::Item(id) = target {
                    self.collect_exports(id, prefix, krate, depth + 1, out);
                }
                continue;
            }
            let export = Export {
                krate,
                path: format!("{prefix}{}", import.name),
                target,
                feature: item.feature.clone(),
            };
            self.push_export(export, depth, out);
        }
    }

    fn push_export(&self, export: Export, depth: usize, out: &mut Vec<Export>) {
        let (krate, target) = (export.krate, export.target.clone());
        let prefix = format!("{}::", export.path);
        out.push(export);
        if let Target::Item(id) = target
            && self.item(id).kind == Kind::Mod
        {
            self.collect_exports(id, &prefix, krate, depth + 1, out);
        }
    }
}

/// The entries of a folder, sorted by name.
pub(crate) fn list(folder: &Path) -> Result<Vec<PathBuf>, Error> {
    let error = |cause| Error::Read {
        path: folder.to_path_buf(),
        cause,
    };
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(error)? {
        paths.push(entry.map_err(error)?.path());
    }
    paths.sort();
    Ok(paths)
}

pub(crate) fn read(path: &Path) -> Result<String, Error> {
    std::fs::read_to_string(path)
        .map(|text| text.replace("\r\n", "\n"))
        .map_err(|cause| Error::Read {
            path: path.to_path_buf(),
            cause,
        })
}

/// `path` relative to `root`, with `/` on every platform.
pub(crate) fn relative(root: &Path, path: &Path) -> String {
    let path = path.strip_prefix(root).unwrap_or(path);
    path.to_string_lossy().replace('\\', "/")
}

fn read_crate(root: &Path, dir: &Path) -> Result<Crate, Error> {
    let manifest = read(&dir.join("Cargo.toml"))?;
    let block = dir.file_name().unwrap_or_default().to_string_lossy();
    let mut krate = Crate {
        block: block.into_owned(),
        version: manifest_field(&manifest, "version"),
        description: manifest_field(&manifest, "description"),
        files: Vec::new(),
        items: vec![Item::new(Kind::Mod, "", 0)],
        impls: HashMap::default(),
    };
    let src = dir.join("src");
    read_module(root, &src.join("lib.rs"), &src, 0, &mut krate)?;
    Ok(krate)
}

/// Reads a module's file and those of the modules it declares; `folder` is where these are.
fn read_module(
    root: &Path,
    path: &Path,
    folder: &Path,
    module: usize,
    krate: &mut Crate,
) -> Result<(), Error> {
    let text = read(path)?;
    let file = krate.files.len();
    let first = krate.items.len();
    parse_file(&text, file, module, &mut krate.items);
    krate.files.push(SourceFile {
        path: relative(root, path),
        text,
    });
    for id in first..krate.items.len() {
        if !krate.items[id].external {
            continue;
        }
        let mut folder = folder.to_path_buf();
        let mut parents = Vec::new();
        let mut parent = krate.items[id].parent;
        while parent != module {
            parents.push(krate.items[parent].name.clone());
            parent = krate.items[parent].parent;
        }
        folder.extend(parents.iter().rev());
        let name = krate.items[id].name.clone();
        let inside = folder.join(&name);
        let beside = folder.join(format!("{name}.rs"));
        let path = if beside.is_file() {
            beside
        } else {
            inside.join("mod.rs")
        };
        if path.is_file() {
            read_module(root, &path, &inside, id, krate)?;
        }
    }
    Ok(())
}

fn manifest_field(manifest: &str, key: &str) -> String {
    let lines = manifest.lines().skip_while(|line| *line != "[package]");
    for line in lines.skip(1).take_while(|line| !line.starts_with('[')) {
        if let Some((name, value)) = line.split_once('=')
            && name.trim() == key
        {
            return value.trim().trim_matches('"').to_string();
        }
    }
    String::new()
}
