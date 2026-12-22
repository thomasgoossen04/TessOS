vim.bo.tabstop = 2
vim.bo.shiftwidth = 2
vim.bo.softtabstop = 2
vim.bo.expandtab = true

-- Make Enter between pairs (e.g. {|}) place the closing bracket at block indent.
vim.keymap.set("i", "<CR>", function()
  local row, col = unpack(vim.api.nvim_win_get_cursor(0))
  local line = vim.api.nvim_buf_get_lines(0, row - 1, row, false)[1] or ""
  local prev = line:sub(col, col)
  local nextc = line:sub(col + 1, col + 1)
  local pair_map = { ["{"] = "}", ["["] = "]", ["("] = ")" }

  if pair_map[prev] == nextc then
    return "<CR><C-o>==<C-o>O"
  end

  return "<CR>"
end, { buffer = true, expr = true, desc = "Smart CR for Dart pairs" })
