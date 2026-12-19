use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute, queue,
    style::{Attribute, Color, ResetColor, SetAttribute, SetBackgroundColor, SetForegroundColor},
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};
use rim::{
    BUILT_IN_THEME_COUNT, TextBuffer, Theme, built_in_theme, load_file, load_theme, save_file,
};
use std::{
    borrow::Cow,
    env,
    ffi::OsString,
    io::{self, Write},
    path::{Path, PathBuf},
};

struct TerminalGuard;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextStyle {
    Normal,
    Muted,
    Emphasis,
    Syntax(TokenKind),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Segment {
    text: String,
    style: TextStyle,
}

impl Segment {
    fn new(text: impl Into<String>, style: TextStyle) -> Self {
        Self {
            text: text.into(),
            style,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct FrameRow {
    segments: Vec<Segment>,
}

impl FrameRow {
    fn new(segments: Vec<Segment>) -> Self {
        Self { segments }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Palette {
    Editor,
    Status,
}

const STATUS_HINTS: [(&str, &str); 5] = [
    ("F1", "Help"),
    ("F2", "Theme"),
    ("F3", "Load"),
    ("Ctrl+S", "Save"),
    ("Ctrl+Q", "Quit"),
];

const STATUS_HINT_PRIORITY: [usize; 5] = [0, 3, 4, 1, 2];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokenKind {
    Plain,
    Keyword,
    TypeName,
    String,
    Comment,
    Number,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Span {
    text: String,
    kind: TokenKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Language {
    Plain,
    Rust,
    C,
    Cpp,
}

#[derive(Debug, Default)]
struct LexerState {
    block_comment_depth: usize,
}

#[derive(Debug)]
struct HighlightCache {
    language: Language,
    lines: Vec<Vec<Span>>,
}

impl HighlightCache {
    fn build(language: Language, text: &str) -> Self {
        let mut state = LexerState::default();
        let lines = text
            .split('\n')
            .map(|line| highlight_line(line, language, &mut state))
            .collect();
        Self { language, lines }
    }
}

#[derive(Default)]
struct RenderCache {
    lines: Vec<FrameRow>,
    status_line: FrameRow,
    columns: u16,
    rows: u16,
    scroll_row: usize,
    scroll_column: usize,
    theme: Option<Theme>,
    cursor_visible: bool,
    highlight: Option<HighlightCache>,
}

const HELP_LINES: &[&str] = &[
    "Rim - keyboard help",
    "",
    "Editing",
    "  Type characters     Insert at cursor",
    "  Enter / Tab         New line / tab",
    "  Backspace / Delete  Delete before / at cursor",
    "  Arrow keys          Move cursor",
    "  Home / End          Start / end of line",
    "",
    "Files & view",
    "  Ctrl+S              Save file",
    "  Ctrl+Q              Quit",
    "  F1/Esc              Toggle / close help",
    "",
    "Themes",
    "  F2                  Cycle built-in themes",
    "  F3                  Load custom theme",
    "  Theme file: key=value lines",
    "  Required: name, foreground, background,",
    "            status_foreground, status_background",
    "  Colors: names or #RRGGBB",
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

    'editor: loop {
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

        let key = loop {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => break key,
                Event::Resize(_, _) => continue 'editor,
                _ => continue,
            }
        };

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
            KeyCode::Tab | KeyCode::Char('\t') => {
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
        if changed {
            render_cache.highlight = None;
        }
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

    let (frame_lines, scroll_row, scroll_column, gutter_width, cursor_display_column) = if help_open
    {
        (build_help(viewport_width, viewport_height), 0, 0, 0, 0)
    } else {
        let mut scroll_row = cache.scroll_row;
        let mut scroll_column = cache.scroll_column;
        // if cursor_row < scroll_row {
        //     scroll_row = cursor_row;
        // } else if cursor_row >= scroll_row + viewport_height {
        //     scroll_row = cursor_row - viewport_height + 1;
        // }

        let text = buffer.text();
        let lines: Vec<&str> = text.split('\n').collect();
        let language = Language::from_path(path);
        let highlight_stale = cache.highlight.as_ref().is_none_or(|highlight| {
            highlight.language != language || highlight.lines.len() != lines.len()
        });
        if highlight_stale {
            cache.highlight = Some(HighlightCache::build(language, &text));
        }
        let expanded_lines: Vec<Vec<Span>> = cache
            .highlight
            .as_ref()
            .expect("highlight cache is populated")
            .lines
            .iter()
            .map(|spans| expand_tabs_spans(spans))
            .collect();
        let cursor_display_column = lines
            .get(cursor_row)
            .map_or(0, |line| display_column(line, cursor_column));
        let number_width = lines.len().to_string().len();
        let gutter_width = number_width + 3;
        let content_width = viewport_width.saturating_sub(gutter_width);
        let scroll_width = content_width.max(1);
        if cursor_display_column < scroll_column {
            scroll_column = cursor_display_column;
        } else if cursor_display_column >= scroll_column + scroll_width {
            scroll_column = cursor_display_column - scroll_width + 1;
        }

        let frame_lines = (0..viewport_height)
            .map(|screen_row| {
                let line_index = scroll_row + screen_row;
                let Some(spans) = expanded_lines.get(line_index) else {
                    return FrameRow::new(vec![Segment::new("~", TextStyle::Muted)]);
                };
                let gutter = numbered_line(line_index + 1, number_width, "", 0, 0);
                let gutter_style = if line_index == cursor_row {
                    TextStyle::Emphasis
                } else {
                    TextStyle::Muted
                };
                let mut segments = vec![Segment::new(gutter, gutter_style)];
                for span in slice_spans(spans, scroll_column, content_width) {
                    let style = match span.kind {
                        TokenKind::Plain => TextStyle::Normal,
                        kind => TextStyle::Syntax(kind),
                    };
                    segments.push(Segment::new(span.text, style));
                }
                FrameRow::new(segments)
            })
            .collect();
        (
            frame_lines,
            scroll_row,
            scroll_column,
            gutter_width,
            cursor_display_column,
        )
    };
    let status_row = rows.saturating_sub(1);
    let frame_status = if help_open {
        build_help_status(status, viewport_width)
    } else {
        build_status(
            path.as_path(),
            modified,
            cursor_row,
            cursor_column,
            theme,
            status,
            viewport_width,
        )
    };
    let redraw_all = needs_full_redraw(cache, columns, rows, theme);
    let rows_to_redraw = changed_rows(&cache.lines, &frame_lines, redraw_all);
    let status_changed = redraw_all || cache.status_line != frame_status;
    let mut cursor_visible = cache.cursor_visible;
    let mut stdout = io::stdout();

    if (!rows_to_redraw.is_empty() || status_changed) && cursor_visible {
        queue!(stdout, Hide)?;
        cursor_visible = false;
    }

    for screen_row in rows_to_redraw {
        write_row(
            &mut stdout,
            screen_row as u16,
            &frame_lines[screen_row],
            theme,
            Palette::Editor,
            viewport_width,
        )?;
    }

    if status_changed {
        write_row(
            &mut stdout,
            status_row,
            &frame_status,
            theme,
            Palette::Status,
            viewport_width,
        )?;
    }

    if help_open {
        if cursor_visible {
            queue!(stdout, Hide)?;
            cursor_visible = false;
        }
    } else {
        let screen_column = gutter_width + cursor_display_column.saturating_sub(scroll_column);
        let screen_row = cursor_row.saturating_sub(scroll_row);
        queue!(
            stdout,
            MoveTo(
                screen_column.min(viewport_width.saturating_sub(1)) as u16,
                screen_row.min(viewport_height.saturating_sub(1)) as u16,
            )
        )?;
        if !cursor_visible {
            queue!(stdout, Show)?;
            cursor_visible = true;
        }
    }
    stdout.flush()?;
    cache.lines = frame_lines;
    cache.status_line = frame_status;
    cache.columns = columns;
    cache.rows = rows;
    cache.theme = Some(theme.clone());
    cache.cursor_visible = cursor_visible;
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
        self.cursor_visible = false;
    }
}

fn write_row(
    stdout: &mut impl Write,
    row: u16,
    frame_row: &FrameRow,
    theme: &Theme,
    palette: Palette,
    width: usize,
) -> io::Result<()> {
    let (foreground, background) = match palette {
        Palette::Editor => (theme.foreground, theme.background),
        Palette::Status => (theme.status_foreground, theme.status_background),
    };
    queue!(
        stdout,
        MoveTo(0, row),
        SetAttribute(Attribute::Reset),
        SetBackgroundColor(background),
        SetForegroundColor(foreground)
    )?;

    let mut used = 0usize;
    for segment in &frame_row.segments {
        if used >= width {
            break;
        }
        let remaining = width - used;
        let length = segment.text.chars().count();
        let chunk: Cow<'_, str> = if length <= remaining {
            Cow::Borrowed(segment.text.as_str())
        } else {
            Cow::Owned(segment.text.chars().take(remaining).collect())
        };
        let attribute = match segment.style {
            TextStyle::Normal => Attribute::Reset,
            TextStyle::Muted => Attribute::Dim,
            TextStyle::Emphasis => Attribute::Bold,
            TextStyle::Syntax(TokenKind::Keyword | TokenKind::TypeName) => Attribute::Bold,
            TextStyle::Syntax(_) => Attribute::Reset,
        };
        let segment_foreground = match segment.style {
            TextStyle::Syntax(kind) if palette == Palette::Editor => syntax_color(kind, theme),
            _ => foreground,
        };
        queue!(
            stdout,
            SetAttribute(attribute),
            SetBackgroundColor(background),
            SetForegroundColor(segment_foreground)
        )?;
        write!(stdout, "{chunk}")?;
        used += chunk.chars().count();
    }

    if used < width {
        queue!(stdout, Clear(ClearType::UntilNewLine))?;
    }
    queue!(stdout, SetAttribute(Attribute::Reset), ResetColor)?;
    Ok(())
}

fn push_segment(segments: &mut Vec<Segment>, text: impl Into<String>, style: TextStyle) {
    let text = text.into();
    if !text.is_empty() {
        segments.push(Segment::new(text, style));
    }
}

fn segments_width(segments: &[Segment]) -> usize {
    segments
        .iter()
        .map(|segment| segment.text.chars().count())
        .sum()
}

fn clip_segments(segments: &[Segment], max_chars: usize) -> Vec<Segment> {
    let mut remaining = max_chars;
    let mut clipped = Vec::new();
    for segment in segments {
        if remaining == 0 {
            break;
        }
        let length = segment.text.chars().count();
        if length <= remaining {
            clipped.push(segment.clone());
            remaining -= length;
        } else {
            clipped.push(Segment::new(
                segment.text.chars().take(remaining).collect::<String>(),
                segment.style,
            ));
            remaining = 0;
        }
    }
    clipped
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

fn truncate_left(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        text.to_owned()
    } else if max_chars == 0 {
        String::new()
    } else if max_chars == 1 {
        "…".to_owned()
    } else {
        let mut shortened = String::from("…");
        shortened.extend(chars[chars.len() - (max_chars - 1)..].iter());
        shortened
    }
}

fn help_line_segments(line: &str) -> Vec<Segment> {
    if line.is_empty() {
        return Vec::new();
    }
    if !line.starts_with("  ") {
        return vec![Segment::new(line, TextStyle::Emphasis)];
    }
    let rest = &line[2..];
    if rest.starts_with(' ') {
        return vec![Segment::new(line, TextStyle::Muted)];
    }
    let chars: Vec<char> = rest.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == ' ' {
            let start = index;
            while index < chars.len() && chars[index] == ' ' {
                index += 1;
            }
            if index - start >= 2 {
                let key: String = line.chars().take(2 + start).collect();
                let description: String = line.chars().skip(2 + start).collect();
                return vec![
                    Segment::new(key, TextStyle::Emphasis),
                    Segment::new(description, TextStyle::Normal),
                ];
            }
        } else {
            index += 1;
        }
    }
    vec![Segment::new(line, TextStyle::Muted)]
}

fn build_help(width: usize, height: usize) -> Vec<FrameRow> {
    if width < 12 {
        return (0..height)
            .map(|row| {
                FrameRow::new(
                    HELP_LINES
                        .get(row)
                        .map(|line| clip_segments(&help_line_segments(line), width))
                        .unwrap_or_default(),
                )
            })
            .collect();
    }

    let panel_width = width.min(66);
    let inner_width = panel_width - 4;
    let left_margin = (width - panel_width) / 2;
    let right_margin = width - panel_width - left_margin;
    let panel_height = HELP_LINES.len() + 2;
    let top_margin = height.saturating_sub(panel_height) / 2;

    (0..height)
        .map(|screen_row| {
            if screen_row < top_margin || screen_row >= top_margin + panel_height {
                return FrameRow::default();
            }
            let panel_row = screen_row - top_margin;
            let mut segments = Vec::new();
            if left_margin > 0 {
                push_segment(&mut segments, " ".repeat(left_margin), TextStyle::Normal);
            }
            if panel_row == 0 || panel_row == panel_height - 1 {
                let (left, right) = if panel_row == 0 {
                    ('┌', '┐')
                } else {
                    ('└', '┘')
                };
                push_segment(
                    &mut segments,
                    format!("{left}{}{right}", "─".repeat(panel_width - 2)),
                    TextStyle::Muted,
                );
            } else {
                let help_text = HELP_LINES.get(panel_row - 1).copied().unwrap_or_default();
                let content = clip_segments(&help_line_segments(help_text), inner_width);
                let content_width = segments_width(&content);
                let padding = inner_width.saturating_sub(content_width);
                push_segment(&mut segments, "│ ", TextStyle::Muted);
                segments.extend(content);
                if padding > 0 {
                    push_segment(&mut segments, " ".repeat(padding), TextStyle::Normal);
                }
                push_segment(&mut segments, " │", TextStyle::Muted);
            }
            if right_margin > 0 {
                push_segment(&mut segments, " ".repeat(right_margin), TextStyle::Normal);
            }
            FrameRow::new(segments)
        })
        .collect()
}

fn build_status(
    path: &Path,
    modified: bool,
    cursor_row: usize,
    cursor_column: usize,
    theme: &Theme,
    status: &str,
    width: usize,
) -> FrameRow {
    let position = format!("Ln {}, Col {}", cursor_row + 1, cursor_column + 1);
    let path_text = path.display().to_string();
    let marker = if modified { "*" } else { "" };
    let separator = " │ ";
    let fixed_width = 1
        + marker.chars().count()
        + separator.chars().count()
        + position.chars().count()
        + separator.chars().count()
        + theme.name.chars().count();
    let file_budget = width.saturating_sub(fixed_width);
    let file_text = if file_budget > 0 {
        truncate_left(&path_text, file_budget)
    } else {
        String::new()
    };

    let mut segments = Vec::new();
    push_segment(&mut segments, " ", TextStyle::Normal);
    push_segment(&mut segments, file_text, TextStyle::Emphasis);
    if modified {
        push_segment(&mut segments, "*", TextStyle::Emphasis);
    }
    push_segment(&mut segments, separator, TextStyle::Muted);
    push_segment(&mut segments, position, TextStyle::Normal);
    push_segment(&mut segments, separator, TextStyle::Muted);
    push_segment(&mut segments, theme.name.clone(), TextStyle::Normal);

    let used = segments_width(&segments);
    let remaining = width.saturating_sub(used + separator.chars().count());
    if remaining > 0 {
        if !status.is_empty() {
            push_segment(&mut segments, separator, TextStyle::Muted);
            push_segment(
                &mut segments,
                truncate_chars(status, remaining),
                TextStyle::Emphasis,
            );
        } else {
            append_hints(&mut segments, remaining);
        }
    }
    FrameRow::new(clip_segments(&segments, width))
}

fn append_hints(segments: &mut Vec<Segment>, available: usize) {
    let mut selected = [false; STATUS_HINTS.len()];
    let mut hints_width = 0usize;
    for &index in &STATUS_HINT_PRIORITY {
        let (key, label) = STATUS_HINTS[index];
        let hint_width = key.chars().count() + 1 + label.chars().count();
        let extra = if hints_width == 0 {
            hint_width
        } else {
            2 + hint_width
        };
        if hints_width + extra <= available {
            selected[index] = true;
            hints_width += extra;
        }
    }
    if hints_width == 0 {
        return;
    }

    push_segment(segments, " │ ", TextStyle::Muted);
    let mut first = true;
    for (index, &(key, label)) in STATUS_HINTS.iter().enumerate() {
        if !selected[index] {
            continue;
        }
        if !first {
            push_segment(segments, "  ", TextStyle::Muted);
        }
        first = false;
        push_segment(segments, key, TextStyle::Emphasis);
        push_segment(segments, " ", TextStyle::Normal);
        push_segment(segments, label, TextStyle::Normal);
    }
}

fn build_help_status(status: &str, width: usize) -> FrameRow {
    let separator = " │ ";
    let mut segments = Vec::new();
    push_segment(&mut segments, " Help", TextStyle::Emphasis);
    for (key, label) in [("F1/Esc", "Close"), ("Ctrl+S", "Save"), ("Ctrl+Q", "Quit")] {
        push_segment(&mut segments, separator, TextStyle::Muted);
        push_segment(&mut segments, key, TextStyle::Emphasis);
        push_segment(&mut segments, " ", TextStyle::Normal);
        push_segment(&mut segments, label, TextStyle::Normal);
    }
    if !status.is_empty() {
        let used = segments_width(&segments);
        if used + separator.chars().count() < width {
            push_segment(&mut segments, separator, TextStyle::Muted);
            push_segment(
                &mut segments,
                truncate_chars(status, width - used - separator.chars().count()),
                TextStyle::Emphasis,
            );
        }
    }
    FrameRow::new(clip_segments(&segments, width))
}

fn changed_rows<T: PartialEq>(previous: &[T], current: &[T], force: bool) -> Vec<usize> {
    current
        .iter()
        .enumerate()
        .filter_map(|(row, line)| (force || previous.get(row) != Some(line)).then_some(row))
        .collect()
}

const TAB_WIDTH: usize = 4;

fn syntax_color(kind: TokenKind, theme: &Theme) -> Color {
    if matches!(kind, TokenKind::Plain) {
        return theme.foreground;
    }
    if theme.name == "Amber" {
        return match kind {
            TokenKind::Keyword => Color::Cyan,
            TokenKind::TypeName => Color::White,
            TokenKind::String => Color::Green,
            TokenKind::Comment => Color::DarkGrey,
            TokenKind::Number => Color::Magenta,
            TokenKind::Plain => theme.foreground,
        };
    }
    if theme.background == Color::White {
        return match kind {
            TokenKind::Keyword => Color::DarkBlue,
            TokenKind::TypeName => Color::DarkCyan,
            TokenKind::String => Color::DarkGreen,
            TokenKind::Comment => Color::DarkGrey,
            TokenKind::Number => Color::DarkMagenta,
            TokenKind::Plain => theme.foreground,
        };
    }
    match kind {
        TokenKind::Keyword => Color::Cyan,
        TokenKind::TypeName => Color::Green,
        TokenKind::String => Color::Yellow,
        TokenKind::Comment => Color::DarkGrey,
        TokenKind::Number => Color::Magenta,
        TokenKind::Plain => theme.foreground,
    }
}

fn expand_tabs_spans(spans: &[Span]) -> Vec<Span> {
    let mut expanded = Vec::new();
    let mut column = 0;
    for span in spans {
        let mut text = String::new();
        for character in span.text.chars() {
            if character == '\t' {
                let spaces = TAB_WIDTH - (column % TAB_WIDTH);
                text.extend(std::iter::repeat_n(' ', spaces));
                column += spaces;
            } else {
                text.push(visible_character(character));
                column += 1;
            }
        }
        push_span(&mut expanded, &text, span.kind);
    }
    expanded
}

fn slice_spans(spans: &[Span], start: usize, width: usize) -> Vec<Span> {
    if width == 0 {
        return Vec::new();
    }
    let end = start.saturating_add(width);
    let mut column = 0;
    let mut sliced = Vec::new();
    for span in spans {
        let length = span.text.chars().count();
        let span_start = column;
        let span_end = column + length;
        column = span_end;
        if span_end <= start || span_start >= end {
            continue;
        }
        let skip = start.saturating_sub(span_start);
        let take = span_end.min(end) - span_start.max(start);
        if take == 0 {
            continue;
        }
        let text: String = span.text.chars().skip(skip).take(take).collect();
        push_span(&mut sliced, &text, span.kind);
    }
    sliced
}

impl Language {
    fn from_path(path: &Path) -> Self {
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match extension.as_str() {
            "rs" => Self::Rust,
            "c" | "h" => Self::C,
            "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" => Self::Cpp,
            _ => Self::Plain,
        }
    }

    fn classify_word(self, word: &str) -> Option<TokenKind> {
        let (keywords, types): (&[&str], &[&str]) = match self {
            Self::Plain => return None,
            Self::Rust => (RUST_KEYWORDS, RUST_TYPES),
            Self::C => (C_KEYWORDS, C_TYPES),
            Self::Cpp => (CPP_KEYWORDS, CPP_TYPES),
        };
        if types.contains(&word) {
            Some(TokenKind::TypeName)
        } else if keywords.contains(&word) {
            Some(TokenKind::Keyword)
        } else {
            None
        }
    }

    fn nested_block_comments(self) -> bool {
        matches!(self, Self::Rust)
    }
}

const RUST_KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "if", "impl", "in",
    "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "raw", "ref",
    "return", "safe", "self", "static", "struct", "super", "trait", "true", "try", "typeof",
    "union", "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

const RUST_TYPES: &[&str] = &[
    "bool", "char", "f32", "f64", "i128", "i16", "i32", "i64", "i8", "isize", "str", "u128", "u16",
    "u32", "u64", "u8", "usize", "Self",
];

const C_KEYWORDS: &[&str] = &[
    "_Alignas",
    "_Alignof",
    "_Atomic",
    "_Generic",
    "_Imaginary",
    "_Noreturn",
    "_Static_assert",
    "_Thread_local",
    "asm",
    "auto",
    "break",
    "case",
    "const",
    "continue",
    "default",
    "do",
    "else",
    "enum",
    "extern",
    "for",
    "goto",
    "if",
    "inline",
    "register",
    "restrict",
    "return",
    "sizeof",
    "static",
    "struct",
    "switch",
    "typedef",
    "union",
    "volatile",
    "while",
];

const C_TYPES: &[&str] = &[
    "_Bool",
    "bool",
    "char",
    "double",
    "float",
    "int",
    "int16_t",
    "int32_t",
    "int64_t",
    "int8_t",
    "intptr_t",
    "long",
    "ptrdiff_t",
    "short",
    "signed",
    "size_t",
    "ssize_t",
    "uint16_t",
    "uint32_t",
    "uint64_t",
    "uint8_t",
    "uintptr_t",
    "unsigned",
    "void",
];

const CPP_KEYWORDS: &[&str] = &[
    "_Alignas",
    "_Alignof",
    "_Atomic",
    "_Generic",
    "_Noreturn",
    "_Static_assert",
    "_Thread_local",
    "alignas",
    "alignof",
    "and",
    "and_eq",
    "asm",
    "auto",
    "bitand",
    "bitor",
    "break",
    "case",
    "catch",
    "class",
    "co_await",
    "co_return",
    "co_yield",
    "compl",
    "concept",
    "const",
    "const_cast",
    "consteval",
    "constexpr",
    "constinit",
    "continue",
    "decltype",
    "default",
    "delete",
    "do",
    "dynamic_cast",
    "else",
    "enum",
    "explicit",
    "export",
    "extern",
    "false",
    "final",
    "for",
    "friend",
    "goto",
    "if",
    "import",
    "inline",
    "module",
    "mutable",
    "namespace",
    "new",
    "noexcept",
    "not",
    "not_eq",
    "nullptr",
    "operator",
    "or",
    "or_eq",
    "override",
    "private",
    "protected",
    "public",
    "register",
    "reinterpret_cast",
    "requires",
    "restrict",
    "return",
    "sizeof",
    "static",
    "static_assert",
    "static_cast",
    "struct",
    "switch",
    "template",
    "this",
    "thread_local",
    "throw",
    "transaction_safe",
    "true",
    "try",
    "typedef",
    "typeid",
    "typename",
    "union",
    "using",
    "virtual",
    "volatile",
    "while",
    "xor",
    "xor_eq",
];

const CPP_TYPES: &[&str] = &[
    "_Bool",
    "bool",
    "char",
    "char16_t",
    "char32_t",
    "char8_t",
    "double",
    "float",
    "int",
    "int16_t",
    "int32_t",
    "int64_t",
    "int8_t",
    "intptr_t",
    "long",
    "ptrdiff_t",
    "short",
    "signed",
    "size_t",
    "ssize_t",
    "uint16_t",
    "uint32_t",
    "uint64_t",
    "uint8_t",
    "uintptr_t",
    "unsigned",
    "void",
    "wchar_t",
];

fn push_span(spans: &mut Vec<Span>, text: &str, kind: TokenKind) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = spans.last_mut() {
        if last.kind == kind {
            last.text.push_str(text);
            return;
        }
    }
    spans.push(Span {
        text: text.to_owned(),
        kind,
    });
}

fn consume_block_comment_body(
    chars: &[char],
    index: &mut usize,
    nested: bool,
    depth: &mut usize,
) -> String {
    let mut text = String::new();
    while *index < chars.len() && *depth > 0 {
        if nested && chars[*index] == '/' && chars.get(*index + 1) == Some(&'*') {
            *depth += 1;
            text.push_str("/*");
            *index += 2;
        } else if chars[*index] == '*' && chars.get(*index + 1) == Some(&'/') {
            *depth -= 1;
            text.push_str("*/");
            *index += 2;
        } else {
            text.push(chars[*index]);
            *index += 1;
        }
    }
    text
}

fn consume_quoted(chars: &[char], index: &mut usize, quote: char) -> String {
    let mut text = String::new();
    text.push(chars[*index]);
    *index += 1;
    let mut escaped = false;
    while *index < chars.len() {
        let character = chars[*index];
        text.push(character);
        *index += 1;
        if escaped {
            escaped = false;
        } else if character == '\\' {
            escaped = true;
        } else if character == quote {
            break;
        }
    }
    text
}

fn rust_char_literal_ahead(chars: &[char], start: usize) -> bool {
    match chars.get(start + 1) {
        Some('\\') => true,
        Some(_) => chars.get(start + 2) == Some(&'\''),
        None => false,
    }
}

fn highlight_line(line: &str, language: Language, state: &mut LexerState) -> Vec<Span> {
    let mut spans = Vec::new();
    if language == Language::Plain || line.is_empty() {
        push_span(&mut spans, line, TokenKind::Plain);
        return spans;
    }

    let chars: Vec<char> = line.chars().collect();
    let nested = language.nested_block_comments();
    let mut index = 0;
    while index < chars.len() {
        if state.block_comment_depth > 0 {
            let text = consume_block_comment_body(
                &chars,
                &mut index,
                nested,
                &mut state.block_comment_depth,
            );
            push_span(&mut spans, &text, TokenKind::Comment);
            continue;
        }

        let character = chars[index];
        let next = chars.get(index + 1).copied();

        if character == '/' && next == Some('/') {
            let text: String = chars[index..].iter().collect();
            push_span(&mut spans, &text, TokenKind::Comment);
            break;
        }
        if character == '/' && next == Some('*') {
            index += 2;
            state.block_comment_depth = 1;
            let mut text = String::from("/*");
            text.push_str(&consume_block_comment_body(
                &chars,
                &mut index,
                nested,
                &mut state.block_comment_depth,
            ));
            push_span(&mut spans, &text, TokenKind::Comment);
            continue;
        }
        if character == '"' {
            let text = consume_quoted(&chars, &mut index, '"');
            push_span(&mut spans, &text, TokenKind::String);
            continue;
        }
        if character == '\'' {
            if language == Language::Rust {
                if rust_char_literal_ahead(&chars, index) {
                    let text = consume_quoted(&chars, &mut index, '\'');
                    push_span(&mut spans, &text, TokenKind::String);
                } else {
                    let start = index;
                    index += 1;
                    while index < chars.len()
                        && (chars[index].is_alphanumeric() || chars[index] == '_')
                    {
                        index += 1;
                    }
                    let text: String = chars[start..index].iter().collect();
                    push_span(&mut spans, &text, TokenKind::Plain);
                }
            } else {
                let text = consume_quoted(&chars, &mut index, '\'');
                push_span(&mut spans, &text, TokenKind::String);
            }
            continue;
        }
        if character.is_ascii_digit() {
            let start = index;
            while index < chars.len() {
                let current = chars[index];
                let decimal_point = current == '.'
                    && chars
                        .get(index + 1)
                        .is_some_and(|next| next.is_ascii_digit());
                if current.is_ascii_alphanumeric() || current == '_' || decimal_point {
                    index += 1;
                } else {
                    break;
                }
            }
            let text: String = chars[start..index].iter().collect();
            push_span(&mut spans, &text, TokenKind::Number);
            continue;
        }
        if character.is_alphabetic() || character == '_' {
            let start = index;
            while index < chars.len() && (chars[index].is_alphanumeric() || chars[index] == '_') {
                index += 1;
            }
            let word: String = chars[start..index].iter().collect();
            let kind = language.classify_word(&word).unwrap_or(TokenKind::Plain);
            push_span(&mut spans, &word, kind);
            continue;
        }

        let mut buffer = [0u8; 4];
        push_span(
            &mut spans,
            character.encode_utf8(&mut buffer),
            TokenKind::Plain,
        );
        index += 1;
    }
    spans
}

fn display_column(line: &str, char_column: usize) -> usize {
    let mut column = 0;
    for character in line.chars().take(char_column) {
        if character == '\t' {
            column += TAB_WIDTH - (column % TAB_WIDTH);
        } else {
            column += 1;
        }
    }
    column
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

    #[test]
    fn status_bar_adapts_information_and_shortcuts_to_width() {
        let theme = built_in_theme(0);
        let path = Path::new("notes.txt");

        let narrow = build_status(path, false, 0, 0, &theme, "", 40);
        assert!(segments_width(&narrow.segments) <= 40);

        let wide = build_status(path, true, 11, 3, &theme, "", 100);
        let text: String = wide
            .segments
            .iter()
            .map(|segment| segment.text.as_str())
            .collect();
        assert!(text.contains("notes.txt*"));
        assert!(text.contains("Ln 12, Col 4"));
        assert!(text.contains("Classic"));
        assert!(text.contains("Ctrl+S Save"));
        assert!(text.contains("Ctrl+Q Quit"));
        assert!(segments_width(&wide.segments) <= 100);

        let saved = build_status(path, false, 0, 0, &theme, "Saved notes.txt", 80);
        let text: String = saved
            .segments
            .iter()
            .map(|segment| segment.text.as_str())
            .collect();
        assert!(text.contains("Saved notes.txt"));
        assert!(!text.contains("Ctrl+Q Quit"));
    }

    #[test]
    fn help_overlay_is_framed_and_fits_the_screen() {
        let rows = build_help(80, 23);

        assert_eq!(rows.len(), 23);
        for row in &rows {
            assert!(segments_width(&row.segments) <= 80);
        }

        let top: String = rows[0]
            .segments
            .iter()
            .map(|segment| segment.text.as_str())
            .collect();
        let bottom: String = rows[22]
            .segments
            .iter()
            .map(|segment| segment.text.as_str())
            .collect();
        assert!(top.contains('┌') && top.contains('┐'));
        assert!(bottom.contains('└') && bottom.contains('┘'));

        let title: String = rows[1]
            .segments
            .iter()
            .map(|segment| segment.text.as_str())
            .collect();
        assert!(title.contains("Rim - keyboard help"));
    }

    #[test]
    fn tabs_expand_to_tab_stops_and_advance_the_display_column() {
        fn expanded(text: &str) -> String {
            let spans = expand_tabs_spans(&[Span {
                text: text.to_owned(),
                kind: TokenKind::Plain,
            }]);
            spans.into_iter().map(|span| span.text).collect()
        }

        assert_eq!(expanded("\tx"), "    x");
        assert_eq!(expanded("a\tb"), "a   b");
        assert_eq!(expanded("abcd\te"), "abcd    e");
        assert_eq!(display_column("\tx", 0), 0);
        assert_eq!(display_column("\tx", 1), 4);
        assert_eq!(display_column("\tx", 2), 5);
        assert_eq!(display_column("a\tb", 2), 4);
    }

    #[test]
    fn tab_expansion_preserves_tokens_and_horizontal_slicing_crosses_spans() {
        let spans = vec![
            Span {
                text: "ab".to_owned(),
                kind: TokenKind::Keyword,
            },
            Span {
                text: "\tcd".to_owned(),
                kind: TokenKind::String,
            },
        ];
        let expanded = expand_tabs_spans(&spans);
        assert_eq!(expanded.len(), 2);
        assert_eq!(expanded[0].text, "ab");
        assert_eq!(expanded[0].kind, TokenKind::Keyword);
        assert_eq!(expanded[1].text, "  cd");
        assert_eq!(expanded[1].kind, TokenKind::String);

        let sliced = slice_spans(&expanded, 3, 3);
        let text: String = sliced.iter().map(|span| span.text.as_str()).collect();
        assert_eq!(text, " cd");
        assert!(sliced.iter().all(|span| span.kind == TokenKind::String));
    }

    #[test]
    fn rust_lexer_highlights_keywords_types_numbers_strings_and_comments() {
        let mut state = LexerState::default();
        let spans = highlight_line(
            "let count: i32 = 42; let text = \"hi // not comment\"; // note",
            Language::Rust,
            &mut state,
        );

        assert!(
            spans
                .iter()
                .any(|span| span.kind == TokenKind::Keyword && span.text == "let")
        );
        assert!(
            spans
                .iter()
                .any(|span| span.kind == TokenKind::TypeName && span.text == "i32")
        );
        assert!(
            spans
                .iter()
                .any(|span| span.kind == TokenKind::Number && span.text == "42")
        );
        assert!(
            spans
                .iter()
                .any(|span| span.kind == TokenKind::String && span.text == "\"hi // not comment\"")
        );
        assert!(
            spans
                .iter()
                .any(|span| span.kind == TokenKind::Comment && span.text == "// note")
        );
    }

    #[test]
    fn rust_lifetimes_are_not_strings_while_char_literals_are() {
        let mut state = LexerState::default();
        let spans = highlight_line(
            "let c = 'x'; let r: &'a str = \"hi\";",
            Language::Rust,
            &mut state,
        );

        assert!(
            spans
                .iter()
                .any(|span| span.kind == TokenKind::String && span.text == "'x'")
        );
        assert!(
            spans
                .iter()
                .any(|span| span.kind == TokenKind::String && span.text == "\"hi\"")
        );
        assert!(
            !spans
                .iter()
                .any(|span| span.kind == TokenKind::String && span.text.contains("'a"))
        );

        let mut c_state = LexerState::default();
        let c_spans = highlight_line("char c = 'a';", Language::C, &mut c_state);
        assert!(
            c_spans
                .iter()
                .any(|span| span.kind == TokenKind::String && span.text == "'a'")
        );
    }

    #[test]
    fn block_comments_carry_state_across_lines() {
        let cache =
            HighlightCache::build(Language::Rust, "/* start\nstill comment\n*/ fn main() {}");

        assert_eq!(cache.lines.len(), 3);
        assert!(
            cache.lines[0]
                .iter()
                .any(|span| span.kind == TokenKind::Comment)
        );
        assert_eq!(cache.lines[1].len(), 1);
        assert_eq!(cache.lines[1][0].kind, TokenKind::Comment);
        assert_eq!(cache.lines[1][0].text, "still comment");
        assert!(
            cache.lines[2]
                .iter()
                .any(|span| span.kind == TokenKind::Comment && span.text == "*/")
        );
        assert!(
            cache.lines[2]
                .iter()
                .any(|span| span.kind == TokenKind::Keyword && span.text == "fn")
        );
    }

    #[test]
    fn rust_block_comments_nest_but_c_block_comments_do_not() {
        let rust =
            HighlightCache::build(Language::Rust, "/* outer /* inner */ still */ fn main() {}");
        assert_eq!(rust.lines.len(), 1);
        let comment: String = rust.lines[0]
            .iter()
            .filter(|span| span.kind == TokenKind::Comment)
            .map(|span| span.text.as_str())
            .collect();
        assert_eq!(comment, "/* outer /* inner */ still */");
        assert!(
            rust.lines[0]
                .iter()
                .any(|span| span.kind == TokenKind::Keyword && span.text == "fn")
        );

        let c = HighlightCache::build(Language::C, "/* outer /* inner */ int main() {}");
        assert!(
            c.lines[0]
                .iter()
                .any(|span| span.kind == TokenKind::TypeName && span.text == "int")
        );
    }

    #[test]
    fn language_is_detected_from_file_extension() {
        assert_eq!(Language::from_path(Path::new("main.rs")), Language::Rust);
        assert_eq!(Language::from_path(Path::new("hello.c")), Language::C);
        assert_eq!(Language::from_path(Path::new("hello.h")), Language::C);
        assert_eq!(Language::from_path(Path::new("main.cpp")), Language::Cpp);
        assert_eq!(Language::from_path(Path::new("notes.txt")), Language::Plain);
    }
}
