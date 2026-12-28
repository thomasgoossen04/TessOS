//! Installing, removing and switching the packages that are plugins, which takes more than pacman.

use std::path::Path;

use g1::uic::tr;
use tess_plugins::{Owner, Plugin};

use crate::pacman;

/// Runs a program with its arguments as root.
pub type Root<'a> = &'a dyn Fn(&str, &[&str]) -> Result<(), String>;

/// The plugin that `package` installs, if it is one.
pub fn of_package(package: &str) -> Option<Plugin> {
    tess_plugins::all()
        .into_iter()
        .find(|plugin| plugin.package == package)
}

fn owner() -> Result<Owner, String> {
    let home = std::env::var_os("HOME").ok_or("HOME is unset")?;
    Ok(Owner::new(Path::new(&home)))
}

/// The ids of the plugins the owner has on.
pub fn enabled() -> Vec<String> {
    owner().map(|owner| owner.enabled()).unwrap_or_default()
}

fn run(root: Root, commands: Vec<Vec<String>>) -> Result<(), String> {
    for command in commands {
        let words: Vec<&str> = command.iter().map(String::as_str).collect();
        if let [program, arguments @ ..] = words.as_slice() {
            root(program, arguments)?;
        }
    }
    Ok(())
}

fn not_available(missing: &[&str]) -> String {
    tr!(
        "{packages} is not in the package lists of this computer. Install the updates, then try again.",
        packages = missing.join(", ")
    )
}

/// Installs the plugin and turns it on. Returns what the owner does next.
pub fn install(plugin: &Plugin, root: Root) -> Result<String, String> {
    let packages = plugin.packages();
    let names: Vec<&str> = packages.iter().map(String::as_str).collect();
    if let missing @ [_, ..] = pacman::unavailable(&names).as_slice() {
        return Err(not_available(missing));
    }
    let mut install = vec!["/usr/bin/pacman", "-S", "--needed", "--noconfirm", "--"];
    install.extend(names);
    run(root, vec![tess_plugins::fresh(&install)])?;
    let user = std::env::var("USER").unwrap_or_default();
    run(root, plugin.after_install(&user)?)?;
    owner()?.enable(&plugin.id)?;
    Ok(next(plugin))
}

/// Turns the plugin off and removes its package.
pub fn remove(plugin: &Plugin, root: Root) -> Result<String, String> {
    owner()?.disable(&plugin.id)?;
    run(root, plugin.before_remove())?;
    root(
        "/usr/bin/pacman",
        &["-Rs", "--noconfirm", "--", &plugin.package],
    )?;
    Ok(tr!("Removed {name}.", name = plugin.name))
}

/// Turns an installed plugin on or off for the owner. Returns what to tell them.
pub fn switch(plugin: &Plugin, on: bool) -> Result<String, String> {
    if on {
        owner()?.enable(&plugin.id)?;
        Ok(next(plugin))
    } else {
        owner()?.disable(&plugin.id)?;
        Ok(tr!("It stays installed."))
    }
}

/// What to tell the owner after turning the plugin on.
pub fn next(plugin: &Plugin) -> String {
    if plugin.groups.is_empty() {
        plugin.next.clone()
    } else {
        tr!("Log out and in again first. {next}", next = plugin.next)
    }
}
