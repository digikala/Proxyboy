//! The path field's Tab completion. The app opens the system's file dialog for "Open
//! file" (`Host::pick_file`); a terminal has none, so the side gets a path field instead,
//! completed the way a shell completes: the one name that fits, else what all the names
//! that fit share, else the names themselves for the field to show. The picker popup of
//! the mock screens is WP12's (`ratatui-explorer`).

/// The most entries of one folder looked at: a folder of thousands is no help here.
const MAX_ENTRIES: usize = 2000;

/// `~` and `~/…` in the user's home folder; anything else as typed.
pub fn expand(input: &str) -> String {
    let home = || dirs::home_dir().map(|h| h.to_string_lossy().into_owned());
    if input == "~" {
        return home().unwrap_or_else(|| input.to_string());
    }
    match (input.strip_prefix("~/"), home()) {
        (Some(rest), Some(home)) => format!("{}/{rest}", home.trim_end_matches('/')),
        _ => input.to_string(),
    }
}

/// The input completed from what its folder holds, and the names to show when Tab could
/// not settle on one. One folder listing on a key press; the folder is local.
pub fn complete(input: &str) -> (String, Vec<String>) {
    let (folder, _) = split(input);
    let read = if folder.is_empty() {
        ".".to_string()
    } else {
        expand(folder)
    };
    let entries: Vec<(String, bool)> = match std::fs::read_dir(&read) {
        Ok(entries) => entries
            .flatten()
            .take(MAX_ENTRIES)
            .map(|entry| {
                let is_dir = entry.path().is_dir();
                (entry.file_name().to_string_lossy().into_owned(), is_dir)
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    complete_in(input, &entries)
}

/// The folder part (up to and with the last `/`) and the name being typed.
fn split(input: &str) -> (&str, &str) {
    match input.rfind('/') {
        Some(at) => (&input[..=at], &input[at + 1..]),
        None => ("", input),
    }
}

/// [`complete`] over a folder's entries, `(name, is_folder)`.
pub fn complete_in(input: &str, entries: &[(String, bool)]) -> (String, Vec<String>) {
    let (folder, typed) = split(input);
    // Hidden names only when a dot was typed, as shells do.
    let mut fits: Vec<&(String, bool)> = entries
        .iter()
        .filter(|(name, _)| {
            name.starts_with(typed) && (typed.starts_with('.') || !name.starts_with('.'))
        })
        .collect();
    fits.sort_by(|a, b| a.0.cmp(&b.0));
    match fits.as_slice() {
        [] => (input.to_string(), Vec::new()),
        [(name, is_dir)] => (
            format!("{folder}{name}{}", if *is_dir { "/" } else { "" }),
            Vec::new(),
        ),
        many => {
            let shared = many
                .iter()
                .skip(1)
                .fold(many[0].0.clone(), |shared, (name, _)| {
                    shared
                        .chars()
                        .zip(name.chars())
                        .take_while(|(a, b)| a == b)
                        .map(|(a, _)| a)
                        .collect()
                });
            if shared.len() > typed.len() {
                (format!("{folder}{shared}"), Vec::new())
            } else {
                let names = many
                    .iter()
                    .map(|(name, is_dir)| format!("{name}{}", if *is_dir { "/" } else { "" }))
                    .collect();
                (input.to_string(), names)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries() -> Vec<(String, bool)> {
        [
            ("cart-before.json", false),
            ("cart-after.json", false),
            ("bodies", true),
            (".hidden.json", false),
            ("readme.md", false),
        ]
        .into_iter()
        .map(|(n, d)| (n.to_string(), d))
        .collect()
    }

    #[test]
    fn one_fit_completes_and_a_folder_gets_its_slash() {
        assert_eq!(
            complete_in("/tmp/r", &entries()),
            ("/tmp/readme.md".into(), vec![])
        );
        assert_eq!(complete_in("b", &entries()), ("bodies/".into(), vec![]));
    }

    #[test]
    fn several_fits_complete_what_they_share_then_list_themselves() {
        assert_eq!(
            complete_in("/tmp/c", &entries()),
            ("/tmp/cart-".into(), vec![])
        );
        assert_eq!(
            complete_in("/tmp/cart-", &entries()),
            (
                "/tmp/cart-".into(),
                vec!["cart-after.json".into(), "cart-before.json".into()]
            )
        );
    }

    #[test]
    fn hidden_names_need_a_dot_and_nothing_fitting_changes_nothing() {
        assert_eq!(
            complete_in("/tmp/.h", &entries()),
            ("/tmp/.hidden.json".into(), vec![])
        );
        assert_eq!(
            complete_in("/tmp/zz", &entries()),
            ("/tmp/zz".into(), vec![])
        );
        let (_, all) = complete_in("/tmp/", &entries());
        assert_eq!(all.len(), 4);
    }

    #[test]
    fn the_home_folder_is_expanded() {
        let home = dirs::home_dir().unwrap().to_string_lossy().into_owned();
        assert_eq!(expand("~"), home);
        assert!(expand("~/a.json").ends_with("/a.json"));
        assert!(expand("~/a.json").starts_with(home.trim_end_matches('/')));
        assert_eq!(expand("/tmp/~/a"), "/tmp/~/a");
    }
}
