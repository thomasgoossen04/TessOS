# Neovim

The [development plugin](dev.md) makes Neovim a complete editor: [LazyVim](https://lazyvim.org) with a file tree, search,
buffer tabs, a terminal, a Git diff viewer, language servers, familiar shortcuts (Ctrl+S, Ctrl+C,
Ctrl+V, Ctrl+Z) and a panel that shows the shortcuts for what the cursor is on.

- **First start.** `nvim` downloads its editor plugins from GitHub, at the versions in the package's
  `lazy-lock.json`. After that `:Lazy update` updates them, and the lock file is in
  `~/.local/state/nvim`.
- **Your part.** The editor itself is in `/usr/share/tessos/plugins/dev/config` and is updated with
  the system. `~/.config/nvim` is yours and wins: editor plugins in `lua/plugins/*.lua`, and
  `options.lua`, `keymaps.lua` and `autocmds.lua` in `lua/config/`.
- **An existing configuration** moves to `~/.config/nvim.before-tessos` when the plugin is turned on
  and returns when it is turned off. Yours is then kept in `~/.config/nvim.tessos` for the next time.
- **Colors** come from the [palette](index.md#following-the-theme) through base16-nvim, with the
  terminal's hues. A running editor changes with the theme.
- **Languages.** Go, Rust, C, C#, Dart and Flutter, JavaScript and TypeScript, LaTeX and Zig are set
  up when their tools are installed, and otherwise left out, because their servers would only bring
  errors. Mason downloads the servers that Arch doesn't have.
- **The shortcut panel** hides with Space, U, K.
