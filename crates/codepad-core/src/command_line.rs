pub(crate) fn split(input: &str) -> Result<Vec<String>, String> {
    if cfg!(windows) {
        split_windows(input)
    } else {
        shell_words::split(input).map_err(|error| error.to_string())
    }
}

pub(crate) fn quote(value: &str) -> String {
    if cfg!(windows) {
        quote_windows(value)
    } else {
        shell_words::quote(value).into_owned()
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn split_windows(input: &str) -> Result<Vec<String>, String> {
    #[derive(PartialEq)]
    enum State {
        Plain,
        Single,
        Double,
    }
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut state = State::Plain;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match state {
            State::Plain => match c {
                ' ' | '\t' | '\r' | '\n' => {
                    if in_word {
                        words.push(std::mem::take(&mut word));
                        in_word = false;
                    }
                }
                '\'' => {
                    state = State::Single;
                    in_word = true;
                }
                '"' => {
                    state = State::Double;
                    in_word = true;
                }
                '\\' if matches!(chars.peek(), Some('"') | Some('\'')) => {
                    word.push(chars.next().unwrap());
                    in_word = true;
                }
                _ => {
                    word.push(c);
                    in_word = true;
                }
            },
            State::Single => {
                if c == '\'' {
                    state = State::Plain;
                } else {
                    word.push(c);
                }
            }
            State::Double => match c {
                '"' => state = State::Plain,
                '\\' if chars.peek() == Some(&'"') => word.push(chars.next().unwrap()),
                _ => word.push(c),
            },
        }
    }
    if state != State::Plain {
        return Err("missing closing quote".into());
    }
    if in_word {
        words.push(word);
    }
    Ok(words)
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn quote_windows(value: &str) -> String {
    if !value.is_empty()
        && !value
            .chars()
            .any(|c| matches!(c, ' ' | '\t' | '\r' | '\n' | '"' | '\''))
    {
        return value.to_string();
    }
    if !value.contains('\'') {
        return format!("'{value}'");
    }
    let body = value.trim_end_matches('\\');
    format!("\"{}\"{}", body.replace('"', "\\\""), &value[body.len()..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_paths_keep_their_backslashes() {
        assert_eq!(
            split_windows(r"C:\Users\Example\app.exe --flag").unwrap(),
            [r"C:\Users\Example\app.exe", "--flag"]
        );
        assert_eq!(
            split_windows(r#""\\server\share\new app.exe" "C:\Program Files\x""#).unwrap(),
            [r"\\server\share\new app.exe", r"C:\Program Files\x"]
        );
        assert_eq!(
            split_windows(r#"--path="C:\data dir\x" 'it''s'"#).unwrap(),
            [r"--path=C:\data dir\x", "its"]
        );
        assert_eq!(
            split_windows(r#"say "a \"quoted\" word" '' """#).unwrap(),
            ["say", r#"a "quoted" word"#, "", ""]
        );
        assert!(split_windows(r#""unfinished"#).is_err());
        assert!(split_windows("'unfinished").is_err());
    }

    #[test]
    fn values_quoted_by_earlier_versions_still_parse() {
        for value in [
            r"C:\Users\Example\.venv\Scripts\python.exe",
            r"C:\Dev's projects\app.exe",
            "plain",
        ] {
            let old = shell_words::quote(value).into_owned();
            assert_eq!(split_windows(&old).unwrap(), [value], "{old}");
        }
    }

    #[test]
    fn windows_quoting_round_trips() {
        for value in [
            "",
            "plain",
            r"C:\Program Files\app.exe",
            r"\\server\share",
            r#"say "hi""#,
            "it's",
            r#"it's "both""#,
            r#"trailing\"#,
            r"C:\Taylor's projects\My App\",
            r#"a\"b"#,
        ] {
            let quoted = quote_windows(value);
            assert_eq!(split_windows(&quoted).unwrap(), [value], "{quoted}");
        }
    }
}
