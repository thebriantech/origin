use std::{fs::File, io, path::Path};

/// Keep this field after the connection it protects so the connection closes first.
pub(crate) struct ExclusiveLock(File);

impl ExclusiveLock {
    pub(crate) fn acquire(path: impl AsRef<Path>) -> io::Result<Self> {
        let file = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        file.try_lock()?;
        Ok(Self(file))
    }
}

impl Drop for ExclusiveLock {
    fn drop(&mut self) {
        // A concurrent fork can retain a duplicate descriptor until exec on Unix.
        // Closing our descriptor alone need not release the lock immediately.
        let _ = self.0.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releases_lock_even_with_an_outstanding_descriptor() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.lock");
        let owner = ExclusiveLock::acquire(&path)?;
        #[cfg(unix)]
        let inherited = owner.0.try_clone()?;
        assert!(ExclusiveLock::acquire(&path).is_err());
        drop(owner);
        let next = ExclusiveLock::acquire(&path)?;
        #[cfg(unix)]
        drop(inherited);
        assert!(ExclusiveLock::acquire(&path).is_err());
        drop(next);
        ExclusiveLock::acquire(&path)?;
        Ok(())
    }
}
