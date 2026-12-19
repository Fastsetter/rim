# Rim

Rim is a small terminal-based text editor written in Rust.

## Build and run

Build the project with:

```sh
cargo build --release
```

Open an existing file or start a new one by passing a path:

```sh
cargo run -- notes.txt
```

If the file does not exist, Rim opens an empty buffer and creates it when you save. Running `cargo run` without a path prompts for one. Files are read and written as UTF-8 text.

## Keyboard shortcuts

| Key | Action |
| --- | --- |
| Type characters | Insert text at the cursor |
| Enter / Tab | Insert a newline / tab |
| Backspace / Delete | Delete before / at the cursor |
| Arrow keys | Move the cursor |
| Home / End | Move to the start / end of the current line |
| Ctrl+S | Save the current file |
| Ctrl+Q | Quit |
| F1 | Toggle the help screen |
| Esc | Close the help screen |
| F2 | Cycle through the built-in Classic, Light, and Amber themes |
| F3 | Load a custom theme file |

The bottom bar shows the current file, cursor position, theme, modified state, and shortcuts. The help screen also lists the editing controls and custom theme format.

## Syntax highlighting

Rim highlights Rust (`.rs`), C (`.c`, `.h`), and C++ (`.cc`, `.cpp`, `.cxx`, `.hh`, `.hpp`, `.hxx`) files based on their extension. Keywords, type names, strings, numbers, and comments are colored according to the active theme; other files are shown as plain text.

## Custom themes

Press **F3**, enter the theme file path, and press Enter. A theme file must contain these `key=value` entries:

```text
name=Ocean
foreground=White
background=DarkBlue
status_foreground=White
status_background=DarkCyan
```

Color values can be case-insensitive color names or `#RRGGBB` hex colors. Supported names include `Black`, `DarkBlue`, `DarkGreen`, `DarkCyan`, `DarkRed`, `DarkMagenta`, `DarkYellow`, `Grey`/`Gray`, `DarkGrey`/`DarkGray`, `Blue`, `Green`, `Cyan`, `Red`, `Magenta`, `Yellow`, and `White`. If a theme file cannot be read or contains invalid entries, Rim reports the error and keeps the current theme.
