//! The address of a website, as the user typed it.

use reqwest::Url;

/// Why an address can't be one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadAddress {
    NotOne,
    NotHttps,
    /// It would end up in config.toml.
    Password,
}

impl std::fmt::Display for BadAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            BadAddress::NotOne => "This isn't a web address. It starts with https://.",
            BadAddress::NotHttps => "It has to start with https://, or the key could be read.",
            BadAddress::Password => "Leave the name and password out of the address.",
        })
    }
}

/// The address the user gave, as a browser writes it, without what's after
/// a `#`. `keyed`: a key may go there, so it has to be HTTPS. `local`: to try
/// it with a made-up site on this computer.
pub fn address(text: &str, keyed: bool, local: bool) -> Result<Url, BadAddress> {
    let text = text.trim();
    let full = match text.contains("://") {
        true => text.to_string(),
        false => format!("https://{text}"),
    };
    let mut url = Url::parse(&full).map_err(|_| BadAddress::NotOne)?;
    let host = url.host_str().unwrap_or_default();
    if !matches!(url.scheme(), "http" | "https") || !(host.contains('.') || host == "localhost") {
        return Err(BadAddress::NotOne);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(BadAddress::Password);
    }
    let here = local && matches!(url.host_str(), Some("127.0.0.1" | "localhost"));
    if keyed && url.scheme() != "https" && !here {
        return Err(BadAddress::NotHttps);
    }
    url.set_fragment(None);
    Ok(url)
}

/// What a key is for: another address there may have it too.
pub fn site(url: &Url) -> String {
    url.origin().ascii_serialization()
}

/// What a source is called that has no name: its website.
pub fn default_name(url: Option<&Url>) -> String {
    let host = url.and_then(|u| u.host_str()).unwrap_or_default();
    host.trim_start_matches("www.").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        let page = |text| address(text, false, false).map(String::from);
        let whole = Ok("https://mining.example/timers".to_string());
        assert_eq!(page(" mining.example/timers#top "), whole);
        assert_eq!(
            page("http://mining.example").unwrap(),
            "http://mining.example/"
        );
        for text in [
            "",
            "timers",
            "javascript://x.y/",
            "file:///etc/passwd",
            "https://",
        ] {
            assert_eq!(page(text), Err(BadAddress::NotOne), "{text}");
        }
        assert_eq!(page("https://a:b@x.example"), Err(BadAddress::Password));
        let keyed = |text, local| address(text, true, local).map(|_| ());
        assert_eq!(keyed("http://x.example", false), Err(BadAddress::NotHttps));
        assert_eq!(
            keyed("http://127.0.0.1:8000", false),
            Err(BadAddress::NotHttps)
        );
        assert_eq!(keyed("http://127.0.0.1:8000", true), Ok(()));
        assert_eq!(keyed("http://x.example", true), Err(BadAddress::NotHttps));
    }

    #[test]
    fn a_key_is_for_a_website() {
        let of = |text| address(text, true, false).unwrap();
        let (a, b) = (of("www.x.example/a?b=1"), of("https://www.x.example/c"));
        assert_eq!(site(&a), "https://www.x.example");
        assert_eq!(site(&a), site(&b));
        assert_ne!(site(&a), site(&of("https://www.x.example:8443/a")));
        assert_eq!(default_name(Some(&a)), "x.example");
        assert_eq!(default_name(None), "");
    }
}
