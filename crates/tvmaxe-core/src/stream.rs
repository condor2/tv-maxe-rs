//! Stream addresses: the HTTP headers written after them, as in Kodi lists.

/// A stream address without its headers, and the headers: (name, value).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source<'a> {
    pub url: &'a str,
    pub headers: Vec<(String, String)>,
}

/// Separates the headers from an address such as
/// `http://example.org/live.m3u8|User-Agent=VLC&Referer=https%3A%2F%2Fexample.org`.
/// An address where `|` is followed by something else stays whole.
pub fn split_headers(address: &str) -> Source<'_> {
    let whole = Source {
        url: address,
        headers: Vec::new(),
    };
    let scheme = address.split("://").next().unwrap_or_default();
    if !["http", "https"]
        .iter()
        .any(|s| scheme.eq_ignore_ascii_case(s))
    {
        return whole;
    }
    let Some((url, rest)) = address.split_once('|') else {
        return whole;
    };
    let mut headers = Vec::new();
    for pair in rest.split('&').filter(|p| !p.trim().is_empty()) {
        let Some((name, value)) = pair.split_once('=') else {
            return whole;
        };
        let name = name.trim();
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return whole;
        }
        // Options for Kodi itself, not headers.
        if ["verifypeer", "seekable"].contains(&name.to_ascii_lowercase().as_str()) {
            continue;
        }
        let value = decode(value);
        if !value.is_empty() {
            headers.push((name.to_owned(), value));
        }
    }
    Source {
        url: url.trim_end(),
        headers,
    }
}

/// Decodes `%20` and `+`. Control characters are left out: a line break would
/// add other headers.
fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let code = (bytes[i] == b'%')
            .then(|| bytes.get(i + 1..i + 3))
            .flatten()
            .filter(|hex| hex.iter().all(u8::is_ascii_hexdigit))
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match (code, bytes[i]) {
            (Some(byte), _) => {
                out.push(byte);
                i += 2;
            }
            (None, b'+') => out.push(b' '),
            (None, byte) => out.push(byte),
        }
        i += 1;
    }
    let text = String::from_utf8_lossy(&out);
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    text.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(address: &str) -> Vec<(String, String)> {
        split_headers(address).headers
    }

    #[test]
    fn headers_after_the_address() {
        let s = split_headers(
            "http://x/live.m3u8?a=1&b=2|User-Agent=Mozilla/5.0 (X11; Linux)&Referer=https%3A%2F%2Fx%2F%3Fq%3D1",
        );
        assert_eq!(s.url, "http://x/live.m3u8?a=1&b=2");
        assert_eq!(
            s.headers,
            [
                ("User-Agent".into(), "Mozilla/5.0 (X11; Linux)".into()),
                ("Referer".into(), "https://x/?q=1".into()),
            ]
        );
        assert_eq!(
            headers("HTTPS://x/a|Cookie=id=5; b=6&verifypeer=false&Origin="),
            [("Cookie".into(), "id=5; b=6".into())]
        );
        assert_eq!(split_headers("http://x/a|").url, "http://x/a");
    }

    #[test]
    fn other_addresses_stay_whole() {
        for address in [
            "http://x/live.m3u8",
            "http://x/a|b",
            "http://x/a|b c=d",
            "udp://@239.0.0.1:1234|User-Agent=x",
            "/home/u/a|User-Agent=x.ts",
        ] {
            let s = split_headers(address);
            assert_eq!((s.url, s.headers.len()), (address, 0), "{address}");
        }
    }

    #[test]
    fn values_are_decoded_safely() {
        assert_eq!(
            headers("http://x|User-Agent=a+b%20c%zz%4"),
            [("User-Agent".into(), "a b c%zz%4".into())]
        );
        assert_eq!(
            headers("http://x|User-Agent=a%0D%0AX-Other: 1"),
            [("User-Agent".into(), "aX-Other: 1".into())],
            "a value cannot add headers"
        );
    }
}
