//! Reading the lines EVE adds to a log file, in UTF-16LE, as they come.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// One log file read up to `offset`.
#[derive(Debug)]
pub struct LogTail {
    path: PathBuf,
    offset: u64,
    /// Bytes after the last complete line, kept for the next read.
    pending: Vec<u8>,
}

impl LogTail {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            offset: 0,
            pending: Vec::new(),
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
