-- Haskell: make sure the treesitter parser is installed; without it .hs files only get
-- Vim's regex syntax (almost no highlighting).
return {
	{
		"nvim-treesitter/nvim-treesitter",
		opts = { ensure_installed = { "haskell" } },
	},
}
