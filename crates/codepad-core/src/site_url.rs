use url::{Host, Url};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Printed {
    pub url: String,
    pub labelled: bool,
}

pub(crate) fn printed(output: &str) -> Option<Printed> {
    let (complete, _) = output.rsplit_once('\n')?;
    let text = without_styles(complete);
    let mut first = None;
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("in use") || lower.contains("proxy") {
            continue;
        }
        let Some(start) = lower.find("http://").or_else(|| lower.find("https://")) else {
            continue;
        };
        let Some(url) = local_address(&line[start..]) else {
            continue;
        };
        let labelled = lower[..start]
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| word == "local");
        if labelled {
            return Some(Printed { url, labelled });
        }
        first.get_or_insert(Printed { url, labelled });
    }
    first
}

pub(crate) fn with_page(printed: &str, configured: &str) -> String {
    let (Ok(mut url), Ok(page)) = (Url::parse(printed), Url::parse(configured)) else {
        return printed.into();
    };
    if page.path() != "/" || page.query().is_some() || page.fragment().is_some() {
        url.set_path(page.path());
        url.set_query(page.query());
        url.set_fragment(page.fragment());
    }
    url.into()
}

fn local_address(text: &str) -> Option<String> {
    let end = text
        .find(|c: char| !c.is_ascii_graphic() || "\"'`<>(){}|,;\\".contains(c))
        .unwrap_or(text.len());
    let mut url = Url::parse(text[..end].trim_end_matches(['.', ':', '!'])).ok()?;
    url.port()?;
    let any_address = match url.host()? {
        Host::Domain(name) if name.eq_ignore_ascii_case("localhost") => false,
        Host::Ipv4(ip) if ip.is_loopback() => false,
        Host::Ipv6(ip) if ip.is_loopback() => false,
        Host::Ipv4(ip) if ip.is_unspecified() => true,
        Host::Ipv6(ip) if ip.is_unspecified() => true,
        _ => return None,
    };
    if any_address {
        url.set_host(Some("localhost")).ok()?;
    }
    Some(url.into())
}

fn without_styles(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            plain.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                chars.find(|c| ('@'..='~').contains(c));
            }
            Some(']') => {
                let end = chars.find(|c| matches!(c, '\u{7}' | '\u{1b}'));
                if end == Some('\u{1b}') {
                    chars.next();
                }
            }
            _ => {}
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(output: &str) -> Option<(String, bool)> {
        printed(output).map(|found| (found.url, found.labelled))
    }

    #[test]
    fn finds_the_address_dev_servers_print() {
        for (output, url, labelled) in [
            (
                "┃ Local    http://localhost:4321/\n┃ Network  use --host to expose\n",
                "http://localhost:4321/",
                true,
            ),
            (
                "Port 5173 is in use, trying another one...\n  \u{1b}[32m➜\u{1b}[39m  \u{1b}[1mLocal\u{1b}[22m:   \u{1b}[36mhttp://localhost:\u{1b}[1m5174\u{1b}[22m/\u{1b}[39m\n",
                "http://localhost:5174/",
                true,
            ),
            (
                " * Running on http://127.0.0.1:5000 (Press CTRL+C to quit)\n",
                "http://127.0.0.1:5000/",
                false,
            ),
            (
                "Serving HTTP on :: port 8000 (http://[::]:8000/) ...\n",
                "http://localhost:8000/",
                false,
            ),
            (
                "Listening at https://0.0.0.0:8443.\n",
                "https://localhost:8443/",
                false,
            ),
            (
                "API: http://localhost:4000\n- Local: http://localhost:3001\n",
                "http://localhost:3001/",
                true,
            ),
            (
                "\u{1b}]8;;http://localhost:1\u{1b}\\Open\u{1b}]8;;\u{7} http://localhost:9000/docs\n",
                "http://localhost:9000/docs",
                false,
            ),
        ] {
            assert_eq!(found(output), Some((url.into(), labelled)), "{output}");
        }
    }

    #[test]
    fn ignores_other_addresses_and_unfinished_lines() {
        for output in [
            "",
            "Local: http://localhost:43",
            "See https://vite.dev:443/config\n",
            "Network: http://192.168.1.10:5173/\n",
            "Visit http://localhost:<port>\n",
            "http://localhost:3000 is already in use\n",
            "[proxy] http://localhost:4000\n",
            "\u{1b}[",
            "\u{1b}]\n",
        ] {
            assert_eq!(found(output), None, "{output}");
        }
    }

    #[test]
    fn keeps_the_page_the_profile_names() {
        let printed = "http://localhost:3001/";
        assert_eq!(
            with_page(printed, "http://localhost:3000/admin?tab=1"),
            "http://localhost:3001/admin?tab=1"
        );
        assert_eq!(with_page(printed, "http://localhost:3000"), printed);
        assert_eq!(with_page(printed, ""), printed);
    }
}
