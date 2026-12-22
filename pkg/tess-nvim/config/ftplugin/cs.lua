local function get_param_names(params_str)
  if not params_str or params_str:match("^%s*$") then return {} end
  local names = {}
  for param in (params_str .. ","):gmatch("([^,]+),") do
    param = param:match("^%s*(.-)%s*$")
    param = param:gsub("^ref%s+", ""):gsub("^out%s+", ""):gsub("^in%s+", ""):gsub("^params%s+", "")
    local name = param:match("(%w+)%s*$")
    if name and name ~= "" then
      table.insert(names, name)
    end
  end
  return names
end

-- Expand `///` at the start of a line into an XML doc comment block,
-- detecting params and return type from the next non-empty line.
vim.keymap.set("i", "/", function()
  local row = vim.api.nvim_win_get_cursor(0)[1]
  local col = vim.api.nvim_win_get_cursor(0)[2]
  local line = vim.api.nvim_get_current_line()
  local before = line:sub(1, col)

  if not before:match("^%s*//$") then
    return "/"
  end

  local indent = before:match("^(%s*)") or ""

  vim.schedule(function()
    local next_line = ""
    for _, l in ipairs(vim.api.nvim_buf_get_lines(0, row, -1, false)) do
      if l:match("%S") then
        next_line = l
        break
      end
    end

    local doc_lines = {
      indent .. "/// <summary>",
      indent .. "/// ",
      indent .. "/// </summary>",
    }

    if next_line ~= "" then
      local params_str = next_line:match("%((.-)%)")
      if params_str then
        for _, name in ipairs(get_param_names(params_str)) do
          table.insert(doc_lines, string.format('%s/// <param name="%s"></param>', indent, name))
        end

        local stripped = next_line:match("^%s*(.+)") or ""
        for _, mod in ipairs({ "public", "private", "protected", "internal", "static", "virtual",
          "override", "abstract", "sealed", "async", "new", "extern", "unsafe", "partial" }) do
          stripped = stripped:gsub("^" .. mod .. "%s+", "")
        end
        local ret = stripped:match("^([%w%[%]<>%.]+)")
        local skip = { void = true, class = true, interface = true, struct = true,
          enum = true, record = true, Task = true }
        if ret and not skip[ret] then
          table.insert(doc_lines, indent .. "/// <returns></returns>")
        end
      end
    end

    vim.api.nvim_buf_set_lines(0, row - 1, row, false, doc_lines)
    -- Place cursor on the summary content line, after "/// "
    vim.api.nvim_win_set_cursor(0, { row + 1, #indent + 4 })
  end)

  return ""
end, { buffer = true, expr = true, silent = true, desc = "Expand /// to XML doc comment" })
