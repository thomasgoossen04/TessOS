-- Languages beside LazyVim's own. One whose tools are missing stays off, because its server would
-- only bring errors.
local function has(tool)
	return vim.fn.executable(tool) == 1
end

local servers = {}
if has("cc") then
	servers.clangd = { cmd = { "clangd", "--background-index" } }
end
if has("latexmk") then
	servers.texlab = {}
end
if has("dotnet") then
	servers.csharp_ls = {}
end
if has("dart") then
	servers.dartls = {}
end
if has("zls") then
	-- ZLS must match the Zig version, so it is the system's and not Mason's.
	servers.zls = {
		mason = false,
		settings = { zls = { enable_build_on_save = true, build_on_save_step = "check" } },
	}
end

return {
	{
		"neovim/nvim-lspconfig",
		opts = { inlay_hints = { enabled = false }, servers = servers },
	},
	{
		"mrcjkb/rustaceanvim",
		optional = true,
		opts = {
			server = {
				default_settings = {
					["rust-analyzer"] = {
						-- Building the test harness of every target breaks `no_std` ones.
						cargo = { allTargets = false },
					},
				},
			},
		},
	},
	{
		"pmizio/typescript-tools.nvim",
		enabled = has("node"),
		dependencies = { "nvim-lua/plenary.nvim", "neovim/nvim-lspconfig" },
		ft = { "typescript", "typescriptreact", "javascript", "javascriptreact" },
		opts = {},
	},
	{
		"akinsho/flutter-tools.nvim",
		enabled = has("flutter"),
		ft = { "dart" },
		dependencies = { "nvim-lua/plenary.nvim", "stevearc/dressing.nvim" },
		opts = {},
	},
}
