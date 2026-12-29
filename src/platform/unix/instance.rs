//! One apex at a time: the first stays, and each one after it only has that
//! one show or hide its window, and ends.

use std::error::Error;
use std::fs::File;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Being the one that stays, for as long as this is held.
pub struct Instance {
    /// What each of the others connects to.
    pub listener: UnixListener,
    socket: PathBuf,
    _lock: File,
}

impl Instance {
    /// Be the first, by a lock in `dir`. When there is one already this has it
    /// show or hide its window, unless `quiet`, and is `None`.
    pub fn first(dir: &Path, quiet: bool) -> Result<Option<Self>, Box<dyn Error>> {
        let socket = dir.join("apex.sock");
        let lock = File::create(dir.join("apex.lock"))?;
        // One that only just started may not be listening yet, and one that is
        // ending may still have the lock.
        for tries in 0..200 {
            if lock.try_lock().is_ok() {
                let _ = std::fs::remove_file(&socket);
                return Ok(Some(Self {
                    listener: UnixListener::bind(&socket)?,
                    socket,
                    _lock: lock,
                }));
            }
            let stays = if quiet {
                tries == 50
            } else {
                UnixStream::connect(&socket).is_ok()
            };
            if stays {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err("the apex that is running does not answer".into())
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.socket);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_stays_and_hears_of_the_others() {
        // The path of a socket can only be so long.
        let dir = std::env::temp_dir().join(format!("apex-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = Instance::first(&dir, false).unwrap().unwrap();
        first.listener.set_nonblocking(true).unwrap();
        assert!(Instance::first(&dir, true).unwrap().is_none());
        assert!(first.listener.accept().is_err());
        assert!(Instance::first(&dir, false).unwrap().is_none());
        assert!(first.listener.accept().is_ok());
        drop(first);
        for quiet in [false, true] {
            let ending = File::create(dir.join("apex.lock")).unwrap();
            ending.lock().unwrap();
            let end = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(50));
                drop(ending);
            });
            assert!(Instance::first(&dir, quiet).unwrap().is_some());
            end.join().unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
