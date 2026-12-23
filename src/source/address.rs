//! The address of a website, as the user typed it.

use reqwest::Url;
use std::net::IpAddr;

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
/// a `#`. `keyed`: a key may go there, so it has to be HTTPS, but for one on
/// this computer in a build to try a made-up one: a port of this computer may
/// be anybody's while the website on it isn't running.
pub fn address(text: &str, keyed: bool) -> Result<Url, BadAddress> {
    let text = text.trim();
    let full = match text.contains("://") {
        true => text.to_string(),
        false => format!("https://{text}"),
    };
    let mut url = Url::parse(&full).map_err(|_| BadAddress::NotOne)?;
    let named = match ip(&url) {
        Some(_) => true,
        None => url
            .host_str()
            .is_some_and(|name| name.contains('.') || name == "localhost"),
    };
    if !matches!(url.scheme(), "http" | "https") || !named {
        return Err(BadAddress::NotOne);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(BadAddress::Password);
    }
    if keyed && url.scheme() != "https" && !(here(&url) && cfg!(debug_assertions)) {
        return Err(BadAddress::NotHttps);
    }
    url.set_fragment(None);
    Ok(url)
}

/// Whether `url` is on this computer, where what's sent can't be read on the
/// way.
pub fn here(url: &Url) -> bool {
    match ip(url) {
        Some(ip) => ip.is_loopback(),
        None => url.host_str() == Some("localhost"),
    }
}

/// The host, when it's an IP address: the parsed address writes one so, and
/// a name never is one.
fn ip(url: &Url) -> Option<IpAddr> {
    let host = url.host_str()?;
    let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
    bare.unwrap_or(host).parse().ok()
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
        let page = |text| address(text, false).map(String::from);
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
        assert_eq!(page("http://[::1]:8000/a").unwrap(), "http://[::1]:8000/a");
    }

    #[test]
    fn a_key_goes_over_http_only_to_this_computer() {
        let keyed = |text| address(text, true).map(|_| ());
        for text in [
            "http://127.0.0.1:8000/intel",
            "http://127.4.5.6/intel",
            "http://localhost:8000",
            "http://[::1]:8000/intel",
            "https://x.example",
            "https://127.0.0.1",
            "https://[::1]",
        ] {
            assert_eq!(keyed(text), Ok(()), "{text}");
        }
        for text in [
            "http://x.example",
            "http://127.0.0.1.example.com",
            "http://localhost.example",
            "http://10.0.0.1",
            "http://[::ffff:127.0.0.1]",
            "http://[2001:db8::1]",
        ] {
            assert_eq!(keyed(text), Err(BadAddress::NotHttps), "{text}");
        }
    }

    #[test]
    fn a_key_is_for_a_website() {
        let of = |text| address(text, true).unwrap();
        let (a, b) = (of("www.x.example/a?b=1"), of("https://www.x.example/c"));
        assert_eq!(site(&a), "https://www.x.example");
        assert_eq!(site(&a), site(&b));
        assert_ne!(site(&a), site(&of("https://www.x.example:8443/a")));
        assert_eq!(default_name(Some(&a)), "x.example");
        assert_eq!(default_name(None), "");
    }
}
