# Color schemes

The palettes in `SCHEMES`, which any theme can wear through `UicTheme::with_scheme`. Their colors are the
ones their makers publish, some taken from the collection of
[tinted-theming/schemes](https://github.com/tinted-theming/schemes). Which color plays which role is
chosen by hand, for light and for dark.

| Scheme | Look | Source |
|--------|------|--------|
| Mono | Black and white, with the accent in black, white or any of eight colors | [shadcn/ui](https://ui.shadcn.com/colors) and [Tailwind CSS](https://tailwindcss.com/docs/colors) |
| Catppuccin | Pastels; Latte and Mocha | [catppuccin/palette](https://github.com/catppuccin/palette) |
| Gruvbox | Retro and warm | [morhetz/gruvbox](https://github.com/morhetz/gruvbox) |
| Solarized | Even contrast on cream or deep teal | [altercation/solarized](https://github.com/altercation/solarized) |
| Everforest | Soft greens | [sainnhe/everforest](https://github.com/sainnhe/everforest) |
| Rosé Pine | Muted rose and iris; Dawn and Main | [rose-pine](https://github.com/rose-pine/neovim) |
| Tokyo Night | Indigo with neon | [enkia/tokyo-night-vscode-theme](https://github.com/enkia/tokyo-night-vscode-theme) |
| Nord | Arctic blues | [nordtheme/nord](https://github.com/nordtheme/nord) |
| Dracula | Vivid on slate; Alucard in light | [dracula](https://draculatheme.com/spec) |
| One | Atom's One Light and One Dark | [atom](https://github.com/atom/atom) |
| Ayu | Bright oranges | [ayu-theme/ayu-colors](https://github.com/ayu-theme/ayu-colors) |
| Flexoki | Ink on paper | [kepano/flexoki](https://github.com/kepano/flexoki) |
| Selenized | Solarized with more contrast | [jan-warchol/selenized](https://github.com/jan-warchol/selenized) |
| GitHub | GitHub's own interface | [primer/primitives](https://github.com/primer/primitives) |
| Kanagawa | Hokusai's wave; Lotus and Wave | [rebelot/kanagawa.nvim](https://github.com/rebelot/kanagawa.nvim) |
| Iceberg | Cool, quiet blues | [cocopon/iceberg.vim](https://github.com/cocopon/iceberg.vim) |
| Night Owl | Deep navy; Light Owl in light | [sdras/night-owl-vscode-theme](https://github.com/sdras/night-owl-vscode-theme) |
| Material | Lighter and Palenight | [marko-cerovac/material.nvim](https://github.com/marko-cerovac/material.nvim) |
| Monokai | Neon on olive | [loctvl842/monokai-pro.nvim](https://github.com/loctvl842/monokai-pro.nvim) |
| Nightfox | Dayfox and Nightfox | [EdenEast/nightfox.nvim](https://github.com/EdenEast/nightfox.nvim) |
| Carbon | IBM's design system | [carbon-design-system/carbon](https://github.com/carbon-design-system/carbon) |
| Horizon | Peach and pink | [jolaleye/horizon-theme-vscode](https://github.com/jolaleye/horizon-theme-vscode) |
| Zenbones | Earthy and low in color | [zenbones-theme/zenbones.nvim](https://github.com/zenbones-theme/zenbones.nvim) |
| Terracotta | Baked clay | [tinted-theming/schemes](https://github.com/tinted-theming/schemes) |
| Modus | The highest contrast | [protesilaos/modus-themes](https://github.com/protesilaos/modus-themes) |

## How a theme wears one

The theme keeps its shapes, fonts, shadows and material. Its colors follow the scheme, and what is
particular to it stays:

- Outlines in the text color stay so (Press, Bauhaus, Pixel).
- A loud second color becomes the scheme's second hue (Bauhaus, Pixel, Press), and an inverted one stays
  inverted (Signal). In Mono it is gray, or a shade of the chosen accent.
- A colored desktop takes the second hue (Classic and Pixel in light).
- Panels that melt into the background still do (Clay).

The accent is the exact color of the scheme. Many schemes have colors that are too faint for text in an
interface, so where one is used as text it moves in lightness, not in hue, until it has a contrast of
4.5:1. Text on the accent is the scheme's lightest or darkest color, whichever reads.

`Hue::Ink` is the scheme's text color. As an accent it gives black buttons in light and white ones in
dark; `Scheme::hues` offers it for Mono only.
