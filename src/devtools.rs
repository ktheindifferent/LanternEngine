use std::collections::VecDeque;
use std::fs::metadata;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::{Color, Frame, TextMetrics, TextStyle, draw_text_wrapped, measure_text_wrapped};

#[derive(Clone, Debug)]
pub struct FileWatcher {
    path: PathBuf,
    last_modified: Option<SystemTime>,
}

impl FileWatcher {
    pub fn new(path: impl Into<PathBuf>) -> Result<Self, String> {
        let path = path.into();
        let last_modified = file_modified(&path)?;
        Ok(Self {
            path,
            last_modified,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn check_changed(&mut self) -> Result<bool, String> {
        let modified = file_modified(&self.path)?;
        let changed = modified != self.last_modified;
        self.last_modified = modified;
        Ok(changed)
    }

    pub fn mark_seen(&mut self) -> Result<(), String> {
        self.last_modified = file_modified(&self.path)?;
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct DeveloperConsole {
    lines: VecDeque<String>,
    capacity: usize,
}

impl DeveloperConsole {
    pub fn new(capacity: usize) -> Self {
        Self {
            lines: VecDeque::with_capacity(capacity),
            capacity: capacity.max(1),
        }
    }

    pub fn push(&mut self, line: impl Into<String>) {
        while self.lines.len() >= self.capacity {
            self.lines.pop_front();
        }
        self.lines.push_back(line.into());
    }

    pub fn clear(&mut self) {
        self.lines.clear();
    }

    pub fn lines(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.lines.iter().map(String::as_str)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DeveloperConsoleConfig {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub max_lines: usize,
    pub background: Color,
    pub text: Color,
    pub style: TextStyle,
}

impl Default for DeveloperConsoleConfig {
    fn default() -> Self {
        Self {
            x: 4,
            y: 4,
            width: 220,
            max_lines: 10,
            background: Color::rgb(8, 12, 16),
            text: Color::rgb(220, 235, 245),
            style: TextStyle::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeveloperConsoleStats {
    pub lines: usize,
    pub height: i32,
}

pub fn draw_developer_console_overlay<S: AsRef<str>>(
    frame: &mut Frame,
    lines: &[S],
    config: DeveloperConsoleConfig,
) -> DeveloperConsoleStats {
    let max_lines = config.max_lines.min(lines.len());
    let selected = &lines[lines.len().saturating_sub(max_lines)..];
    let text_width = (config.width - 4).max(1);
    let mut height = 4;
    for line in selected {
        height += measure_text_wrapped(line.as_ref(), text_width, config.style).height;
    }
    frame.rect(config.x, config.y, config.width, height, config.background);

    let mut y = config.y + 2;
    for line in selected {
        let metrics: TextMetrics = draw_text_wrapped(
            frame,
            config.x + 2,
            y,
            line.as_ref(),
            text_width,
            config.text,
            config.style,
        );
        y += metrics.height;
    }

    DeveloperConsoleStats {
        lines: selected.len(),
        height,
    }
}

fn file_modified(path: &Path) -> Result<Option<SystemTime>, String> {
    match metadata(path) {
        Ok(metadata) => metadata.modified().map(Some).map_err(|err| err.to_string()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{remove_file, write};
    use std::thread::sleep;
    use std::time::Duration;

    use super::{
        DeveloperConsole, DeveloperConsoleConfig, FileWatcher, draw_developer_console_overlay,
    };
    use crate::{Color, Frame};

    #[test]
    fn file_watcher_reports_changes() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-data")
            .join(format!(
                "lantern_watch_{}_{}.txt",
                std::process::id(),
                unique_suffix()
            ));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        write(&path, "a").unwrap();
        let mut watcher = FileWatcher::new(&path).unwrap();
        assert!(!watcher.check_changed().unwrap());

        sleep(Duration::from_millis(20));
        write(&path, "b").unwrap();
        assert!(watcher.check_changed().unwrap());
        assert!(!watcher.check_changed().unwrap());
        remove_file(path).unwrap();
    }

    #[test]
    fn developer_console_caps_lines() {
        let mut console = DeveloperConsole::new(2);
        console.push("one");
        console.push("two");
        console.push("three");
        let lines: Vec<_> = console.lines().collect();

        assert_eq!(lines, vec!["two", "three"]);
    }

    #[test]
    fn developer_console_draws_overlay() {
        let mut frame = Frame::new(120, 80);
        let lines = ["fps 60", "picked crate"];

        let stats = draw_developer_console_overlay(
            &mut frame,
            &lines,
            DeveloperConsoleConfig {
                width: 100,
                text: Color::WHITE,
                ..DeveloperConsoleConfig::default()
            },
        );

        assert_eq!(stats.lines, 2);
        assert!(stats.height > 0);
        assert!(frame.pixels().iter().any(|pixel| *pixel != 0));
    }

    fn unique_suffix() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    }
}
