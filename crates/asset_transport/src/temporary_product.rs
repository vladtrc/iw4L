use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

/// Owns the staging path only after exclusive creation succeeds.
pub(crate) struct TemporaryProduct(Option<PathBuf>);

impl TemporaryProduct {
    pub(crate) fn create(path: PathBuf) -> io::Result<(Self, File)> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)?;
        Ok((Self(Some(path)), file))
    }

    pub(crate) fn path(&self) -> &Path {
        self.0.as_deref().expect("unpublished temporary product")
    }

    pub(crate) fn replace(&mut self, destination: &Path) -> io::Result<()> {
        fs::rename(self.path(), destination)?;
        self.0 = None;
        Ok(())
    }

    pub(crate) fn publish_exclusive(&mut self, destination: &Path) -> io::Result<()> {
        fs::hard_link(self.path(), destination)?;
        fs::remove_file(self.path())?;
        self.0 = None;
        Ok(())
    }
}

impl Drop for TemporaryProduct {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = fs::remove_file(path);
        }
    }
}
