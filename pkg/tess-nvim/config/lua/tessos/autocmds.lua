-- Loaded automatically by LazyVim on VeryLazy.

-- Show the cursor line's diagnostics in a float above it when the cursor
-- rests in normal mode, so messages cut off by the right edge stay readable.
vim.api.nvim_create_autocmd("CursorHold", {
	group = vim.api.nvim_create_augroup("diagnostic_float", { clear = true }),
	callback = function()
		if vim.api.nvim_get_mode().mode ~= "n" then
			return
		end
		vim.diagnostic.open_float({
			scope = "line",
			focus = false,
			anchor_bias = "above",
			border = "rounded",
			source = "if_many",
		})
	end,
})
