//! A folder of a test's own, for the files it needs.

use std::ops::Deref;
use std::path::{Path, PathBuf};

/// Made empty in the temp folder, and removed with all that's in it when
/// it's dropped: also when the test fails.
pub struct TestDir(PathBuf);

impl TestDir {
    pub fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("dopamisk-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        TestDir(dir)
    }
}

impl Deref for TestDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TestDir {
    fn as_ref(&self) -> &Path {
        self
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn it_goes_when_a_test_fails() {
    let dir = TestDir::new();
    let path = dir.to_path_buf();
    std::fs::create_dir(path.join("sub")).unwrap();
    std::fs::write(path.join("sub/file"), "x").unwrap();
    let failed = std::panic::catch_unwind(move || {
        let _dir = dir;
        // Not `panic!`, which would print as if this test had failed.
        std::panic::resume_unwind(Box::new(()));
    });
    assert!(failed.is_err() && !path.exists());
}
