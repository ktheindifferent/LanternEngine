use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;

pub struct Log {
    file: Option<File>,
}

impl Log {
    pub fn new(path: Option<&str>) -> Self {
        let file = path.and_then(|path| {
            if let Some(parent) = Path::new(path).parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            OpenOptions::new().create(true).append(true).open(path).ok()
        });
        Self { file }
    }

    pub fn info(&mut self, message: &str) {
        if let Some(file) = &mut self.file {
            let _ = writeln!(file, "INFO {message}");
        }
    }

    pub fn warn(&mut self, message: &str) {
        if let Some(file) = &mut self.file {
            let _ = writeln!(file, "WARN {message}");
        }
    }
}
