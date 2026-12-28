use crate::projects::LaunchProfile;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const MAX_BYTES: u64 = 1024 * 1024;

pub(crate) fn resolve(folder: &Path, profile: &LaunchProfile) -> Result<LaunchProfile, String> {
    let mut resolved = profile.clone();
    let mut environment = read(folder, &profile.env_file)?;
    environment.append(&mut resolved.environment);
    resolved.environment = environment;
    Ok(resolved)
}

pub(crate) fn read(folder: &Path, name: &str) -> Result<BTreeMap<String, String>, String> {
    let name = name.trim();
    if name.is_empty() {
        return Ok(BTreeMap::new());
    }
    let path = folder.join(name);
    let shown = crate::display_path(&path.to_string_lossy());
    let failed = |error: std::io::Error| {
        format!(
            "Could not read the environment file {shown}: {error}. Check Environment file in the launch profile."
        )
    };
    if fs::metadata(&path).map_err(failed)?.len() > MAX_BYTES {
        return Err(format!("The environment file {shown} is larger than 1 MB."));
    }
    let text = fs::read_to_string(&path).map_err(failed)?;
    parse(&text).map_err(|error| format!("Could not read the environment file {shown}: {error}"))
}

fn parse(text: &str) -> Result<BTreeMap<String, String>, String> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut variables = BTreeMap::new();
    let mut rest = text.as_str();
    let mut line = 1;
    while !rest.is_empty() {
        let end = rest.find('\n').unwrap_or(rest.len());
        let current = rest[..end].trim();
        if current.is_empty() || current.starts_with('#') {
            rest = rest.get(end + 1..).unwrap_or_default();
            line += 1;
            continue;
        }
        let Some(equals) = rest[..end].find('=') else {
            return Err(format!("line {line} has no = after the name."));
        };
        let name = rest[..equals].trim();
        let name = name
            .strip_prefix("export")
            .filter(|name| name.starts_with([' ', '\t']))
            .unwrap_or(name)
            .trim();
        if name.is_empty() || name.contains(char::is_whitespace) || name.contains('\0') {
            return Err(format!("line {line} needs a name without spaces."));
        }
        let start = &rest[equals + 1..];
        let value = start.trim_start_matches([' ', '\t']);
        let (value, used) = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => {
                let (value, length) = quoted(&value[1..], quote)
                    .ok_or_else(|| format!("line {line} is missing a closing quote."))?;
                let skipped = start.len() - start.trim_start_matches([' ', '\t']).len();
                let used = skipped + 1 + length;
                let after = start[used..].split('\n').next().unwrap_or_default().trim();
                if !after.is_empty() && !after.starts_with('#') {
                    return Err(format!("line {line} has text after the closing quote."));
                }
                (value, used)
            }
            _ => (unquoted(&rest[equals + 1..end]).to_owned(), 0),
        };
        if value.contains('\0') {
            return Err(format!("line {line} contains a null character."));
        }
        variables.insert(name.to_owned(), value);
        let consumed = equals + 1 + used;
        let next = rest[consumed..]
            .find('\n')
            .map_or(rest.len(), |offset| consumed + offset + 1);
        line += rest[..next].matches('\n').count();
        rest = &rest[next..];
    }
    Ok(variables)
}

fn unquoted(value: &str) -> &str {
    let comment = value
        .char_indices()
        .find(|&(index, c)| c == '#' && value[..index].ends_with([' ', '\t']))
        .map_or(value.len(), |(index, _)| index);
    value[..comment].trim()
}

fn quoted(text: &str, quote: char) -> Option<(String, usize)> {
    let mut value = String::new();
    let mut chars = text.char_indices();
    while let Some((index, c)) = chars.next() {
        if c == quote {
            return Some((value, index + 1));
        }
        if c != '\\' || quote == '\'' {
            value.push(c);
            continue;
        }
        match chars.next()?.1 {
            'n' => value.push('\n'),
            'r' => value.push('\r'),
            't' => value.push('\t'),
            escaped @ ('"' | '\\' | '$') => value.push(escaped),
            other => value.extend(['\\', other]),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn reads_common_env_file_syntax() {
        let text = "\u{feff}# comment\r\nPLAIN=value\r\n\r\n export  PORT = 3000 # dev\nEMPTY=\nCOLOR=#fff\nURL=postgres://u:p@h/db?a=b#c\n\
                    SINGLE='raw \\n # $x'\nDOUBLE=\"a\\tb \\\"q\\\" C:\\dir\" # note\nKEY=\"line one\nline two\"\nLAST=end";
        let found = parse(text).unwrap();
        let expected = [
            ("PLAIN", "value"),
            ("PORT", "3000"),
            ("EMPTY", ""),
            ("COLOR", "#fff"),
            ("URL", "postgres://u:p@h/db?a=b#c"),
            ("SINGLE", "raw \\n # $x"),
            ("DOUBLE", "a\tb \"q\" C:\\dir"),
            ("KEY", "line one\nline two"),
            ("LAST", "end"),
        ];
        assert_eq!(found.len(), expected.len());
        for (name, value) in expected {
            assert_eq!(found[name], value, "{name}");
        }
    }

    #[test]
    fn errors_name_the_line_but_never_the_value() {
        for (text, line) in [
            ("A=\"1\n2\"\nsecret-value", "line 3"),
            ("\nA='secret-value", "line 2"),
            ("A='x' secret-value", "line 1"),
            ("two words=secret-value", "line 1"),
        ] {
            let error = parse(text).unwrap_err();
            assert!(error.contains(line), "{error}");
            assert!(!error.contains("secret-value"), "{error}");
        }
    }

    #[test]
    fn profile_variables_win_over_the_file_and_a_missing_file_is_an_error() {
        let folder = TempDir::new();
        fs::write(folder.path().join(".env"), "A=file\nB=file").unwrap();
        let mut profile = LaunchProfile {
            env_file: ".env".into(),
            environment: [("A".into(), "profile".into())].into(),
            ..Default::default()
        };
        let resolved = resolve(folder.path(), &profile).unwrap();
        assert_eq!(resolved.environment["A"], "profile");
        assert_eq!(resolved.environment["B"], "file");
        profile.env_file = "missing.env".into();
        let error = resolve(folder.path(), &profile).err().unwrap();
        assert!(error.contains("missing.env"), "{error}");
        profile.env_file = " ".into();
        assert_eq!(
            resolve(folder.path(), &profile).unwrap().environment.len(),
            1
        );
    }
}
