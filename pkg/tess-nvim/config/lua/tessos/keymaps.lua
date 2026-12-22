local map = vim.keymap.set

-- Keep core actions available from both normal and insert mode.
map({ "n", "i", "v" }, "<C-s>", "<Cmd>w<CR>", {
	desc = "Save file",
	silent = true,
})
map("n", "<C-z>", "u", {
	desc = "Undo",
	silent = true,
})
map("i", "<C-z>", "<C-o>u", {
	desc = "Undo",
	silent = true,
})
-- Super+Backspace deletes the whole line (black hole register, so the clipboard is kept).
map("i", "<D-BS>", "<Cmd>delete _<CR>", {
	desc = "Delete line",
	silent = true,
})
-- gdd deletes the whole line in normal mode (count works: 3gdd), also into the black hole register.
map("n", "gdd", '"_dd', { desc = "Delete line (keep clipboard)" })
-- In normal mode Super+Backspace closes the current buffer (bufferline tab), but only while
-- another listed buffer is open, so the last one is never closed by accident.
map("n", "<D-BS>", function()
	local listed = vim.tbl_filter(function(b)
		return vim.bo[b].buflisted
	end, vim.api.nvim_list_bufs())
	if #listed > 1 then
		Snacks.bufdelete()
	else
		vim.notify("Last buffer, not closing", vim.log.levels.INFO)
	end
end, { desc = "Close buffer (if others are open)", silent = true })

-- Clipboard-oriented shortcuts to reduce mode friction.
map({ "n", "v" }, "<C-c>", '"+y', {
	desc = "Copy to system clipboard",
	silent = true,
})
map({ "n", "i" }, "<C-v>", "<C-r>+", {
	desc = "Paste from system clipboard",
	silent = true,
})
map("v", "<C-v>", '"+p', {
	desc = "Paste over selection",
	silent = true,
})
map({ "n", "v" }, "<C-x>", '"+d', {
	desc = "Cut to system clipboard",
	silent = true,
})

-- Quick select all.
map("n", "<C-a>", "ggVG", {
	desc = "Select all text",
	silent = true,
})

-- Shift+arrows start a selection from normal mode and keep extending it in visual mode.
for _, key in ipairs({ "Left", "Right", "Up", "Down" }) do
	map("n", "<S-" .. key .. ">", "v<" .. key .. ">", { desc = "Select " .. key:lower(), silent = true })
	map("x", "<S-" .. key .. ">", "<" .. key .. ">", { desc = "Extend selection " .. key:lower(), silent = true })
end

-- Escape terminal with one key and jump windows quickly.
map("t", "<Esc>", [[<C-\><C-n>]], {
	desc = "Terminal normal mode",
	silent = true,
})
map("n", "<C-h>", "<C-w>h", {
	desc = "Move left",
	silent = true,
})
map("n", "<C-l>", "<C-w>l", {
	desc = "Move right",
	silent = true,
})

-- Window resizing.
map("n", "<C-M-[>", "<Cmd>vertical resize -2<CR>", { desc = "Decrease window width", silent = true })
map("n", "<C-M-]>", "<Cmd>vertical resize +2<CR>", { desc = "Increase window width", silent = true })

-- Toggle LSP inlay hints (gray inline type hints).
local function toggle_inlay_hints()
	local bufnr = vim.api.nvim_get_current_buf()

	if type(vim.lsp.inlay_hint) ~= "table" then
		return
	end

	if type(vim.lsp.inlay_hint.is_enabled) == "function" then
		local ok_state, enabled = pcall(vim.lsp.inlay_hint.is_enabled, { bufnr = bufnr })
		if ok_state then
			local ok_new = pcall(vim.lsp.inlay_hint.enable, not enabled, { bufnr = bufnr })
			if ok_new then
				return
			end
		end
	end

	local ok_old_state, old_enabled = pcall(vim.lsp.inlay_hint.is_enabled, bufnr)
	if ok_old_state then
		pcall(vim.lsp.inlay_hint.enable, bufnr, not old_enabled)
	end
end

map("n", "<C-u>", toggle_inlay_hints, { desc = "Toggle inlay hints", silent = true })

-- Markdown split preview (markview.nvim).
map("n", "<leader>ms", "<Cmd>Markview splitToggle<CR>", {
	desc = "Markview split toggle",
	silent = true,
})

map("n", "<leader>rm", "<Cmd>%s/\r//g<CR>", {
	desc = "Remove ^M (CR) characters",
	silent = true,
})

-- Quick file commands without typing ":" first.
-- Alt+W opens ":e <dir of current file>/" ready for a new file name (Tab completes).
-- It must not be ":w": that writes the current buffer to the new path instead of starting an empty file.
map("n", "<M-w>", function()
	local dir = vim.fn.expand("%:p:h")
	if vim.bo.buftype ~= "" or dir == "" then
		dir = vim.fn.getcwd()
	end
	return ":e " .. vim.fn.fnameescape(vim.fn.fnamemodify(dir, ":~")) .. "/"
end, { expr = true, desc = "New file in this directory" })
