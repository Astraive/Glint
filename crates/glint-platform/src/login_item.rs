//! Starting Glint when the user signs in (COR-008): one entry of the user's
//! own session, without a service, a system-wide file or elevation.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::error::{CapabilityError, CapabilityErrorCode};

/// The entry that makes the desktop start a program when the user signs in.
pub trait LoginItem {
    /// Where the entry is, for messages.
    fn place(&self) -> String;

    /// Makes the entry start `program`. `Ok(false)` when nothing had to change,
    /// also because the user switched the entry off in the desktop's settings.
    ///
    /// # Errors
    ///
    /// The system refused, or the path cannot be written in such an entry.
    fn register(&self, program: &Path) -> Result<bool, CapabilityError>;

    /// Removes the entry. `Ok(false)` when there was none.
    ///
    /// # Errors
    ///
    /// The system refused.
    fn remove(&self) -> Result<bool, CapabilityError>;
}

/// A login item that is a file of the user, as on Linux and macOS.
#[derive(Debug)]
pub struct LoginFile {
    /// The file.
    pub path: PathBuf,
    /// Its content for a program.
    pub content: fn(&str) -> String,
    /// Whether the user switched off the entry with this content.
    pub switched_off: fn(&str) -> bool,
}

impl LoginItem for LoginFile {
    fn place(&self) -> String {
        self.path.display().to_string()
    }

    fn register(&self, program: &Path) -> Result<bool, CapabilityError> {
        let content = (self.content)(program_text(program)?);
        match fs::read_to_string(&self.path) {
            Ok(present) if present == content || (self.switched_off)(&present) => return Ok(false),
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(self.error("read", &error));
            }
            _ => {}
        }
        self.replace(&content)
            .map_err(|error| self.error("write", &error))?;
        Ok(true)
    }

    fn remove(&self) -> Result<bool, CapabilityError> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(self.error("remove", &error)),
        }
    }
}

impl LoginFile {
    /// In one step: a sign-in never sees half an entry.
    fn replace(&self, content: &str) -> io::Result<()> {
        let directory = self
            .path
            .parent()
            .ok_or_else(|| io::Error::other("no parent directory"))?;
        fs::create_dir_all(directory)?;
        // Neither desktop reads a file with this ending.
        let new = self.path.with_extension("glint-new");
        let mut file = fs::File::create(&new)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        fs::rename(&new, &self.path)
    }

    fn error(&self, action: &str, error: &io::Error) -> CapabilityError {
        login_item_error(
            error.kind() == io::ErrorKind::PermissionDenied,
            format!("could not {action} {}: {error}", self.path.display()),
        )
    }
}

/// The path as the text of an entry.
///
/// # Errors
///
/// It is relative, or holds a line break or something that is no Unicode text.
pub fn program_text(program: &Path) -> Result<&str, CapabilityError> {
    program
        .to_str()
        .filter(|text| program.is_absolute() && !text.chars().any(char::is_control))
        .ok_or_else(|| {
            login_item_error(
                false,
                format!(
                    "{} cannot be started at sign-in: its path has to be absolute, plain text",
                    program.display()
                ),
            )
        })
}

/// The error of a login item: a refusal, or any other failure.
pub fn login_item_error(refused: bool, message: impl Into<String>) -> CapabilityError {
    let code = if refused {
        CapabilityErrorCode::PermissionDenied
    } else {
        CapabilityErrorCode::AdapterFailure
    };
    CapabilityError::new(code, None, message)
}
