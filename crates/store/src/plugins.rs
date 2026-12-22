//! Installing, removing and switching the packages that are plugins, which takes more than pacman.

use std::path::Path;

use tess_plugins::{Owner, Plugin};
use tess_store::pacman;

/// The plugin that `package` installs, if it is one.
pub(crate) fn of_package(package: &str) -> Option<Plugin> {
    tess_plugins::all()
        .into_iter()
        .find(|plugin| plugin.package == package)
}

pub(crate) fn owner() -> Result<Owner, String> {
    let home = std::env::var_os("HOME").ok_or("HOME is unset")?;
    Ok(Owner::new(Path::new(&home)))
}

fn root(password: &str, commands: Vec<Vec<String>>) -> Result<(), String> {
    for command in commands {
        let words: Vec<&str> = command.iter().map(String::as_str).collect();
        if let [program, arguments @ ..] = words.as_slice() {
            pacman::run_sudo(password, program, arguments)?;
        }
    }
    Ok(())
}

pub(crate) fn install(password: &str, plugin: &Plugin) -> Result<String, String> {
    let packages = plugin.packages();
    let mut arguments = vec!["-S", "--needed", "--noconfirm", "--"];
    arguments.extend(packages.iter().map(String::as_str));
    pacman::run_sudo(password, "/usr/bin/pacman", &arguments)?;
    let user = std::env::var("USER").unwrap_or_default();
    root(password, plugin.after_install(&user)?)?;
    owner()?.enable(&plugin.id)?;
    Ok(next(plugin))
}

pub(crate) fn remove(password: &str, plugin: &Plugin) -> Result<String, String> {
    owner()?.disable(&plugin.id)?;
    root(password, plugin.before_remove())?;
    pacman::remove_with_sudo(password, &plugin.package)
}

/// What to tell the owner after turning the plugin on.
pub(crate) fn next(plugin: &Plugin) -> String {
    if plugin.groups.is_empty() {
        plugin.next.clone()
    } else {
        format!("Log out and in again first. {}", plugin.next)
    }
}
