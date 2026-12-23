-- Format with the project's own Prettier so saving matches its CI. conform finds it in
-- node_modules; projects without it fall back to the LSP formatter. Don't install Prettier
-- globally or through Mason, or those projects would start using it too.
local prettier_filetypes = {
  "css",
  "html",
  "javascript",
  "javascriptreact",
  "json",
  "jsonc",
  "markdown",
  "typescript",
  "typescriptreact",
  "yaml",
}

local formatters_by_ft = {}
for _, filetype in ipairs(prettier_filetypes) do
  formatters_by_ft[filetype] = { "prettier" }
end

return {
  "stevearc/conform.nvim",
  opts = { formatters_by_ft = formatters_by_ft },
}
