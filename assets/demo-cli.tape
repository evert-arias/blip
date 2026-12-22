# Records the headless CLI mode for the README. Run via assets/record.sh
# (privacy mode keeps real ISP/IP/interface out of the published GIF).
#
#   vhs assets/demo-cli.tape

Output assets/demo-cli.gif

Set FontFamily "JetBrainsMono Nerd Font"
Set FontSize 14
Set Width 1280
Set Height 660
Set Padding 18
Set Margin 14
Set MarginFill "#0b0e14"
Set BorderRadius 10
Set Theme { "name": "blip-dark", "background": "#131722", "foreground": "#d0d0d0", "cursor": "#5fafd7", "black": "#1d2230", "red": "#d78787", "green": "#87d787", "yellow": "#d7af5f", "blue": "#5fafd7", "magenta": "#af87d7", "cyan": "#7dcfff", "white": "#d0d0d0", "brightBlack": "#565f89", "brightRed": "#e09a9a", "brightGreen": "#9be09b", "brightYellow": "#e0be78", "brightBlue": "#7dcfff", "brightMagenta": "#c2a1e3", "brightCyan": "#9adfff", "brightWhite": "#e4e4e4" }
Set TypingSpeed 30ms
Set PlaybackSpeed 1.5

Hide
Type "./target/release/blip --cli --bufferbloat --privacy --no-save --theme default"
Enter
Sleep 400ms
Show

# Live ping -> download -> upload -> gateway diagnosis, then linger on BLIP SUMMARY.
Sleep 32s
Sleep 6s

# Show clean privacy-masked CSV output right below.
Type "./target/release/blip --csv --no-save --privacy"
Enter
Sleep 20s
Sleep 5s
