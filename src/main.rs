use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    style::{ResetColor, SetBackgroundColor, SetForegroundColor},
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};
use rim::{
    BUILT_IN_THEME_COUNT, TextBuffer, Theme, built_in_theme, load_file, load_theme, save_file,
};
use std::{
    env,
    ffi::OsString,
    io::{self, Write},
    path::{Path, PathBuf},
};

struct TerminalGuard;

#[derive(Default)]
struct RenderCache {
    lines: Vec<String>,
    status_line: String,
    columns: u16,
    rows: u16,
    scroll_row: usize,
    scroll_column: usize,
    theme: Option<Theme>,
}

const HELP_LINES: &[&str] = &[
    "Rim editor - keyboard help",
    "",
    "Editing / navigation",
    "  Type characters   Insert at the cursor",
    "  Enter / Tab       Insert newline / tab",
    "  Backspace         Delete before the cursor",
    "  Delete            Delete at the cursor",
    "  Arrow keys        Move the cursor",
    "  Home / End        Move to line start / end",
    "",
    "Ctrl+S save | Ctrl+Q quit | F1/Esc close",
    "",
    "Themes",
    "F2 cycle built-in themes | F3 load local theme",
    "",
    "Theme file format: key=value",
    "Colors: names or #RRGGBB",
    "Required keys:",
    "name=Ocean",
    "foreground=White",
    "background=DarkBlue",
    "status_foreground=White",
    "status_background=DarkCyan",
];

impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let guard = Self;
        if let Err(error) = execute!(
            io::stdout(),
            EnterAlternateScreen,
            Hide,
            Clear(ClearType::All)
        ) {
            drop(guard);
            return Err(error);
        }
        Ok(guard)
    }

    fn prompt_line(&mut self, prompt: &str) -> io::Result<String> {
        let (_, rows) = terminal::size()?;
        terminal::disable_raw_mode()?;
        let input_result = (|| {
            let mut stdout = io::stdout();
            execute!(
                stdout,
                ResetColor,
                MoveTo(0, rows.saturating_sub(1)),
                Clear(ClearType::CurrentLine),
                Show
            )?;
            write!(stdout, "{prompt}")?;
            stdout.flush()?;
            let mut input = String::new();
            io::stdin().read_line(&mut input)?;
            Ok(input)
        })();
        let raw_mode_result = terminal::enable_raw_mode();
        let cursor_result = execute!(io::stdout(), Hide);

        raw_mode_result?;
        cursor_result?;
        input_result
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), Show, LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("rim: {error}");
        std::process::exit(1);
    }
}

fn run() -> io::Result<()> {
    let path = file_path()?;
    let mut buffer = load_file(&path)?;
    let mut terminal = TerminalGuard::enter()?;
    edit(&mut buffer, &path, &mut terminal)
}

fn file_path() -> io::Result<PathBuf> {
    if let Some(path) = env::args_os().nth(1) {
        return Ok(PathBuf::from(path));
    }

    print!("File to edit: ");
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    let path = input.trim_end_matches(|character| character == '\r' || character == '\n');
    if path.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a file path is required",
        ));
    }
    Ok(PathBuf::from(OsString::from(path)))
}

fn edit(buffer: &mut TextBuffer, path: &PathBuf, terminal: &mut TerminalGuard) -> io::Result<()> {
    let mut status = String::new();
    let mut modified = false;
    let mut help_open = false;
    let mut theme_index = 0;
    let mut theme = built_in_theme(theme_index);
    let mut render_cache = RenderCache::default();

    loop {
        draw(
            buffer,
            path,
            &status,
            modified,
            help_open,
            &theme,
            &mut render_cache,
        )?;
        status.clear();

        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }

        if key.code == KeyCode::F(1) {
            help_open = !help_open;
            continue;
        }
        if key.code == KeyCode::F(2) {
            theme_index = (theme_index + 1) % BUILT_IN_THEME_COUNT;
            theme = built_in_theme(theme_index);
            status = format!("Theme: {}", theme.name);
            continue;
        }
        if key.code == KeyCode::F(3) {
            let input = terminal.prompt_line("Theme file path: ")?;
            render_cache.invalidate();
            let theme_path =
                input.trim_end_matches(|character| character == '\r' || character == '\n');
            if theme_path.is_empty() {
                status = "Theme load cancelled".to_owned();
            } else {
                match load_theme(Path::new(theme_path)) {
                    Ok(custom_theme) => {
                        status = format!("Theme: {}", custom_theme.name);
                        theme = custom_theme;
                    }
                    Err(error) => status = format!("Theme load failed: {error}"),
                }
            }
            continue;
        }
        if help_open && key.code == KeyCode::Esc {
            help_open = false;
            continue;
        }

        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        if control && matches!(key.code, KeyCode::Char('s' | 'S')) {
            match save_file(path, buffer) {
                Ok(()) => {
                    modified = false;
                    status = format!("Saved {}", path.display());
                }
                Err(error) => status = format!("Save failed: {error}"),
            }
            continue;
        }
        if control && matches!(key.code, KeyCode::Char('q' | 'Q')) {
            break;
        }
        if help_open {
            continue;
        }

        let changed = match key.code {
            KeyCode::Char(character)
                if !key.modifiers.intersects(
                    KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER,
                ) && !character.is_control() =>
            {
                buffer.insert(character);
                true
            }
            KeyCode::Enter => {
                buffer.insert('\n');
                true
            }
            KeyCode::Tab => {
                buffer.insert('\t');
                true
            }
            KeyCode::Backspace => buffer.backspace(),
            KeyCode::Delete => buffer.delete(),
            KeyCode::Left => {
                buffer.move_left();
                false
            }
            KeyCode::Right => {
                buffer.move_right();
                false
            }
            KeyCode::Up => {
                buffer.move_up();
                false
            }
            KeyCode::Down => {
                buffer.move_down();
                false
            }
            KeyCode::Home => {
                buffer.move_home();
                false
            }
            KeyCode::End => {
                buffer.move_end();
                false
            }
            _ => false,
        };
        modified |= changed;
    }
    Ok(())
}

fn draw(
    buffer: &TextBuffer,
    path: &PathBuf,
    status: &str,
    modified: bool,
    help_open: bool,
    theme: &Theme,
    cache: &mut RenderCache,
) -> io::Result<()> {
    let (columns, rows) = terminal::size()?;
    let viewport_height = usize::from(rows.saturating_sub(1).max(1));
    let viewport_width = usize::from(columns.max(1));
    let (cursor_row, cursor_column) = buffer.cursor_position();

    let (frame_lines, scroll_row, scroll_column, gutter_width): (Vec<String>, usize, usize, usize) =
        if help_open {
            (
                (0..viewport_height)
                    .map(|row| {
                        HELP_LINES
                            .get(row)
                            .map(|line| visible_line(line, 0, viewport_width))
                            .unwrap_or_default()
                    })
                    .collect(),
                0,
                0,
                0,
            )
        } else {
            let mut scroll_row = cache.scroll_row;
            let mut scroll_column = cache.scroll_column;
            if cursor_row < scroll_row {
                scroll_row = cursor_row;
            } else if cursor_row >= scroll_row + viewport_height {
                scroll_row = cursor_row - viewport_height + 1;
            }

            let text = buffer.text();
            let lines: Vec<&str> = text.split('\n').collect();
            let number_width = lines.len().to_string().len();
            let gutter_width = number_width + 3;
            let content_width = viewport_width.saturating_sub(gutter_width);
            let scroll_width = content_width.max(1);
            if cursor_column < scroll_column {
                scroll_column = cursor_column;
            } else if cursor_column >= scroll_column + scroll_width {
                scroll_column = cursor_column - scroll_width + 1;
            }

            let frame_lines = (0..viewport_height)
                .map(|screen_row| {
                    let line_index = scroll_row + screen_row;
                    lines.get(line_index).map_or_else(String::new, |line| {
                        visible_line(
                            &numbered_line(
                                line_index + 1,
                                number_width,
                                line,
                                scroll_column,
                                content_width,
                            ),
                            0,
                            viewport_width,
                        )
                    })
                })
                .collect();
            (frame_lines, scroll_row, scroll_column, gutter_width)
        };
    let status_row = rows.saturating_sub(1);
    let modified_marker = if modified { " [modified]" } else { "" };
    let status_suffix = if status.is_empty() {
        String::new()
    } else {
        format!(" | {status}")
    };
    let frame_status = if help_open {
        visible_line(
            &format!("Help | F1 or Esc close | Ctrl+S save | Ctrl+Q quit{status_suffix}"),
            0,
            viewport_width,
        )
    } else {
        visible_line(
            &format!(
                "{} | Ln {}, Col {} | {}{} | F2 Theme F3 Load F1 Help Ctrl+S Save Ctrl+Q Quit{}",
                path.display(),
                cursor_row + 1,
                cursor_column + 1,
                theme.name,
                modified_marker,
                status_suffix
            ),
            0,
            viewport_width,
        )
    };
    let redraw_all = needs_full_redraw(cache, columns, rows, theme);
    let mut stdout = io::stdout();

    for screen_row in changed_rows(&cache.lines, &frame_lines, redraw_all) {
        let line = &frame_lines[screen_row];
        execute!(
            stdout,
            MoveTo(0, screen_row as u16),
            SetBackgroundColor(theme.background),
            SetForegroundColor(theme.foreground)
        )?;
        write!(stdout, "{line}")?;
        if line.chars().count() < viewport_width {
            execute!(stdout, Clear(ClearType::UntilNewLine))?;
        }
        execute!(stdout, ResetColor)?;
    }

    if redraw_all || cache.status_line != frame_status {
        execute!(stdout, MoveTo(0, status_row))?;
        execute!(
            stdout,
            SetBackgroundColor(theme.status_background),
            SetForegroundColor(theme.status_foreground)
        )?;
        write!(stdout, "{frame_status}")?;
        if frame_status.chars().count() < viewport_width {
            execute!(stdout, Clear(ClearType::UntilNewLine))?;
        }
        execute!(stdout, ResetColor)?;
    }

    if help_open {
        execute!(stdout, Hide)?;
    } else {
        let screen_column = gutter_width + cursor_column.saturating_sub(scroll_column);
        let screen_row = cursor_row.saturating_sub(scroll_row);
        execute!(
            stdout,
            MoveTo(
                screen_column.min(viewport_width.saturating_sub(1)) as u16,
                screen_row.min(viewport_height.saturating_sub(1)) as u16,
            ),
            Show
        )?;
    }
    stdout.flush()?;
    cache.lines = frame_lines;
    cache.status_line = frame_status;
    cache.columns = columns;
    cache.rows = rows;
    cache.theme = Some(theme.clone());
    if !help_open {
        cache.scroll_row = scroll_row;
        cache.scroll_column = scroll_column;
    }
    Ok(())
}

fn needs_full_redraw(cache: &RenderCache, columns: u16, rows: u16, theme: &Theme) -> bool {
    cache.columns != columns || cache.rows != rows || cache.theme.as_ref() != Some(theme)
}

impl RenderCache {
    fn invalidate(&mut self) {
        self.columns = 0;
        self.rows = 0;
    }
}

fn changed_rows(previous: &[String], current: &[String], force: bool) -> Vec<usize> {
    current
        .iter()
        .enumerate()
        .filter_map(|(row, line)| (force || previous.get(row) != Some(line)).then_some(row))
        .collect()
}

fn visible_line(line: &str, start: usize, width: usize) -> String {
    line.chars()
        .skip(start)
        .take(width)
        .map(visible_character)
        .collect()
}

fn numbered_line(
    line_number: usize,
    number_width: usize,
    line: &str,
    scroll_column: usize,
    content_width: usize,
) -> String {
    format!(
        "{line_number:>number_width$} | {}",
        visible_line(line, scroll_column, content_width)
    )
}

fn visible_character(character: char) -> char {
    if character.is_control() {
        ' '
    } else {
        character
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redraws_only_the_text_row_changed_by_typing() {
        let previous = vec!["first".to_owned(), "second".to_owned(), String::new()];
        let current = vec!["first!".to_owned(), "second".to_owned(), String::new()];

        assert_eq!(changed_rows(&previous, &current, false), vec![0]);
    }

    #[test]
    fn redraws_rows_cleared_by_deletion_and_all_rows_after_resize() {
        let previous = vec!["removed text".to_owned(), "unchanged".to_owned()];
        let current = vec![String::new(), "unchanged".to_owned()];

        assert_eq!(changed_rows(&previous, &current, false), vec![0]);
        assert_eq!(changed_rows(&previous, &current, true), vec![0, 1]);
    }

    #[test]
    fn editor_rows_include_right_aligned_line_numbers() {
        assert_eq!(numbered_line(12, 3, "content", 0, 7), " 12 | content");
    }

    #[test]
    fn help_lists_edit_navigation_save_and_quit_commands() {
        let help = HELP_LINES.join("\n");

        for command in [
            "Backspace",
            "Delete",
            "Arrow keys",
            "Home / End",
            "Ctrl+S",
            "Ctrl+Q",
            "F1/Esc",
            "F2",
            "F3",
            "status_foreground",
            "status_background",
        ] {
            assert!(help.contains(command));
        }
    }

    #[test]
    fn theme_changes_force_a_full_redraw() {
        let theme = built_in_theme(0);
        let cache = RenderCache {
            columns: 80,
            rows: 24,
            theme: Some(theme.clone()),
            ..RenderCache::default()
        };

        assert!(!needs_full_redraw(&cache, 80, 24, &theme));
        assert!(needs_full_redraw(&cache, 80, 24, &built_in_theme(1)));
    }
}
