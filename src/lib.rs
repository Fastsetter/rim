use crossterm::style::Color;
use std::{fs, io, path::Path};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextBuffer {
    characters: Vec<char>,
    cursor: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    pub name: String,
    pub foreground: Color,
    pub background: Color,
    pub status_foreground: Color,
    pub status_background: Color,
}

pub const BUILT_IN_THEME_COUNT: usize = 3;

pub fn built_in_theme(index: usize) -> Theme {
    match index % BUILT_IN_THEME_COUNT {
        0 => Theme {
            name: "Classic".to_owned(),
            foreground: Color::White,
            background: Color::Black,
            status_foreground: Color::Black,
            status_background: Color::DarkCyan,
        },
        1 => Theme {
            name: "Light".to_owned(),
            foreground: Color::Black,
            background: Color::White,
            status_foreground: Color::White,
            status_background: Color::DarkBlue,
        },
        _ => Theme {
            name: "Amber".to_owned(),
            foreground: Color::Yellow,
            background: Color::Black,
            status_foreground: Color::Black,
            status_background: Color::DarkYellow,
        },
    }
}

pub fn load_theme(path: &Path) -> io::Result<Theme> {
    let contents = fs::read_to_string(path)?;
    parse_theme(&contents)
}

fn parse_theme(contents: &str) -> io::Result<Theme> {
    let mut fields = std::collections::BTreeMap::new();
    for (line_index, line) in contents.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(invalid_theme(format!(
                "line {} must use key=value",
                line_index + 1
            )));
        };
        let key = key.trim();
        let value = value.trim();
        if !matches!(
            key,
            "name" | "foreground" | "background" | "status_foreground" | "status_background"
        ) {
            return Err(invalid_theme(format!(
                "line {} has unknown key '{key}'",
                line_index + 1
            )));
        }
        if fields.insert(key.to_owned(), value.to_owned()).is_some() {
            return Err(invalid_theme(format!("duplicate key '{key}'")));
        }
    }

    let name = required_theme_field(&fields, "name")?;
    if name.is_empty() {
        return Err(invalid_theme("name cannot be empty"));
    }
    Ok(Theme {
        name: name.to_owned(),
        foreground: parse_theme_color(required_theme_field(&fields, "foreground")?)?,
        background: parse_theme_color(required_theme_field(&fields, "background")?)?,
        status_foreground: parse_theme_color(required_theme_field(&fields, "status_foreground")?)?,
        status_background: parse_theme_color(required_theme_field(&fields, "status_background")?)?,
    })
}

fn required_theme_field<'a>(
    fields: &'a std::collections::BTreeMap<String, String>,
    name: &str,
) -> io::Result<&'a str> {
    fields
        .get(name)
        .map(String::as_str)
        .ok_or_else(|| invalid_theme(format!("missing required key '{name}'")))
}

fn parse_theme_color(value: &str) -> io::Result<Color> {
    let color = match value.to_ascii_lowercase().as_str() {
        "black" => Color::Black,
        "darkblue" | "dark_blue" => Color::DarkBlue,
        "darkgreen" | "dark_green" => Color::DarkGreen,
        "darkcyan" | "dark_cyan" => Color::DarkCyan,
        "darkred" | "dark_red" => Color::DarkRed,
        "darkmagenta" | "dark_magenta" => Color::DarkMagenta,
        "darkyellow" | "dark_yellow" => Color::DarkYellow,
        "grey" | "gray" => Color::Grey,
        "darkgrey" | "darkgray" | "dark_grey" | "dark_gray" => Color::DarkGrey,
        "blue" => Color::Blue,
        "green" => Color::Green,
        "cyan" => Color::Cyan,
        "red" => Color::Red,
        "magenta" => Color::Magenta,
        "yellow" => Color::Yellow,
        "white" => Color::White,
        _ => {
            let Some(hex) = value.strip_prefix('#') else {
                return Err(invalid_theme(format!("invalid color '{value}'")));
            };
            if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err(invalid_theme(format!("invalid color '{value}'")));
            }
            let component = |start| {
                u8::from_str_radix(&hex[start..start + 2], 16)
                    .map_err(|_| invalid_theme(format!("invalid color '{value}'")))
            };
            Color::Rgb {
                r: component(0)?,
                g: component(2)?,
                b: component(4)?,
            }
        }
    };
    Ok(color)
}

fn invalid_theme(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

impl TextBuffer {
    pub fn new(text: String) -> Self {
        let characters: Vec<char> = text.chars().collect();
        let cursor = characters.len();
        Self { characters, cursor }
    }

    pub fn text(&self) -> String {
        self.characters.iter().collect()
    }

    pub fn cursor_position(&self) -> (usize, usize) {
        let line_start = self.characters[..self.cursor]
            .iter()
            .rposition(|character| *character == '\n')
            .map_or(0, |index| index + 1);
        let line = self.characters[..self.cursor]
            .iter()
            .filter(|character| **character == '\n')
            .count();
        (line, self.cursor - line_start)
    }

    pub fn insert(&mut self, character: char) {
        self.characters.insert(self.cursor, character);
        self.cursor += 1;
    }

    pub fn backspace(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        self.cursor -= 1;
        self.characters.remove(self.cursor);
        true
    }

    pub fn delete(&mut self) -> bool {
        if self.cursor == self.characters.len() {
            return false;
        }
        self.characters.remove(self.cursor);
        true
    }

    pub fn move_left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn move_right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.characters.len());
    }

    pub fn move_home(&mut self) {
        let line_start = self.characters[..self.cursor]
            .iter()
            .rposition(|character| *character == '\n')
            .map_or(0, |index| index + 1);
        self.cursor = line_start;
    }

    pub fn move_end(&mut self) {
        self.cursor = self.characters[self.cursor..]
            .iter()
            .position(|character| *character == '\n')
            .map_or(self.characters.len(), |offset| self.cursor + offset);
    }

    pub fn move_up(&mut self) {
        let (line, column) = self.cursor_position();
        if line == 0 {
            return;
        }
        let previous_line_end = self.characters[..self.cursor]
            .iter()
            .rposition(|character| *character == '\n')
            .unwrap_or(0);
        let previous_line_start = self.characters[..previous_line_end]
            .iter()
            .rposition(|character| *character == '\n')
            .map_or(0, |index| index + 1);
        self.cursor = (previous_line_start + column).min(previous_line_end);
    }

    pub fn move_down(&mut self) {
        let (_, column) = self.cursor_position();
        let current_line_end = self.characters[self.cursor..]
            .iter()
            .position(|character| *character == '\n')
            .map(|offset| self.cursor + offset);
        let Some(current_line_end) = current_line_end else {
            return;
        };
        let next_line_start = current_line_end + 1;
        let next_line_end = self.characters[next_line_start..]
            .iter()
            .position(|character| *character == '\n')
            .map_or(self.characters.len(), |offset| next_line_start + offset);
        self.cursor = (next_line_start + column).min(next_line_end);
    }
}

pub fn load_file(path: &Path) -> io::Result<TextBuffer> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(TextBuffer::new(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(TextBuffer::new(String::new())),
        Err(error) => Err(error),
    }
}

pub fn save_file(path: &Path, buffer: &TextBuffer) -> io::Result<()> {
    fs::write(path, buffer.text())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };

    static NEXT_TEMP_FILE: AtomicU64 = AtomicU64::new(0);

    fn temp_file_path() -> PathBuf {
        let unique = NEXT_TEMP_FILE.fetch_add(1, Ordering::Relaxed);
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after Unix epoch")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "rim-test-{}-{timestamp}-{unique}.txt",
            std::process::id()
        ))
    }

    #[test]
    fn edits_text_and_moves_cursor_across_lines() {
        let mut buffer = TextBuffer::new("one\nthree".to_owned());
        buffer.move_up();
        assert_eq!(buffer.cursor_position(), (0, 3));
        buffer.move_down();
        assert_eq!(buffer.cursor_position(), (1, 3));
        buffer.move_home();
        buffer.insert('t');
        buffer.insert('w');
        buffer.insert('o');
        assert_eq!(buffer.text(), "one\ntwothree");

        buffer.move_home();
        buffer.move_right();
        assert!(buffer.backspace());
        assert_eq!(buffer.text(), "one\nwothree");
        assert!(buffer.delete());
        assert_eq!(buffer.text(), "one\nothree");
    }

    #[test]
    fn loads_existing_file_and_saves_edits() {
        let path = temp_file_path();
        fs::write(&path, "original").expect("write fixture");

        let mut buffer = load_file(&path).expect("load existing file");
        buffer.insert('!');
        save_file(&path, &buffer).expect("save edited file");

        assert_eq!(
            fs::read_to_string(&path).expect("read saved file"),
            "original!"
        );
        fs::remove_file(path).expect("remove fixture");
    }

    #[test]
    fn missing_file_starts_as_an_empty_buffer() {
        let path = temp_file_path();

        assert_eq!(load_file(&path).expect("load new file").text(), "");

        let mut buffer = TextBuffer::new(String::new());
        buffer.insert('n');
        save_file(&path, &buffer).expect("save new file");
        assert_eq!(fs::read_to_string(&path).expect("read saved file"), "n");
        fs::remove_file(path).expect("remove fixture");
    }

    #[test]
    fn save_errors_are_returned_for_missing_parent_directories() {
        let path = temp_file_path().join("new-file.txt");
        let buffer = TextBuffer::new("content".to_owned());

        assert!(save_file(&path, &buffer).is_err());
    }

    #[test]
    fn built_in_themes_cycle_through_distinct_palettes() {
        assert_ne!(built_in_theme(0), built_in_theme(1));
        assert_ne!(built_in_theme(1), built_in_theme(2));
        assert_eq!(built_in_theme(0), built_in_theme(BUILT_IN_THEME_COUNT));
    }

    #[test]
    fn loads_custom_theme_with_named_and_rgb_colors() {
        let path = temp_file_path();
        fs::write(
            &path,
            "name=Ocean\nforeground=#a0b1c2\nbackground=DarkBlue\nstatus_foreground=White\nstatus_background=DarkCyan\n",
        )
        .expect("write theme fixture");

        let theme = load_theme(&path).expect("load custom theme");

        assert_eq!(theme.name, "Ocean");
        assert_eq!(
            theme.foreground,
            Color::Rgb {
                r: 0xa0,
                g: 0xb1,
                b: 0xc2
            }
        );
        assert_eq!(theme.background, Color::DarkBlue);
        fs::remove_file(path).expect("remove theme fixture");
    }

    #[test]
    fn invalid_theme_files_return_actionable_errors() {
        let path = temp_file_path();
        fs::write(&path, "name=Broken\nforeground=#ééé\n").expect("write invalid theme fixture");

        let error = load_theme(&path).expect_err("invalid color should fail");

        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("invalid color '#ééé'"));
        fs::remove_file(path).expect("remove theme fixture");
    }

    #[test]
    fn missing_custom_theme_returns_a_file_error() {
        let error = load_theme(&temp_file_path()).expect_err("missing theme should fail");

        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
