-- Starts LazyVim with TessOS's plugins and settings, then the owner's from ~/.config/nvim.
local M = {}

local function bootstrap()
	local path = vim.fn.stdpath("data") .. "/lazy/lazy.nvim"
	if not vim.uv.fs_stat(path) then
		local out = vim.fn.system({
			"git",
			"clone",
			"--filter=blob:none",
			"--branch=stable",
			"https://github.com/folke/lazy.nvim.git",
			path,
		})
		if vim.v.shell_error ~= 0 then
			vim.api.nvim_echo({
				{ "Neovim downloads its plugins the first time, and that failed:\n", "ErrorMsg" },
				{ out, "WarningMsg" },
				{ "\nPress any key to exit..." },
			}, true, {})
			vim.fn.getchar()
			os.exit(1)
		end
	end
	vim.opt.rtp:prepend(path)
end

-- LazyVim loads its own settings, says so with these events and then loads the owner's.
local function settings()
	for event, module in pairs({
		LazyVimOptionsDefaults = "tessos.options",
		LazyVimKeymapsDefaults = "tessos.keymaps",
		LazyVimAutocmdsDefaults = "tessos.autocmds",
	}) do
		vim.api.nvim_create_autocmd("User", {
			pattern = event,
			once = true,
			callback = function()
				require(module)
			end,
		})
	end
end

function M.setup(shipped)
	bootstrap()
	settings()

	-- The tested versions are where an owner starts. The files that change are kept in their home.
	local state = vim.fn.stdpath("state")
	local lock = state .. "/lazy-lock.json"
	if not vim.uv.fs_stat(lock) then
		vim.fn.mkdir(state, "p")
		vim.uv.fs_copyfile(shipped .. "/lazy-lock.json", lock)
	end
	vim.g.lazyvim_json = state .. "/lazyvim.json"

	local spec = { { "LazyVim/LazyVim", import = "lazyvim.plugins" } }
	-- A language whose tools are missing would only bring errors.
	for tool, extra in pairs({ go = "go", cargo = "rust" }) do
		if vim.fn.executable(tool) == 1 then
			spec[#spec + 1] = { import = "lazyvim.plugins.extras.lang." .. extra }
		end
	end
	spec[#spec + 1] = { import = "tessos.plugins" }
	if #vim.fn.globpath(vim.fn.stdpath("config") .. "/lua/plugins", "*", false, true) > 0 then
		spec[#spec + 1] = { import = "plugins" }
	end

	require("lazy").setup({
		spec = spec,
		lockfile = lock,
		defaults = { lazy = false, version = false },
		install = { colorscheme = { "habamax" } },
		checker = { enabled = true, notify = false },
		performance = {
			rtp = {
				paths = { shipped },
				disabled_plugins = { "gzip", "tarPlugin", "tohtml", "tutor", "zipPlugin" },
			},
		},
	})
	vim.lsp.inlay_hint.enable(false)
	require("tessos.cheatsheet").setup()
end

return M
