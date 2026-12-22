# Records the interactive TUI for the README. Run via assets/record.sh
# so that assets/demo.db is seeded first.
#
#   vhs assets/demo-tui.tape

Output assets/demo-tui.gif

Set FontFamily "JetBrainsMono Nerd Font"
Set FontSize 14
Set Width 1280
Set Height 760
Set Padding 18
Set Margin 14
Set MarginFill "#0b0e14"
Set BorderRadius 10
Set Theme { "name": "blip-dark", "background": "#131722", "foreground": "#d0d0d0", "cursor": "#5fafd7", "black": "#1d2230", "red": "#d78787", "green": "#87d787", "yellow": "#d7af5f", "blue": "#5fafd7", "magenta": "#af87d7", "cyan": "#7dcfff", "white": "#d0d0d0", "brightBlack": "#565f89", "brightRed": "#e09a9a", "brightGreen": "#9be09b", "brightYellow": "#e0be78", "brightBlue": "#7dcfff", "brightMagenta": "#c2a1e3", "brightCyan": "#9adfff", "brightWhite": "#e4e4e4" }
Set TypingSpeed 30ms
Set PlaybackSpeed 1.5

Hide
Type "./target/release/blip --privacy --theme default --db assets/demo.db"
Enter
Sleep 3s
Show

Sleep 2.5s

# Run one bufferbloat soak test — watch the live pinned row fill in, then settle seamlessly.
Type "b"
Sleep 34s

# Linger on the completed run details (Score, Loaded Latency, App Readiness, Hint).
Enter
Sleep 7s

# Open the two-step Export Preview modal and pause on each format tab.
Type "e"
Sleep 4s
Tab
Sleep 4s
Tab
Sleep 4s

Escape
Sleep 600ms
Enter
Sleep 700ms
Hide
Type "q"
Sleep 300ms
