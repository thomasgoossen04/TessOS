-- The colors of the desktop, from the palette TessOS writes, followed while Neovim runs.
local M = {}

local dir = vim.fn.expand("~/.config/tessos")
local file = "palette.conf"
local watcher

local function read()
	local ok, lines = pcall(vim.fn.readfile, dir .. "/" .. file)
	local palette = {}
	for _, line in ipairs(ok and lines or {}) do
		local key, value = line:match("^([%w_]+)=(.+)$")
		if key then
			palette[key] = value
		end
	end
	return palette.canvas and palette
end

-- `a` with the part `amount` of `b` mixed in.
local function mix(a, b, amount)
	local out = "#"
	for i = 2, 6, 2 do
		local x, y = tonumber(a:sub(i, i + 1), 16), tonumber(b:sub(i, i + 1), 16)
		out = out .. string.format("%02x", math.floor(x + (y - x) * amount + 0.5))
	end
	return out
end

local function apply()
	local c = read()
	if not c then
		vim.cmd.colorscheme("habamax")
		return
	end
	vim.o.background = c.mode
	-- The hues match the terminal's, which TessOS sets from the same palette.
	require("base16-colorscheme").setup({
		base00 = c.canvas,
		base01 = c.surface,
		base02 = c.selection,
		base03 = c.muted,
		base04 = mix(c.muted, c.text, 0.5),
		base05 = c.text,
		base06 = c.text,
		base07 = c.text,
		base08 = c.danger,
		base09 = mix(c.danger, c.warning, 0.5),
		base0A = c.warning,
		base0B = c.success,
		base0C = c.literal,
		base0D = c.emphasis,
		base0E = c.syntax,
		base0F = mix(c.danger, c.canvas, 0.3),
	})
	vim.g.colors_name = "tessos"
end

function M.setup()
	apply()
	if watcher then
		return
	end
	-- The folder, because writing the palette puts a new file in place of the old one.
	watcher = vim.uv.new_fs_event()
	local settle = vim.uv.new_timer()
	watcher:start(dir, {}, function(_, name)
		if name == file then
			settle:start(
				50,
				0,
				vim.schedule_wrap(function()
					apply()
					vim.api.nvim_exec_autocmds("ColorScheme", { pattern = "tessos" })
				end)
			)
		end
	end)
end

return M
