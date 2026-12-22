local opt = vim.opt

opt.mouse = "a"
opt.clipboard = "unnamedplus"
opt.number = true
opt.relativenumber = true
opt.termguicolors = true
opt.splitright = true
opt.splitbelow = true
opt.wrap = false
opt.ignorecase = true
opt.smartcase = true
opt.updatetime = 200
opt.fileformats = { "unix", "dos", "mac" }
opt.tabstop = 4
opt.shiftwidth = 4
opt.softtabstop = 4
opt.expandtab = true

vim.api.nvim_create_autocmd("FileType", {
  callback = function(args)
    if args.match == "make" then
      vim.opt_local.expandtab = false
      vim.opt_local.tabstop = 4
      vim.opt_local.shiftwidth = 4
      vim.opt_local.softtabstop = 0
      return
    end
    local indent = args.match == "dart" and 2 or 4
    vim.opt_local.tabstop = indent
    vim.opt_local.shiftwidth = indent
    vim.opt_local.softtabstop = indent
    vim.opt_local.expandtab = true
  end,
})
