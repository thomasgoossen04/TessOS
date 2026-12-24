# The Linux console

The virtual terminals the kernel draws (`Ctrl+Alt+F3`, or the screen of a machine whose graphical
session is down) differ from a terminal emulator.

- **Colors.** Sixteen. `Color::Indexed` and `Color::Rgb` are mapped to the nearest one by the kernel,
  so pick named colors when the difference matters. `DIM` and `ITALIC` show as colors.
- **Glyphs.** The console font has 256 or 512 characters. Plain and double box lines are there;
  rounded corners, emoji and East Asian text are not, and show as a placeholder.
- **Keys.** Arrows come without Shift, Ctrl or Alt, and Shift+Enter is Enter. `InputState` starts a
  new line on Alt+Enter and Ctrl+J, which the console does send.
- **Messages.** The kernel and daemons may write over the screen. `Terminal::clear` makes the next
  frame repaint everything; bind it to `Ctrl+L`.
- **Switching.** The console keeps the screen across `Ctrl+Alt+Fn`; nothing needs handling.
