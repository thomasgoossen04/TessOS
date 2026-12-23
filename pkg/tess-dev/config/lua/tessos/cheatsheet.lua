-- Context-aware shortcut reminder pinned to the top-right corner.
-- Toggle with <leader>uk or :Cheatsheet. Add or change entries in the tables below.
local M = {}

local api = vim.api
local ns = api.nvim_create_namespace("cheatsheet")
local state = { enabled = true, buf = nil, win = nil }
-- Signature of the call under the cursor in insert mode, filled by an async LSP request.
local sig = { lines = nil, request = 0 }
-- Type / hover info of the symbol under the cursor in normal mode, filled by an async LSP request.
local hover = { lines = nil, request = 0 }
local sig_max_width = 60

-- { keys, description, [LSP method the entry depends on] }
local lsp_symbol = {
	{ "Ctrl+] / gd", "Go to definition", "textDocument/definition" },
	{ "gI", "Go to implementation", "textDocument/implementation" },
	{ "gy", "Go to type definition", "textDocument/typeDefinition" },
	{ "gr", "References", "textDocument/references" },
	{ "K", "Hover docs", "textDocument/hover" },
	{ "Space cr", "Rename", "textDocument/rename" },
	{ "Space ca", "Code action", "textDocument/codeAction" },
	{ "]] / [[", "Next / prev usage", "textDocument/documentHighlight" },
	{ "Ctrl+O", "Jump back" },
}

local diagnostic = {
	{ "Space cd", "Show diagnostic" },
	{ "Space ca", "Code action / fix", "textDocument/codeAction" },
	{ "]d / [d", "Next / prev diagnostic" },
	{ "]e / [e", "Next / prev error" },
}

local git_hunk = {
	{ "Space ghp", "Preview hunk" },
	{ "Space ghr", "Reset hunk" },
	{ "Space ghs", "Stage hunk" },
	{ "]h / [h", "Next / prev hunk" },
}

local by_mode = {
	n = {
		{
			"Editing",
			{
				{ "gcc", "Comment line" },
				{ "gdd", "Delete line" },
				{ "Space cf", "Format" },
				{ "Alt+J / K", "Move line down / up" },
				{ "s", "Jump (flash)" },
				{ "Shift+Arrows", "Select" },
			},
			plain = true,
			file_only = true,
		},
		{
			"General",
			{
				{ "Alt+E", "Edit file by name" },
				{ "Alt+R", "Replace buffer with file" },
				{ "Alt+W", "New file here" },
				{ "Ctrl+F", "Search text" },
				{ "Space e", "File explorer" },
				{ "Space gd", "Git diff viewer" },
				{ "Space tt", "Terminal" },
				{ "Shift+H / L", "Prev / next buffer" },
				{ "Super+BS", "Close buffer (tab)" },
				{ "Ctrl+H / L", "Window left / right" },
				{ "Space ?", "Buffer keymaps" },
				{ "Space uk", "Hide this panel" },
			},
			plain = true,
		},
	},
	i = {
		{
			"Insert",
			{
				{ "Ctrl+Space", "Open completion" },
				{ "Enter", "Accept completion" },
				{ "Ctrl+N / P", "Next / prev item" },
				{ "Tab", "Next snippet field" },
				{ "Ctrl+K", "Signature help", "textDocument/signatureHelp" },
				{ "Ctrl+V", "Paste" },
				{ "Ctrl+Z", "Undo" },
				{ "Super+BS", "Delete line" },
				{ "Alt+J / K", "Move line down / up" },
				{ "Ctrl+S", "Save" },
			},
		},
	},
	v = {
		{
			"Visual",
			{
				{ "Shift+Arrows", "Extend selection" },
				{ "Ctrl+C", "Copy" },
				{ "Ctrl+X", "Cut" },
				{ "Ctrl+V", "Paste over" },
				{ "< / >", "Indent" },
				{ "gc", "Comment" },
				{ "Alt+J / K", "Move selection" },
				{ "S", "Select syntax node (flash)" },
				{ "af / if", "Around / inside function" },
				{ "Space ca", "Code action", "textDocument/codeAction" },
			},
		},
	},
	t = {
		{
			"Terminal",
			{
				{ "Esc", "Normal mode" },
				{ "Ctrl+\\", "Hide terminal" },
			},
		},
	},
}

-- Shown when the buffer has one of these filetypes.
local by_filetype = {
	snacks_picker_list = {
		"Explorer",
		{
			{ "Enter / l", "Open" },
			{ "h", "Close directory" },
			{ "a", "Add (end with / for dir)" },
			{ "r", "Rename" },
			{ "d", "Delete" },
			{ "c / m", "Copy / move" },
			{ "y / p", "Yank / paste" },
			{ "H / I", "Toggle hidden / ignored" },
			{ "Backspace", "Go up a directory" },
			{ "?", "All explorer keys" },
		},
	},
	["neo-tree"] = {
		"Explorer",
		{
			{ "Enter", "Open" },
			{ "s / S", "Open in vsplit / split" },
			{ "a", "Add (end with / for dir)" },
			{ "r", "Rename" },
			{ "d", "Delete" },
			{ "y / x / p", "Copy / cut / paste" },
			{ "H", "Toggle hidden" },
			{ "/", "Filter" },
			{ "Backspace", "Go up a directory" },
			{ "?", "All explorer keys" },
		},
	},
	toggleterm = {
		"Terminal",
		{
			{ "i", "Back to typing" },
			{ "Ctrl+\\", "Hide terminal" },
		},
	},
	markdown = {
		"Markdown",
		{
			{ "Space ms", "Split preview" },
		},
	},
	tex = {
		"LaTeX",
		{
			{ "\\ll", "Compile (toggle)" },
			{ "\\lv", "View PDF" },
			{ "\\le", "Errors" },
			{ "\\lt", "Table of contents" },
		},
	},
	DiffviewFiles = {
		"Diff Viewer",
		{
			{ "Tab / Shift+Tab", "Next / prev changed file" },
			{ "Enter / o", "Focus / preview file diff" },
			{ "]c / [c", "Next / prev hunk (in diff)" },
			{ "gf", "Open file in editor" },
			{ "L", "Commit log" },
			{ "Space e", "Toggle file list" },
			{ "q / Space gd", "Close diff view" },
			{ "g?", "All diffview keys" },
		},
	},
	DiffviewFileHistory = {
		"Diff History",
		{
			{ "Tab / Shift+Tab", "Next / prev commit or file" },
			{ "Enter", "Open diff" },
			{ "gf", "Open file in editor" },
			{ "q / Space gd", "Close diff view" },
			{ "g?", "All history keys" },
		},
	},
}

local function supports(buf, method)
	return method == nil or #vim.lsp.get_clients({ bufnr = buf, method = method }) > 0
end

local function on_symbol()
	local col = api.nvim_win_get_cursor(0)[2]
	if not api.nvim_get_current_line():sub(col + 1, col + 1):match("[%w_]") then
		return false
	end
	local ok, node = pcall(vim.treesitter.get_node)
	if not ok or not node then
		return true
	end
	local kind = node:type()
	return node:child_count() == 0
		and (
			kind:find("identifier")
			or kind:find("type")
			or kind:find("name")
			or kind:find("field")
			or kind:find("property")
		) ~= nil
end

local function in_hunk(buf, lnum)
	local gs = package.loaded["gitsigns"]
	local ok, hunks = pcall(function()
		return gs.get_hunks(buf)
	end)
	for _, hunk in ipairs(ok and hunks or {}) do
		local first = hunk.added.start
		if lnum >= first and lnum <= first + math.max(hunk.added.count, 1) - 1 then
			return true
		end
	end
	return false
end

local function sections()
	local buf = api.nvim_get_current_buf()
	local mode = api.nvim_get_mode().mode:sub(1, 1):lower()
	mode = (mode == "\22" or mode == "s") and "v" or mode == "r" and "i" or mode
	local out = {}

	if mode == "n" then
		local lnum = api.nvim_win_get_cursor(0)[1]
		if #vim.lsp.get_clients({ bufnr = buf }) > 0 and on_symbol() then
			out[#out + 1] = { "On symbol (LSP)", lsp_symbol }
		end
		if #vim.diagnostic.get(buf, { lnum = lnum - 1 }) > 0 then
			out[#out + 1] = { "Diagnostic", diagnostic }
		end
		if in_hunk(buf, lnum) then
			out[#out + 1] = { "Git change", git_hunk }
		end
		if by_filetype[vim.bo[buf].filetype] then
			out[#out + 1] = by_filetype[vim.bo[buf].filetype]
		elseif vim.wo.diff and package.loaded["diffview.lib"] and require("diffview.lib").get_current_view() then
			out[#out + 1] = by_filetype.DiffviewFiles
		end
	end

	-- The "plain" blocks only fill the panel when nothing more specific applies.
	local specific = #out > 0
	for _, section in ipairs(by_mode[mode] or by_mode.n) do
		if not (section.plain and specific) and not (section.file_only and vim.bo[buf].buftype ~= "") then
			out[#out + 1] = section
		end
	end

	-- Drop entries whose LSP method no attached server provides.
	local result = {}
	for _, section in ipairs(out) do
		local items = vim.tbl_filter(function(item)
			return supports(buf, item[3])
		end, section[2])
		if #items > 0 then
			result[#result + 1] = { section[1], items }
		end
	end
	return result
end

local function truncate(text)
	if vim.fn.strchars(text) <= sig_max_width then
		return text
	end
	return vim.fn.strcharpart(text, 0, sig_max_width - 1) .. "…"
end

-- Turns a SignatureHelp result into panel lines: name( / one parameter per line / ) -> return.
local function signature_lines(result, encoding)
	local signature = result.signatures[(result.activeSignature or 0) + 1] or result.signatures[1]
	local label = signature.label
	local active = signature.activeParameter or result.activeParameter
	local ranges, from = {}, 1
	for _, param in ipairs(signature.parameters or {}) do
		local s, e
		if type(param.label) == "table" then
			s = vim.str_byteindex(label, encoding, param.label[1], false) + 1
			e = vim.str_byteindex(label, encoding, param.label[2], false)
		else
			s, e = label:find(param.label, from, true)
		end
		if s then
			ranges[#ranges + 1] = { s, e }
			from = e + 1
		end
	end

	if #ranges == 0 then
		return { { " " .. truncate(label) .. " ", "Function" } }
	end
	local lines = { { " " .. truncate(vim.trim(label:sub(1, ranges[1][1] - 1))) .. " ", "Function" } }
	for i, range in ipairs(ranges) do
		local stop = ranges[i + 1] and ranges[i + 1][1] - 1 or range[2]
		local text = vim.trim(label:sub(range[1], stop))
		local hl = active == i - 1 and "LspSignatureActiveParameter" or "Comment"
		lines[#lines + 1] = { "   " .. truncate(text) .. " ", hl }
	end
	local tail = vim.trim(label:sub(ranges[#ranges][2] + 1))
	if tail ~= "" then
		lines[#lines + 1] = { " " .. truncate(tail) .. " ", "Function" }
	end
	return lines
end

local function request_signature(buf, on_done)
	sig.request = sig.request + 1
	local id = sig.request
	if #vim.lsp.get_clients({ bufnr = buf, method = "textDocument/signatureHelp" }) == 0 then
		sig.lines = nil
		return
	end
	local win = api.nvim_get_current_win()
	vim.lsp.buf_request_all(buf, "textDocument/signatureHelp", function(client)
		return vim.lsp.util.make_position_params(win, client.offset_encoding)
	end, function(results)
		-- A newer request or leaving insert mode makes this answer stale.
		if id ~= sig.request or not api.nvim_get_mode().mode:find("^[iR]") then
			return
		end
		sig.lines = nil
		for client_id, response in pairs(results) do
			local result = response.result
			if result and result.signatures and #result.signatures > 0 then
				local client = vim.lsp.get_client_by_id(client_id)
				sig.lines = signature_lines(result, client and client.offset_encoding or "utf-16")
				break
			end
		end
		on_done()
	end)
end

local function extract_code(raw_lines)
	local code = {}
	local in_fence = false
	for _, line in ipairs(raw_lines) do
		if line:match("^```") then
			if in_fence then
				break
			else
				in_fence = true
			end
		elseif in_fence then
			code[#code + 1] = line
		end
	end

	if #code == 0 then
		for _, line in ipairs(raw_lines) do
			local trimmed = vim.trim(line)
			if trimmed ~= "" and not trimmed:match("^#") and not trimmed:match("^%-%-%-") then
				code[#code + 1] = line
			elseif #code > 0 and trimmed == "" then
				break
			end
		end
	end

	while #code > 0 and vim.trim(code[1]) == "" do
		table.remove(code, 1)
	end
	while #code > 0 and vim.trim(code[#code]) == "" do
		table.remove(code)
	end

	if #code > 1 and code[1]:match("^%s*//%s*[Ii]n%s+") then
		table.remove(code, 1)
		while #code > 0 and vim.trim(code[1]) == "" do
			table.remove(code, 1)
		end
	end

	return code
end

local function hover_lines(contents)
	local ok, raw = pcall(vim.lsp.util.convert_input_to_markdown_lines, contents)
	if not ok or not raw or #raw == 0 then
		return nil
	end
	local code = extract_code(raw)
	if #code == 0 then
		return nil
	end
	local max_lines = 6
	local lines = {}
	for i = 1, math.min(#code, max_lines) do
		lines[#lines + 1] = { "  " .. truncate(code[i]) .. " ", "Type" }
	end
	if #code > max_lines then
		lines[#lines + 1] = { "  … ", "Comment" }
	end
	return lines
end

local function request_hover(buf, on_done)
	hover.request = hover.request + 1
	local id = hover.request
	if #vim.lsp.get_clients({ bufnr = buf, method = "textDocument/hover" }) == 0 then
		hover.lines = nil
		return
	end
	local win = api.nvim_get_current_win()
	local pos = api.nvim_win_get_cursor(win)
	vim.lsp.buf_request_all(buf, "textDocument/hover", function(client)
		return vim.lsp.util.make_position_params(win, client.offset_encoding)
	end, function(results)
		-- A newer request, leaving normal mode, or cursor move makes this answer stale.
		if id ~= hover.request or api.nvim_get_mode().mode:sub(1, 1):lower() ~= "n" then
			return
		end
		if not api.nvim_win_is_valid(win) then
			return
		end
		local cur = api.nvim_win_get_cursor(win)
		if cur[1] ~= pos[1] or cur[2] ~= pos[2] then
			return
		end
		hover.lines = nil
		for client_id, response in pairs(results) do
			local result = response.result
			if result and result.contents then
				hover.lines = hover_lines(result.contents)
				if hover.lines then
					break
				end
			end
		end
		on_done()
	end)
end

local function close()
	if state.win and api.nvim_win_is_valid(state.win) then
		api.nvim_win_close(state.win, true)
	end
	state.win = nil
end

local function render()
	if not state.enabled then
		return close()
	end
	-- Inside a popup without its own entry (picker, Lazy, ...): leave the panel as it is.
	if api.nvim_win_get_config(0).relative ~= "" and not by_filetype[vim.bo.filetype] then
		return
	end

	local key_width = 0
	local secs = sections()
	for _, section in ipairs(secs) do
		for _, item in ipairs(section[2]) do
			key_width = math.max(key_width, vim.fn.strdisplaywidth(item[1]))
		end
	end

	local lines, marks = {}, {}
	for i, section in ipairs(secs) do
		if i > 1 then
			lines[#lines + 1] = ""
		end
		lines[#lines + 1] = " " .. section[1]
		marks[#marks + 1] = { #lines - 1, 0, #lines[#lines], "Title" }
		for _, item in ipairs(section[2]) do
			local pad = string.rep(" ", key_width - vim.fn.strdisplaywidth(item[1]))
			lines[#lines + 1] = " " .. item[1] .. pad .. "  " .. item[2] .. " "
			marks[#marks + 1] = { #lines - 1, 1, 1 + #item[1], "Special" }
			marks[#marks + 1] = { #lines - 1, 1 + #item[1], #lines[#lines], "Comment" }
		end
	end
	if sig.lines and api.nvim_get_mode().mode:find("^[iR]") then
		if #lines > 0 then
			lines[#lines + 1] = ""
		end
		lines[#lines + 1] = " Signature"
		marks[#marks + 1] = { #lines - 1, 0, #lines[#lines], "Title" }
		for _, line in ipairs(sig.lines) do
			lines[#lines + 1] = line[1]
			local indent = #line[1]:match("^ *")
			marks[#marks + 1] = { #lines - 1, indent, #line[1] - 1, line[2] }
		end
	end
	if hover.lines and api.nvim_get_mode().mode:sub(1, 1):lower() == "n" then
		if #lines > 0 then
			lines[#lines + 1] = ""
		end
		lines[#lines + 1] = " Type"
		marks[#marks + 1] = { #lines - 1, 0, #lines[#lines], "Title" }
		for _, line in ipairs(hover.lines) do
			lines[#lines + 1] = line[1]
			local indent = #line[1]:match("^ *")
			if #line[1] - 1 > indent then
				marks[#marks + 1] = { #lines - 1, indent, #line[1] - 1, line[2] }
			end
		end
	end

	local width = 0
	for _, line in ipairs(lines) do
		width = math.max(width, vim.fn.strdisplaywidth(line))
	end
	local height = #lines
	local top = (vim.o.showtabline == 2 or (vim.o.showtabline == 1 and #api.nvim_list_tabpages() > 1)) and 1 or 0
	local bottom = vim.o.lines - vim.o.cmdheight - (vim.o.laststatus > 0 and 1 or 0)
	-- Not enough room: hide rather than cover the text being edited.
	if height == 0 or vim.o.columns < width + 60 or bottom - top < height then
		return close()
	end

	if not (state.buf and api.nvim_buf_is_valid(state.buf)) then
		state.buf = api.nvim_create_buf(false, true)
		vim.bo[state.buf].bufhidden = "hide"
		vim.bo[state.buf].filetype = "cheatsheet"
	end
	api.nvim_buf_set_lines(state.buf, 0, -1, false, lines)
	api.nvim_buf_clear_namespace(state.buf, ns, 0, -1)
	for _, mark in ipairs(marks) do
		api.nvim_buf_set_extmark(state.buf, ns, mark[1], mark[2], { end_col = mark[3], hl_group = mark[4] })
	end

	-- Move to the bottom-right corner while the cursor is underneath the panel.
	local cursor = vim.fn.screenpos(0, vim.fn.line("."), vim.fn.col("."))
	local covered = cursor.row <= top + height + 1 and cursor.col >= vim.o.columns - width - 1
	local config = {
		relative = "editor",
		anchor = covered and "SE" or "NE",
		row = covered and bottom or top,
		col = vim.o.columns,
		width = width,
		height = height,
		style = "minimal",
		border = "none",
		focusable = false,
		zindex = 40,
	}

	if state.win and api.nvim_win_is_valid(state.win) then
		if api.nvim_win_get_tabpage(state.win) == api.nvim_get_current_tabpage() then
			return api.nvim_win_set_config(state.win, config)
		end
		close()
	end
	config.noautocmd = true
	state.win = api.nvim_open_win(state.buf, false, config)
	vim.wo[state.win].winblend = 20
end

function M.toggle()
	state.enabled = not state.enabled
	render()
end

function M.setup()
	local timer = assert(vim.uv.new_timer())
	local function safe_render()
		local ok, err = pcall(render)
		if not ok then
			state.enabled = false
			pcall(close)
			vim.notify("cheatsheet disabled: " .. err, vim.log.levels.WARN)
		end
	end
	local refresh = vim.schedule_wrap(function()
		local mode = api.nvim_get_mode().mode
		if state.enabled and mode:find("^[iR]") then
			hover.request = hover.request + 1
			hover.lines = nil
			request_signature(api.nvim_get_current_buf(), safe_render)
		elseif state.enabled and mode:sub(1, 1):lower() == "n" and on_symbol() then
			sig.request = sig.request + 1
			sig.lines = nil
			request_hover(api.nvim_get_current_buf(), safe_render)
		else
			sig.request = sig.request + 1
			sig.lines = nil
			hover.request = hover.request + 1
			hover.lines = nil
		end
		safe_render()
	end)

	api.nvim_create_autocmd({
		"VimEnter",
		"CursorMoved",
		"CursorMovedI",
		"ModeChanged",
		"BufEnter",
		"WinEnter",
		"TabEnter",
		"FileType",
		"LspAttach",
		"LspDetach",
		"DiagnosticChanged",
		"VimResized",
	}, {
		group = api.nvim_create_augroup("cheatsheet", { clear = true }),
		callback = function()
			timer:stop()
			timer:start(50, 0, refresh)
		end,
	})

	api.nvim_create_user_command("Cheatsheet", M.toggle, { desc = "Toggle shortcut panel" })
	vim.keymap.set("n", "<leader>uk", M.toggle, { desc = "Toggle shortcut panel" })
end

return M
