//! The bare `glint theme` (CLI-007): choose an installed theme with the
//! keyboard. The choice goes the same way as `glint theme use`; leaving with
//! Esc changes nothing. Terminals only: the caller refuses pipes and `--json`.
//!
//! With `--lines`, or on a terminal that cannot move its cursor, the themes
//! are printed once with numbers and the answer is a line, which a screen
//! reader can follow. No state is shown by colour in either mode.

use std::io;

use console::{Key, Term};
use glint_installer::{DEFAULT_ALIAS, DEFAULT_THEME_ID};
use glint_ipc::ThemeListReply;
use serde_json::json;

use super::theme;
use crate::error::CliError;
use crate::output::Success;

/// One theme to choose.
#[derive(Debug, PartialEq, Eq)]
struct Entry {
    /// What `glint theme use` takes.
    query: String,
    text: String,
}

/// The themes and the one the keyboard is on.
#[derive(Debug)]
struct Menu {
    entries: Vec<Entry>,
    at: usize,
}

/// What a key did.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Stay,
    Choose,
    Leave,
}

/// `glint theme`.
pub fn choose(lines: bool) -> Result<Success, CliError> {
    let (themes, _) = theme::installed()?;
    let menu = Menu::new(&themes);
    let term = Term::stdout();
    let plain = lines || std::env::var_os("TERM").is_some_and(|name| name == "dumb");
    let chosen = if plain {
        by_line(&menu, &term)
    } else {
        by_key(menu, &term)
    }
    .map_err(|error| super::io_error(&error, "use the terminal"))?;
    match chosen {
        Some(query) => theme::use_theme(&query),
        None => Ok(Success {
            data: json!({ "chosen": null }),
            text: "Nothing was changed.".to_owned(),
        }),
    }
}

impl Menu {
    fn new(themes: &ThemeListReply) -> Self {
        let active = themes.active.as_ref().map(|active| active.digest.as_str());
        let mut at = 0;
        let mut entries: Vec<Entry> = themes
            .packages
            .iter()
            .enumerate()
            .map(|(index, package)| {
                let mut text = format!("{} {}", package.id, package.version);
                if active == Some(package.digest.as_str()) {
                    at = index;
                    text.push_str(", active");
                }
                Entry {
                    query: package.digest.clone(),
                    text,
                }
            })
            .collect();
        // It comes with Glint, so it can always be chosen.
        if !themes.packages.iter().any(|package| package.bundled) {
            entries.push(Entry {
                query: DEFAULT_ALIAS.to_owned(),
                text: format!("{DEFAULT_THEME_ID}, comes with Glint"),
            });
        }
        Self { entries, at }
    }

    fn press(&mut self, key: &Key) -> Step {
        let last = self.entries.len() - 1;
        match key {
            Key::ArrowUp | Key::Char('k') => self.at = self.at.saturating_sub(1),
            Key::ArrowDown | Key::Char('j') => self.at = last.min(self.at + 1),
            Key::Home => self.at = 0,
            Key::End => self.at = last,
            Key::Enter => return Step::Choose,
            Key::Escape | Key::Char('q') => return Step::Leave,
            _ => {}
        }
        Step::Stay
    }

    /// The lines to show in `rows` rows of `columns`: a part of a long list,
    /// always with the current entry.
    fn view(&self, rows: usize, columns: usize) -> Vec<String> {
        let rows = rows.max(1);
        let first = (self.at + 1).saturating_sub(rows);
        self.entries
            .iter()
            .enumerate()
            .skip(first)
            .take(rows)
            .map(|(index, entry)| {
                let mark = if index == self.at { ">" } else { " " };
                // A wrapped line would be two to clear.
                format!("{mark} {}", entry.text)
                    .chars()
                    .take(columns.saturating_sub(1).max(1))
                    .collect()
            })
            .collect()
    }
}

fn by_key(mut menu: Menu, term: &Term) -> io::Result<Option<String>> {
    // `read_key` would return at once, forever.
    if !term.is_term() {
        return Err(io::Error::other("it is not one that can be read by key"));
    }
    term.write_line("Choose a theme. Up and Down move, Enter uses it, Esc changes nothing.")?;
    loop {
        let (rows, columns) = term.size();
        // One row stays free for the cursor.
        let view = menu.view(usize::from(rows).saturating_sub(2), usize::from(columns));
        for line in &view {
            term.write_line(line)?;
        }
        match menu.press(&term.read_key()?) {
            Step::Stay => term.clear_last_lines(view.len())?,
            Step::Choose => return Ok(Some(menu.entries.swap_remove(menu.at).query)),
            Step::Leave => return Ok(None),
        }
    }
}

fn by_line(menu: &Menu, term: &Term) -> io::Result<Option<String>> {
    for (index, entry) in menu.entries.iter().enumerate() {
        term.write_line(&format!("{}. {}", index + 1, entry.text))?;
    }
    loop {
        term.write_line(
            "Type a number and press Enter to use that theme. Press Enter alone to change nothing.",
        )?;
        let mut answer = String::new();
        io::stdin().read_line(&mut answer)?;
        match answered(&answer, menu.entries.len()) {
            Ok(None) => return Ok(None),
            Ok(Some(index)) => return Ok(Some(menu.entries[index].query.clone())),
            Err(()) => term.write_line(&format!("There is no theme {}.", answer.trim()))?,
        }
    }
}

/// The index an answer names; `None` for leaving, as an empty line, the end of
/// the input or an Esc does.
fn answered(answer: &str, count: usize) -> Result<Option<usize>, ()> {
    let answer = answer.trim();
    if answer.is_empty() || answer.contains('\u{1b}') {
        return Ok(None);
    }
    match answer.parse::<usize>() {
        Ok(number) if (1..=count).contains(&number) => Ok(Some(number - 1)),
        _ => Err(()),
    }
}

#[cfg(test)]
mod tests {
    use console::Key;
    use glint_ipc::{ActiveInfo, PackageInfo, ThemeListReply};

    use super::{Menu, Step, answered};

    fn package(id: &str, bundled: bool) -> PackageInfo {
        PackageInfo::new(
            id,
            "1.0.0",
            format!("digest-{id}"),
            "local",
            "k",
            "l",
            1,
            1,
            bundled,
        )
    }

    fn menu() -> Menu {
        let packages = ["a", "b", "c"].map(|id| package(id, false)).to_vec();
        Menu::new(&ThemeListReply::new(
            packages,
            Some(ActiveInfo::new("default", "digest-b", 1)),
        ))
    }

    #[test]
    fn starts_on_the_active_theme_and_names_it() {
        let menu = menu();
        assert_eq!(
            menu.view(10, 80),
            [
                "  a 1.0.0",
                "> b 1.0.0, active",
                "  c 1.0.0",
                "  official.default, comes with Glint",
            ]
        );
        let with_default = ThemeListReply::new(vec![package("official.default", true)], None);
        assert_eq!(Menu::new(&with_default).entries.len(), 1);
    }

    #[test]
    fn keys_move_choose_and_leave() {
        let mut menu = menu();
        for (key, at) in [
            (Key::ArrowDown, 2),
            (Key::End, 3),
            (Key::ArrowDown, 3),
            (Key::Home, 0),
            (Key::ArrowUp, 0),
            (Key::Char('x'), 0),
        ] {
            assert_eq!(menu.press(&key), Step::Stay);
            assert_eq!(menu.at, at, "{key:?}");
        }
        assert_eq!(menu.press(&Key::Enter), Step::Choose);
        assert_eq!(menu.press(&Key::Escape), Step::Leave);
    }

    #[test]
    fn a_small_terminal_shows_the_part_with_the_current_theme() {
        let mut menu = menu();
        menu.press(&Key::End);
        assert_eq!(menu.view(2, 8), ["  c 1.0", "> offic"]);
        menu.press(&Key::Home);
        assert_eq!(menu.view(0, 80), ["> a 1.0.0"]);
    }

    #[test]
    fn an_answer_is_a_number_or_nothing() {
        assert_eq!(answered("2\n", 3), Ok(Some(1)));
        for leave in ["", "\n", "\u{1b}\n"] {
            assert_eq!(answered(leave, 3), Ok(None));
        }
        for wrong in ["0", "4", "two"] {
            assert_eq!(answered(wrong, 3), Err(()));
        }
    }
}
