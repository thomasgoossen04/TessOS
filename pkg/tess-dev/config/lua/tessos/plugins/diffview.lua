-- GitHub Desktop-style diff viewer: sidebar with changed files + side-by-side diff pane.
-- Step through changed files with <Tab> / <S-Tab>, jump hunks with ]c / [c, close with q or <leader>gd.
return {
	{
		"sindrets/diffview.nvim",
		cmd = {
			"DiffviewOpen",
			"DiffviewClose",
			"DiffviewToggleFiles",
			"DiffviewFocusFiles",
			"DiffviewRefresh",
			"DiffviewFileHistory",
		},
		keys = {
			{
				"<leader>gd",
				function()
					local ok, lib = pcall(require, "diffview.lib")
					if ok and lib.get_current_view() then
						vim.cmd("DiffviewClose")
					else
						vim.cmd("DiffviewOpen")
					end
				end,
				desc = "Git Diff View (toggle)",
			},
			{ "<leader>gh", "<cmd>DiffviewFileHistory %<cr>", desc = "Git File History (current file)" },
			{ "<leader>gH", "<cmd>DiffviewFileHistory<cr>", desc = "Git Repo History" },
		},
		opts = function()
			local actions = require("diffview.actions")
			return {
				enhanced_diff_hl = true,
				view = {
					default = {
						layout = "diff2_horizontal",
						winbar_info = true,
					},
					file_history = {
						layout = "diff2_horizontal",
						winbar_info = true,
					},
				},
				file_panel = {
					listing_style = "tree",
					tree_options = {
						flatten_dirs = true,
						folder_statuses = "only_folded",
					},
					win_config = {
						position = "left",
						width = 35,
					},
				},
				keymaps = {
					view = {
						{ "n", "q", "<cmd>DiffviewClose<cr>", { desc = "Close diffview" } },
						{ "n", "<Tab>", actions.select_next_entry, { desc = "Next changed file" } },
						{ "n", "<S-Tab>", actions.select_prev_entry, { desc = "Previous changed file" } },
						{ "n", "<leader>e", actions.toggle_files, { desc = "Toggle file panel" } },
						{ "n", "gf", actions.goto_file_edit, { desc = "Open file in editor tab" } },
					},
					file_panel = {
						{ "n", "q", "<cmd>DiffviewClose<cr>", { desc = "Close diffview" } },
						{ "n", "<Tab>", actions.select_next_entry, { desc = "Next changed file" } },
						{ "n", "<S-Tab>", actions.select_prev_entry, { desc = "Previous changed file" } },
						{ "n", "<CR>", actions.focus_entry, { desc = "Focus diff for file" } },
						{ "n", "o", actions.select_entry, { desc = "View diff for file" } },
						{ "n", "gf", actions.goto_file_edit, { desc = "Open file in editor tab" } },
						{ "n", "<leader>e", actions.toggle_files, { desc = "Toggle file panel" } },
					},
					file_history_panel = {
						{ "n", "q", "<cmd>DiffviewClose<cr>", { desc = "Close diffview" } },
						{ "n", "<Tab>", actions.select_next_entry, { desc = "Next entry" } },
						{ "n", "<S-Tab>", actions.select_prev_entry, { desc = "Previous entry" } },
						{ "n", "gf", actions.goto_file_edit, { desc = "Open file in editor tab" } },
					},
				},
			}
		end,
	},
}
