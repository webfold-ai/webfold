//! Put the install directory on `PATH` for new shells.
//!
//! A managed block is added to `~/.profile` and `~/.bashrc` (whichever exist; `~/.profile` is created
//! when neither does). The block is replaced in place on every run, so it is idempotent, and the file
//! is backed up before any change.

use crate::register::write_with_backup;
use crate::{Error, Result};
use std::fs;
use std::path::{Path, PathBuf};

/// First line of the managed block.
pub const START: &str = "# >>> webfold-wizard >>>";
/// Last line of the managed block.
pub const END: &str = "# <<< webfold-wizard <<<";

/// The managed block for `bin_dir`.
#[must_use]
pub fn block(bin_dir: &Path) -> String {
    let d = bin_dir.display();
    format!(
        "{START}\ncase \":$PATH:\" in *\":{d}:\"*) ;; *) export PATH=\"{d}:$PATH\" ;; esac\n{END}\n"
    )
}

/// `text` with the managed block for `bin_dir` present exactly once.
#[must_use]
pub fn apply_block(text: &str, bin_dir: &Path) -> String {
    let new = block(bin_dir);
    if let (Some(s), Some(e)) = (text.find(START), text.find(END)) {
        if s < e {
            let end = e + END.len();
            let end = if text[end..].starts_with('\n') {
                end + 1
            } else {
                end
            };
            return format!("{}{}{}", &text[..s], new, &text[end..]);
        }
    }
    let mut out = text.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(&new);
    out
}

/// Whether `bin_dir` is one of the entries of a `PATH` value.
#[must_use]
pub fn on_path(bin_dir: &Path, path_env: &str) -> bool {
    path_env.split(':').any(|p| Path::new(p) == bin_dir)
}

/// The rc files this run manages.
#[must_use]
pub fn rc_files(home: &Path) -> Vec<PathBuf> {
    let existing: Vec<PathBuf> = [".profile", ".bashrc"]
        .iter()
        .map(|n| home.join(n))
        .filter(|p| p.exists())
        .collect();
    if existing.is_empty() {
        vec![home.join(".profile")]
    } else {
        existing
    }
}

/// Ensure the block is in each rc file. Returns one action per file that changed.
pub fn ensure(home: &Path, bin_dir: &Path, dry_run: bool) -> Result<Vec<String>> {
    let mut actions = Vec::new();
    for rc in rc_files(home) {
        let old = match fs::read_to_string(&rc) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(Error::io(format!("read {}", rc.display()), &e)),
        };
        let new = apply_block(&old, bin_dir);
        if new != old {
            if !dry_run {
                write_with_backup(&rc, &new)?;
            }
            actions.push(format!(
                "{} PATH block in {}",
                if dry_run { "would add" } else { "set" },
                rc.display()
            ));
        }
    }
    Ok(actions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn apply_is_idempotent_and_keeps_surrounding_text(pre in "[a-z \n]{0,40}", post in "[a-z \n]{0,40}") {
            let d = Path::new("/home/u/.local/bin");
            let once = apply_block(&format!("{pre}{START}\nold\n{END}\n{post}"), d);
            prop_assert_eq!(apply_block(&once, d), once.clone());
            prop_assert!(once.starts_with(pre.as_str()));
            prop_assert!(once.ends_with(post.as_str()));
            prop_assert_eq!(once.matches(START).count(), 1);
        }

        #[test]
        fn append_adds_exactly_one_block(text in "[a-z \n]{0,60}") {
            let d = Path::new("/x/bin");
            let out = apply_block(&text, d);
            prop_assert_eq!(out.matches(START).count(), 1);
            prop_assert!(out.starts_with(text.as_str()));
            prop_assert_eq!(apply_block(&out, d), out);
        }
    }

    #[test]
    fn on_path_is_exact_entry_match() {
        let d = Path::new("/home/u/.local/bin");
        assert!(on_path(d, "/usr/bin:/home/u/.local/bin"));
        assert!(!on_path(d, "/usr/bin:/home/u/.local/bin2"));
    }
}
