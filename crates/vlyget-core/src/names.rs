//! Which ids, commands, file paths and other text can be in a package.

use std::collections::HashSet;

/// Of a path inside a package, in characters. With VlyGet's own folder it stays under Windows' 260.
pub const LONGEST_PATH: usize = 150;
/// Where a package keeps what VlyGet itself shows, such as its icon.
pub const OWN_FOLDER: &str = ".vlyget";

type Check = Result<(), String>;

fn check(is_fine: bool, problem: impl FnOnce() -> String) -> Check {
    if is_fine { Ok(()) } else { Err(problem()) }
}

/// Names that open a device, with any extension.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let is_numbered = |stem: &str| {
        let number = stem.strip_prefix("COM").or(stem.strip_prefix("LPT"));
        number.is_some_and(|number| {
            let mut digits = number.chars();
            matches!((digits.next(), digits.next()), (Some('0'..='9' | '¹' | '²' | '³'), None))
        })
    };
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "CLOCK$"].contains(&&*stem) || is_numbered(&stem)
}

fn is_lower_name(name: &str, longest: usize) -> bool {
    let is_fine = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    (1..=longest).contains(&name.len())
        && name.chars().all(is_fine)
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !is_device(name)
}

pub fn check_id(id: &str) -> Check {
    check(is_lower_name(id, 40), || {
        format!("{id:?} isn't an ID. Those have up to 40 lowercase letters, digits and hyphens")
    })
}

pub fn check_command(name: &str) -> Check {
    check(is_lower_name(name, 32), || {
        format!("{name:?} isn't a command name. Those have up to 32 lowercase letters, digits and hyphens")
    })
}

/// Text that's shown. Nothing that could hide or reorder other text.
pub fn check_text(what: &str, text: &str, longest: usize) -> Check {
    let is_hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    check(!text.trim().is_empty() && text.trim() == text, || format!("the {what} is empty or has spaces around it"))?;
    check(text.chars().count() <= longest, || format!("the {what} is longer than {longest} characters"))?;
    check(!text.chars().any(is_hidden), || format!("the {what} has hidden characters in it"))
}

/// One part of a path, or the name of a shortcut.
pub fn check_part(part: &str) -> Check {
    let is_bad = |c: char| c.is_control() || "<>:\"/\\|?*".contains(c);
    let is_fine = !part.is_empty()
        && !part.chars().any(is_bad)
        && !part.starts_with(' ')
        && !part.ends_with(['.', ' ']) // Windows drops these, so it would be another file
        && !is_device(part);
    check(is_fine, || format!("{part:?} can't be the name of a file or folder"))
}

/// A path inside a package, with `/` between its parts.
pub fn check_path(path: &str) -> Check {
    check(path.encode_utf16().count() <= LONGEST_PATH, || {
        format!("{path:?} is longer than {LONGEST_PATH} characters")
    })?;
    path.split('/').try_for_each(check_part).map_err(|_| format!("{path:?} isn't a safe path"))
}

/// How Windows sees a name, which doesn't care about capitals.
pub fn fold(name: &str) -> String {
    name.chars().flat_map(char::to_uppercase).flat_map(char::to_lowercase).flat_map(char::to_uppercase).collect()
}

/// No two that are the same to Windows, and none that is both a file and a folder.
pub fn check_different<'a>(paths: impl IntoIterator<Item = &'a str>) -> Check {
    let (mut files, mut folders) = (HashSet::new(), HashSet::new());
    for path in paths {
        let folded = fold(path);
        for (index, _) in folded.match_indices('/') {
            folders.insert(folded[..index].to_string());
        }
        check(files.insert(folded), || format!("{path:?} is in it twice, perhaps with other capitals"))?;
    }
    match files.intersection(&folders).next() {
        Some(both) => Err(format!("{both:?} is both a file and a folder")),
        None => Ok(()),
    }
}

/// An address that starts with https:// and has an ordinary host.
pub fn check_url(what: &str, url: &str) -> Check {
    #[cfg(feature = "test-hooks")]
    if url.starts_with("http://127.0.0.1:") {
        return Ok(());
    }
    let host = url.strip_prefix("https://").map(|rest| rest.split(['/', '?', '#']).next().unwrap_or_default());
    let is_host = |host: &str| {
        let is_fine = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '.';
        host.contains('.') && !host.starts_with('.') && !host.ends_with('.') && host.chars().all(is_fine)
    };
    let is_plain = url.len() <= 500 && url.bytes().all(|b| b.is_ascii_graphic() && !b"\"<>\\^`{|}".contains(&b));
    check(is_plain && host.is_some_and(is_host), || {
        format!("the {what} has to be an address that starts with https://")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        for id in ["driftglass", "a", "7-zip", "com10"] {
            assert!(check_id(id).is_ok(), "{id}");
        }
        for id in ["", "A", "a b", "a/b", "..", "a.b", "-a", "a-", "con", "com1", "é", &"a".repeat(41)] {
            assert!(check_id(id).is_err(), "{id}");
        }
    }

    #[test]
    fn unsafe_paths() {
        for path in ["app.exe", "lib/data/x.txt", "Größe/日本語.txt", ".vlyget/icon.png", "console.txt", "com10.txt"]
        {
            assert!(check_path(path).is_ok(), "{path}");
        }
        for path in [
            "",
            "/",
            "/a",
            "a/",
            "a//b",
            "..",
            "../a",
            "a/../b",
            "./a",
            "a/.",
            "C:/a",
            "C:a",
            "\\a",
            "a\\b",
            "\\\\server\\a",
            "a.txt:stream",
            "a.txt::$DATA",
            "nul",
            "NUL.txt",
            "a/CON",
            "com1.log",
            "COM¹",
            "lpt0",
            "CONIN$",
            "aux .txt",
            "a.",
            "a ",
            "a./b",
            " a",
            "a?",
            "a*",
            "a\"",
            "a|b",
            "a\nb",
            "a\0b",
            &"a".repeat(151),
        ] {
            assert!(check_path(path).is_err(), "{path:?}");
        }
    }

    #[test]
    fn the_same_to_windows() {
        assert!(check_different(["a.txt", "b/a.txt", "b/c.txt"]).is_ok());
        for same in [["a.txt", "A.TXT"], ["b/é", "B/É"], ["a", "a/b"], ["A/b", "a"], ["x", "x"]] {
            assert!(check_different(same).is_err(), "{same:?}");
        }
    }

    #[test]
    fn addresses() {
        assert!(check_url("homepage", "https://github.com/driftglass-tb/driftglass").is_ok());
        for url in [
            "http://example.com",
            "https://",
            "https://a",
            "https://user@example.com/",
            "https://example.com:1/",
            "https://exa mple.com",
            "file:///c:/x",
            "javascript:alert(1)",
            "https://.com",
        ] {
            assert!(check_url("homepage", url).is_err(), "{url}");
        }
    }

    #[test]
    fn text_that_hides_something() {
        assert!(check_text("name", "Ünï cödé – fine", 64).is_ok());
        for text in ["", " ", " a", "a\nb", "a\u{202e}b", "a\u{200b}", "\u{1b}[31m", &"a".repeat(65)] {
            assert!(check_text("name", text, 64).is_err(), "{text:?}");
        }
    }
}
