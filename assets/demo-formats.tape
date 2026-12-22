# Records --simple, --csv, and --json outputs in one GIF. Run via assets/record.sh
# (privacy mode keeps real ISP/IP/interface out of the published GIF).
#
#   vhs assets/demo-formats.tape

Output assets/demo-formats.gif

Set FontFamily "JetBrainsMono Nerd Font"
Set FontSize 22
Set Width 1360
Set Height 820
Set Padding 18
Set Margin 14
Set MarginFill "#0b0e14"
Set BorderRadius 10
Set Theme { "name": "blip-dark", "background": "#131722", "foreground": "#d0d0d0", "cursor": "#5fafd7", "black": "#1d2230", "red": "#d78787", "green": "#87d787", "yellow": "#d7af5f", "blue": "#5fafd7", "magenta": "#af87d7", "cyan": "#7dcfff", "white": "#d0d0d0", "brightBlack": "#565f89", "brightRed": "#e09a9a", "brightGreen": "#9be09b", "brightYellow": "#e0be78", "brightBlue": "#7dcfff", "brightMagenta": "#c2a1e3", "brightCyan": "#9adfff", "brightWhite": "#e4e4e4" }
Set TypingSpeed 25ms
Set PlaybackSpeed 4

Hide
Type 'export PATH="$PWD/target/release:$PATH" && clear'
Enter
Sleep 400ms
Show

Type "blip --simple --no-save"
Enter
Sleep 18s

Type "blip --csv --no-save --privacy"
Enter
Sleep 18s

Type "blip --json --no-save --privacy"
Enter
Sleep 18s

Sleep 6s
