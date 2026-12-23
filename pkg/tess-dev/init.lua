-- TessOS: this folder is yours. The editor itself is in /usr/share/tessos/plugins/dev/config and is
-- updated with the system; what you put here comes after it and wins:
--   lua/plugins/*.lua            editor plugins, as lazy.nvim specs
--   lua/config/options.lua       settings
--   lua/config/keymaps.lua       shortcuts
--   lua/config/autocmds.lua      autocommands
local shipped = vim.env.TESSOS_NVIM or "/usr/share/tessos/plugins/dev/config"
if vim.uv.fs_stat(shipped) then
	vim.opt.rtp:prepend(shipped)
	require("tessos").setup(shipped)
else
	vim.notify("The development plugin of TessOS is not installed: run tess-plugins install dev")
end
