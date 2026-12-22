return {
	{ "RRethy/base16-nvim", priority = 1000 },
	{
		"LazyVim/LazyVim",
		opts = {
			colorscheme = function()
				require("tessos.theme").setup()
			end,
		},
	},
}
