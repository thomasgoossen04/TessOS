-- Find files by name. When nothing matches, reopen with the same query and include
-- gitignored files. With replace = true the picked file takes the current buffer's place
-- (the old buffer is closed) instead of opening next to it.
local function find_files(opts)
	opts = opts or {}
	local old_buf = vim.api.nvim_get_current_buf()
	require("telescope.builtin").find_files({
		no_ignore = opts.no_ignore,
		default_text = opts.default_text,
		prompt_title = opts.prompt_title,
		attach_mappings = function(prompt_bufnr)
			if opts.replace then
				local actions = require("telescope.actions")
				actions.select_default:enhance({
					post = function()
						if vim.api.nvim_get_current_buf() ~= old_buf and vim.api.nvim_buf_is_valid(old_buf) then
							Snacks.bufdelete(old_buf)
						end
					end,
				})
			end
			return true
		end,
		on_complete = {
			function(picker)
				local prompt = picker:_get_prompt()
				if not opts.no_ignore and prompt ~= "" and picker.manager:num_results() == 0 then
					require("telescope.actions").close(picker.prompt_bufnr)
					vim.schedule(function()
						find_files({
							replace = opts.replace,
							no_ignore = true,
							default_text = prompt,
							prompt_title = "Find Files (incl. ignored)",
						})
					end)
				end
			end,
		},
	})
end

return {
	-- Keep the file explorer docked on the left.
	{
		"nvim-neo-tree/neo-tree.nvim",
		opts = {
			filesystem = {
				commands = {
					right_click_menu = function(state)
						local mouse = vim.fn.getmousepos()
						if mouse.winid and mouse.winid ~= 0 then
							local ok, win_buf = pcall(vim.api.nvim_win_get_buf, mouse.winid)
							if ok and win_buf == state.bufnr then
								pcall(
									vim.api.nvim_win_set_cursor,
									mouse.winid,
									{ mouse.line, math.max(mouse.column - 1, 0) }
								)
							end
						end

						local node = state.tree and state.tree:get_node()
						if not node or not node.path then
							return
						end

						vim.ui.select({ "Delete" }, { prompt = ("Actions for %s"):format(node.name) }, function(choice)
							if choice == "Delete" then
								require("neo-tree.sources.common.commands").delete(state)
							end
						end)
					end,
				},
				window = {
					mappings = {
						["<RightMouse>"] = "right_click_menu",
					},
				},
				filtered_items = {
					visible = true,
					hide_dotfiles = false,
					hide_hidden = false,
					hide_gitignored = false,
				},
			},
			window = {
				position = "left",
				width = 34,
			},
		},
	},

	-- <leader>e opens the Snacks explorer: show dotfiles and gitignored files there too.
	{
		"folke/snacks.nvim",
		opts = {
			picker = {
				sources = {
					explorer = {
						hidden = true,
						ignored = true,
					},
				},
			},
		},
	},

	-- Tabs/buffer list across the top for open files.
	{
		"akinsho/bufferline.nvim",
		opts = {
			options = {
				mode = "buffers",
				separator_style = "thin",
				always_show_bufferline = true,
			},
		},
	},

	-- Spotlight-style fuzzy search.
	{
		"nvim-telescope/telescope.nvim",
		opts = function(_, opts)
			local find_command
			if vim.fn.executable("fd") == 1 then
				find_command = { "fd", "--type", "f", "--hidden", "--follow", "--exclude", ".git" }
			elseif vim.fn.executable("rg") == 1 then
				find_command = { "rg", "--files", "--hidden", "--follow", "--glob", "!.git/*" }
			end
			if find_command then
				opts.defaults = opts.defaults or {}
				opts.defaults.find_command = find_command
			end
		end,
		keys = {
			{ "<C-p>", "<cmd>Telescope find_files<cr>", desc = "Find files" },
			{ "<M-e>", function() find_files() end, desc = "Edit file by name" },
			{ "<M-r>", function() find_files({ replace = true }) end, desc = "Replace buffer with file" },
			{ "<C-f>", "<cmd>Telescope live_grep<cr>", desc = "Search text" },
		},
	},

	-- Terminal pane next to the current file.
	{
		"akinsho/toggleterm.nvim",
		version = "*",
		opts = {
			direction = "vertical",
			open_mapping = [[<c-\>]],
			size = function(term)
				if term.direction == "vertical" then
					return math.floor(vim.o.columns * 0.4)
				end
				return 15
			end,
			shade_terminals = false,
			start_in_insert = true,
			persist_size = true,
		},
		keys = {
			{ "<leader>tt", "<cmd>ToggleTerm<cr>", desc = "Toggle terminal" },
			{ "<leader>tv", "<cmd>ToggleTerm direction=vertical<cr>", desc = "Vertical terminal" },
		},
	},

	{
		"lervag/vimtex",
		lazy = false,
		ft = { "tex" },
		init = function()
			vim.g.vimtex_compiler_method = "latexmk"
			vim.g.vimtex_view_forward_search_on_start = 1

			if vim.fn.executable("okular") == 1 then
				vim.g.vimtex_view_method = "general"
				vim.g.vimtex_view_general_viewer = "okular"
				vim.g.vimtex_view_general_options = "--unique file:@pdf\\#src:@line@tex"
			end
		end,
	},
}
