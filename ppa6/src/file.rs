use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use anyhow::Result;

use crate::Backend;

/// A USB backend for [`Printer`](crate::Printer).
pub struct FileBackend {
        file: File,
}

impl FileBackend {
	/// Get a list of printer devices connected via usb.
	pub fn list() -> Result<Vec<PathBuf>> {
                Ok(vec![])
	}

	/// Open a USB printing device.
	pub fn open(path: &Path) -> Result<Self> {
                let file = OpenOptions::new().read(true).write(true).open(path)?;
                Ok(Self {
                        file
                })
	}
}

impl Backend for FileBackend {
	fn send(&mut self, buf: &[u8], _timeout: Duration) -> anyhow::Result<()> {
                // TODO: timeout
                self.file.write_all(buf)?;
		Ok(())
	}

	fn recv(&mut self, buf: &mut [u8], _timeout: Duration) -> anyhow::Result<usize> {
                // TODO: timeout
                // A single read: device files return short responses,
                // so waiting for a full buffer would block forever.
                let n = self.file.read(buf)?;
		Ok(n)
	}
}

