//! Reading the lines EVE adds to a log file as they come: in UTF-16LE
//! for the chat, in UTF-8 for the game logs.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// One log file read up to `offset`.
#[derive(Debug)]
pub struct LogTail {
    path: PathBuf,
    offset: u64,
    /// Bytes after the last complete line, kept for the next read.
    pending: Vec<u8>,
    utf8: bool,
}

impl LogTail {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            offset: 0,
            pending: Vec::new(),
            utf8: false,
        }
    }

    /// For a game log.
    pub fn utf8(path: PathBuf) -> Self {
        Self {
            utf8: true,
            ..Self::new(path)
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The complete lines added since the last call, without the mark
    /// (U+FEFF) EVE starts each with. Half a line waits for its end.
    pub fn read_new(&mut self) -> std::io::Result<Vec<String>> {
        let mut file = std::fs::File::open(&self.path)?;
        if file.metadata()?.len() <= self.offset {
            return Ok(Vec::new());
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let read = file.read_to_end(&mut self.pending)?;
        self.offset += read as u64;
        Ok(self.take_lines())
    }

    fn take_lines(&mut self) -> Vec<String> {
        if self.utf8 {
            let Some(end) = self.pending.iter().rposition(|&b| b == b'\n') else {
                return Vec::new();
            };
            let lines: Vec<u8> = self.pending.drain(..=end).collect();
            return String::from_utf8_lossy(&lines)
                .lines()
                .map(str::to_string)
                .collect();
        }
        let units: Vec<u16> = self
            .pending
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| u16::from_le_bytes(b))
            .collect();
        let Some(end) = units.iter().rposition(|&u| u == u16::from(b'\n')) else {
            return Vec::new();
        };
        self.pending.drain(..(end + 1) * 2);
        String::from_utf16_lossy(&units[..end])
            .lines()
            .map(|l| l.trim_start_matches('\u{feff}').to_string())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_game_log_is_utf8() {
        let name = format!("dopamisk-log-tail-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let mut file = std::fs::File::create(&path).unwrap();
        let mut log = LogTail::utf8(path.clone());
        let mut add = |bytes: &[u8]| file.write_all(bytes).unwrap();
        add("Ana\r\nBén\r\nhal".as_bytes());
        assert_eq!(log.read_new().unwrap(), ["Ana", "Bén"]);
        assert!(log.read_new().unwrap().is_empty());
        add(b"f\r\n");
        assert_eq!(log.read_new().unwrap(), ["half"]);
        std::fs::remove_file(path).unwrap();
    }
}
