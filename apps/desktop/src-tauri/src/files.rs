//! Files the user handed to the manager: dropped on the window, opened with
//! it, or chosen in its file dialog (MGR-002), and what they picked on the
//! Discover page (MGR-005).
//!
//! The page never names a path. It gets an [`Offer`] (a number and a file
//! name), and the commands take the number, so a page can only ask for what
//! the user handed over.

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;

use serde::Serialize;
use tempfile::TempDir;

use crate::bridge::Problem;
use crate::sources::Download;

/// The code for an offer that is gone.
pub const OFFER_GONE: &str = "GLINT_DESKTOP_OFFER_GONE";

/// Offers kept at once; the oldest goes first.
const MAX_OFFERS: usize = 32;

/// What the page learns about a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Offer {
    /// Names the file in `theme_review` and `theme_import`.
    pub id: u32,
    /// The file name, without its directory.
    pub name: String,
    /// It was downloaded from the registry that comes with Glint.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub official: bool,
}

/// What happens to files over the window, for the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum FileEvent {
    /// Files are being dragged over the window.
    Over,
    /// They left again.
    Left,
    /// Files were dropped on the window or opened with it.
    Offered {
        /// One offer per file.
        files: Vec<Offer>,
    },
}

#[derive(Debug)]
struct Offered {
    id: u32,
    path: PathBuf,
    /// Where a downloaded file came from.
    download: Option<Download>,
    /// Holds a file that the manager wrote itself; removed with it.
    _copy: Option<TempDir>,
}

/// The files on offer.
#[derive(Debug, Default)]
pub struct Offers {
    next: u32,
    files: VecDeque<Offered>,
}

impl Offers {
    /// Offer files that are on disk.
    pub fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>) -> Vec<Offer> {
        paths
            .into_iter()
            .map(|path| self.push(path, None, None))
            .collect()
    }

    /// Offer a file by its content, for the page's own file dialog, which
    /// gives no path.
    ///
    /// # Errors
    ///
    /// A failure of the category `failure` when the copy cannot be written.
    pub fn add_content(&mut self, name: &str, content: &[u8]) -> Result<Offer, Problem> {
        let copy = private_folder()?;
        let path = copy.path().join(plain_name(name));
        fs::write(&path, content).map_err(|error| copy_failed(&error))?;
        Ok(self.push(path, None, Some(copy)))
    }

    /// Offer a file that was downloaded into `folder`.
    pub fn add_download(&mut self, file: Download, folder: TempDir) -> Offer {
        self.push(file.path.clone(), Some(file), Some(folder))
    }

    /// The path behind an offer, and where it came from if it was downloaded.
    ///
    /// # Errors
    ///
    /// [`OFFER_GONE`].
    pub fn file(&self, id: u32) -> Result<(PathBuf, Option<Download>), Problem> {
        self.files
            .iter()
            .find(|file| file.id == id)
            .map(|file| (file.path.clone(), file.download.clone()))
            .ok_or_else(|| Problem {
                category: "unavailable",
                ..Problem::own(
                    OFFER_GONE,
                    "the file is not on offer any more; choose it again",
                )
            })
    }

    /// Forget an offer, once its package is installed or not wanted.
    pub fn remove(&mut self, id: u32) {
        self.files.retain(|file| file.id != id);
    }

    /// Forget every offer, with the copies.
    pub fn clear(&mut self) {
        self.files.clear();
    }

    fn push(&mut self, path: PathBuf, download: Option<Download>, copy: Option<TempDir>) -> Offer {
        let id = self.next;
        self.next = self.next.wrapping_add(1);
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        let official = download.as_ref().is_some_and(|file| file.official);
        self.files.push_back(Offered {
            id,
            path,
            download,
            _copy: copy,
        });
        if self.files.len() > MAX_OFFERS {
            self.files.pop_front();
        }
        Offer { id, name, official }
    }
}

/// A private folder for one file, removed on drop.
pub(crate) fn private_folder() -> Result<TempDir, Problem> {
    tempfile::Builder::new()
        .prefix("glint-manager-")
        .tempdir()
        .map_err(|error| copy_failed(&error))
}

fn copy_failed(error: &std::io::Error) -> Problem {
    Problem::bridge_failed(format!("the chosen file could not be copied: {error}"))
}

/// A name from the page as a plain file name, as close to the user's as it
/// can be: never a path, a hidden file or a device name.
fn plain_name(name: &str) -> String {
    let plain = name
        .strip_suffix(".glint")
        .unwrap_or(name)
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | ' ' | '.' | '-' | '_' | '(' | ')' => c,
            _ => '-',
        })
        .take(80)
        .collect::<String>();
    let stem = plain.trim_matches([' ', '.']);
    let first = stem.split('.').next().unwrap_or(stem).trim_end();
    if stem.is_empty() {
        "theme.glint".to_owned()
    } else if is_device_name(first) {
        format!("theme-{stem}.glint")
    } else {
        format!("{stem}.glint")
    }
}

/// Windows opens a device for these names, whatever their extension.
fn is_device_name(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    matches!(name.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|device| {
            name.strip_prefix(device)
                .is_some_and(|number| number.len() == 1 && number != "0")
        })
}

#[cfg(test)]
mod tests {
    use super::{MAX_OFFERS, OFFER_GONE, Offers};

    #[test]
    fn an_offer_names_the_file_and_never_its_directory() {
        let mut offers = Offers::default();
        let offered = offers.add([
            "/home/someone/themes/midnight.glint".into(),
            "b.glint".into(),
        ]);
        assert_eq!(offered[0].name, "midnight.glint");
        assert_ne!(offered[0].id, offered[1].id);
        assert_eq!(
            offers.file(offered[0].id).unwrap().0,
            std::path::Path::new("/home/someone/themes/midnight.glint")
        );
        offers.remove(offered[0].id);
        assert_eq!(offers.file(offered[0].id).unwrap_err().code, OFFER_GONE);
    }

    #[test]
    fn chosen_content_is_kept_only_while_it_is_on_offer() {
        let mut offers = Offers::default();
        for (name, kept) in [
            ("midnight-1.0.0.glint", "midnight-1.0.0.glint"),
            ("My theme (2).glint", "My theme (2).glint"),
            ("..\\..\\evil", "-..-evil.glint"),
            ("a/b.glint", "a-b.glint"),
            ("CON", "theme-CON.glint"),
            ("com1.x.glint", "theme-com1.x.glint"),
            ("..", "theme.glint"),
            ("", "theme.glint"),
        ] {
            let offer = offers.add_content(name, b"content").unwrap();
            assert_eq!(offer.name, kept);
            let (path, download) = offers.file(offer.id).unwrap();
            assert!(download.is_none());
            assert_eq!(std::fs::read(&path).unwrap(), b"content");
            assert!(path.starts_with(std::env::temp_dir()), "{}", path.display());
            offers.remove(offer.id);
            assert!(!path.exists());
        }
        let offer = offers.add_content("a.glint", b"content").unwrap();
        let (path, _) = offers.file(offer.id).unwrap();
        offers.clear();
        assert!(!path.parent().unwrap().exists());
    }

    #[test]
    fn old_offers_make_room() {
        let mut offers = Offers::default();
        let first = offers.add(["first".into()]).remove(0);
        offers.add((0..MAX_OFFERS).map(|n| format!("{n}").into()));
        assert!(offers.file(first.id).is_err());
    }
}
