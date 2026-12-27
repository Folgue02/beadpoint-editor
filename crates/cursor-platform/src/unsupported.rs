use crate::{AtLogin, Error, Result};
use cursor_core::Package;
use std::path::PathBuf;

/// For systems without a backend: editing works, applying doesn't.
pub struct Desktop;

impl Desktop {
    pub fn new(_data_dir: PathBuf) -> Self {
        Self
    }
    pub fn pretend(data_dir: PathBuf, _name: &str) -> Self {
        Self::new(data_dir)
    }
    pub fn pointer_size(&self) -> Option<u32> {
        None
    }
    pub fn set_pointer_size(&self, _size: u32) -> Result<()> {
        Err(Error::Other(
            "Changing the pointer size isn't supported on this system yet".into(),
        ))
    }
    pub fn pixel_size(&self) -> Option<u32> {
        None
    }
    /// Does nothing: there is no pointer size here.
    pub fn set_pixel_size(&self, _pixels: u32) -> Result<()> {
        Ok(())
    }
    pub fn at_login(&self) -> AtLogin {
        AtLogin::NotNeeded
    }
    /// Does nothing: it isn't needed here.
    pub fn set_at_login(&self, _on: bool) -> Result<()> {
        Ok(())
    }
    /// Does nothing: other programs don't change the cursors here.
    pub fn set_now(&self) -> Result<()> {
        Ok(())
    }
    pub fn can_restore(&self) -> bool {
        false
    }
    pub fn is_applied(&self) -> bool {
        false
    }
    pub fn originals(&self) -> Result<Package> {
        self.current()
    }
    pub fn apply(&self, _package: &Package) -> Result<()> {
        Err(Error::Other(
            "Applying cursors isn't supported on this system yet".into(),
        ))
    }
    pub fn restore(&self) -> Result<()> {
        self.apply(&Package::default())
    }
    pub fn note(&self) -> Option<String> {
        None
    }
    pub fn current(&self) -> Result<Package> {
        Err(Error::Other(
            "Reading cursors isn't supported on this system yet".into(),
        ))
    }
}
