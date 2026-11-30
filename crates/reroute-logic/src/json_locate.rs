//! Where each value of a JSON text sits, by the same paths `diff_json` gives its
//! differences. Port of `src/lib/jsonLocate.ts`. The Diff screen uses it to mark
//! differences inside the text areas, whatever the layout of the pasted text (one
//! minified line or pretty-printed).
//!
//! Offsets are byte offsets into the text (the TS has UTF-16 units), so they slice the
//! `&str` and index an editor buffer directly.

use super::json_diff::member_path;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Location {
    /// The value's first character and the one after its last.
    pub from: usize,
    pub to: usize,
    /// Where the member name starts for an object member; `from` otherwise.
    pub key_from: usize,
}

struct Scanner<'a> {
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
    out: HashMap<String, Location>,
}

type Res<T> = Result<T, ()>;

impl Scanner<'_> {
    fn space(&mut self) {
        while let Some(&c) = self.bytes.get(self.at) {
            if c != 0x20 && c != 0x09 && c != 0x0a && c != 0x0d {
                break;
            }
            self.at += 1;
        }
    }

    /// Skips a string starting at `at` and returns its decoded value.
    fn string(&mut self) -> Res<String> {
        if self.bytes.get(self.at) != Some(&b'"') {
            return Err(());
        }
        let start = self.at;
        self.at += 1;
        while self.at < self.bytes.len() && self.bytes[self.at] != b'"' {
            self.at += if self.bytes[self.at] == b'\\' { 2 } else { 1 };
        }
        if self.at >= self.bytes.len() {
            return Err(());
        }
        self.at += 1;
        let slice = self.text.get(start..self.at).ok_or(())?;
        serde_json::from_str::<String>(slice).map_err(|_| ())
    }

    fn value(&mut self, path: &str, key_from: Option<usize>) -> Res<()> {
        self.space();
        let from = self.at;
        match self.bytes.get(self.at) {
            Some(b'{') => {
                self.at += 1;
                self.space();
                if self.bytes.get(self.at) == Some(&b'}') {
                    self.at += 1;
                } else {
                    loop {
                        self.space();
                        let member_from = self.at;
                        let key = self.string()?;
                        self.space();
                        if self.bytes.get(self.at) != Some(&b':') {
                            return Err(());
                        }
                        self.at += 1;
                        self.value(&member_path(path, &key), Some(member_from))?;
                        self.space();
                        match self.bytes.get(self.at) {
                            Some(b',') => self.at += 1,
                            Some(b'}') => {
                                self.at += 1;
                                break;
                            }
                            _ => return Err(()),
                        }
                    }
                }
            }
            Some(b'[') => {
                self.at += 1;
                self.space();
                if self.bytes.get(self.at) == Some(&b']') {
                    self.at += 1;
                } else {
                    let mut index = 0;
                    loop {
                        self.value(&format!("{path}[{index}]"), None)?;
                        self.space();
                        match self.bytes.get(self.at) {
                            Some(b',') => self.at += 1,
                            Some(b']') => {
                                self.at += 1;
                                break;
                            }
                            _ => return Err(()),
                        }
                        index += 1;
                    }
                }
            }
            Some(b'"') => {
                self.string()?;
            }
            _ => {
                // A number, true, false or null: runs until a delimiter. (Not checked
                // further, as in the TS: `abc` passes here.)
                for (offset, c) in self.text[self.at..].char_indices() {
                    if c.is_whitespace() || matches!(c, ',' | ']' | '}' | ':') {
                        break;
                    }
                    self.at = from + offset + c.len_utf8();
                }
                if self.at == from {
                    return Err(());
                }
            }
        }
        self.out.insert(
            path.to_string(),
            Location {
                from,
                to: self.at,
                key_from: key_from.unwrap_or(from),
            },
        );
        Ok(())
    }
}

/// Every value's place in `text`, keyed by path (`$`, `$.items[2].name`, `$["a b"]`). None when
/// the text is not one JSON value. A name given twice keeps the last one, as JSON.parse does.
pub fn locate_json(text: &str) -> Option<HashMap<String, Location>> {
    let mut scanner = Scanner {
        text,
        bytes: text.as_bytes(),
        at: 0,
        out: HashMap::new(),
    };
    scanner.value("$", None).ok()?;
    scanner.space();
    (scanner.at == text.len()).then_some(scanner.out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // From diffParts.test.ts, `describe('locateJson')`.
    #[test]
    fn finds_every_value_with_the_member_name_it_sits_under() {
        let text = r#"{"a": [1, {"b c": "x"}], "d": null}"#;
        let at = locate_json(text).unwrap();
        let slice = |path: &str| &text[at[path].from..at[path].to];
        assert_eq!(slice("$"), text);
        assert_eq!(slice("$.a"), r#"[1, {"b c": "x"}]"#);
        assert_eq!(slice(r#"$.a[1]["b c"]"#), r#""x""#);
        assert_eq!(slice("$.d"), "null");
        assert_eq!(&text[at["$.d"].key_from..at["$.d"].to], r#""d": null"#);
        assert_eq!(at["$.a[0]"].key_from, at["$.a[0]"].from);
    }

    #[test]
    fn reads_escaped_quotes_in_strings_and_names() {
        let at = locate_json(r#"{"q\"": "a\"b"}"#).unwrap();
        assert!(at.contains_key(r#"$["q\""]"#));
    }

    #[test]
    fn gives_up_on_text_that_is_not_one_json_value() {
        assert!(locate_json(r#"{"a": 1"#).is_none());
        assert!(locate_json("1 2").is_none());
    }
}
