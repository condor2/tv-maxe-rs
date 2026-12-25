//! Playlists used mostly by radio stations: PLS and XSPF.
//!
//! ```text
//! [playlist]
//! File1=http://example.org/radio.mp3
//! Title1=Example FM
//! ```

use super::{m3u::name_from_url, non_empty};
use crate::{Channel, ChannelList, Error, Kind, Logo, Result, stream};
use quick_xml::XmlVersion;
use quick_xml::events::Event;
use std::collections::BTreeMap;

pub(super) fn is_pls(text: &str) -> bool {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .is_some_and(|l| l.eq_ignore_ascii_case("[playlist]"))
}

pub(super) fn is_xspf(text: &str) -> bool {
    text.contains("<playlist") && text.contains("xspf.org/ns/")
}

pub fn parse_pls(input: &str) -> ChannelList {
    // By number: the entries may come in any order.
    let mut entries: BTreeMap<u32, (Option<String>, Option<String>)> = BTreeMap::new();
    for line in input.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        if let Some(n) = key.strip_prefix("file").and_then(|n| n.parse().ok()) {
            entries.entry(n).or_default().0 = non_empty(value);
        } else if let Some(n) = key.strip_prefix("title").and_then(|n| n.parse().ok()) {
            entries.entry(n).or_default().1 = non_empty(value);
        }
    }
    ChannelList {
        channels: entries
            .into_values()
            .filter_map(|(url, title)| {
                let url = url.filter(|u| is_address(u))?;
                let kind = kind_of(&url).unwrap_or(Kind::Radio);
                let name = title.unwrap_or_else(|| name_from_url(&url));
                Some(Channel::new(kind, name, url))
            })
            .collect(),
        ..Default::default()
    }
}

/// `<track>` elements; several `<location>`s of a track are its fallback URLs.
pub fn parse_xspf(input: &str) -> Result<ChannelList> {
    let mut reader = quick_xml::Reader::from_str(input);
    let mut list = ChannelList::default();
    let mut track: Option<Channel> = None;
    let mut buf = String::new();
    loop {
        let event = match reader.read_event() {
            Ok(event) => event,
            // A damaged end does not spoil what was already read.
            Err(_) if !list.channels.is_empty() => break,
            Err(e) => return Err(Error::Invalid(format!("XSPF: {e}"))),
        };
        match event {
            Event::Start(e) => {
                buf.clear();
                if e.name().as_ref() == "track" {
                    let mut ch = Channel::new(Kind::Tv, "", "");
                    ch.urls.clear();
                    track = Some(ch);
                }
            }
            Event::Text(t) => buf.push_str(&t.xml_content(XmlVersion::Implicit1_0)),
            Event::CData(t) => buf.push_str(&t.into_inner()),
            Event::GeneralRef(r) => {
                if let Ok(Some(c)) = r.resolve_char_ref() {
                    buf.push(c);
                } else {
                    buf.push_str(match r.xml_content(XmlVersion::Implicit1_0).as_ref() {
                        "amp" => "&",
                        "lt" => "<",
                        "gt" => ">",
                        "quot" => "\"",
                        "apos" => "'",
                        _ => "",
                    });
                }
            }
            Event::End(e) => {
                let value = non_empty(&buf);
                buf.clear();
                match (e.name().as_ref(), track.as_mut(), value) {
                    ("track", Some(_), _) => {
                        list.channels.extend(track.take().and_then(finish_track));
                    }
                    ("location", Some(ch), Some(url)) => {
                        if is_address(&url) && !ch.urls.contains(&url) {
                            ch.urls.push(url);
                        }
                    }
                    ("title", Some(ch), Some(title)) => ch.name = title,
                    ("image", Some(ch), Some(url)) => ch.logo = Logo::Url(url),
                    ("title", None, Some(title)) => list.name = Some(title),
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(list)
}

fn finish_track(mut ch: Channel) -> Option<Channel> {
    let first = ch.urls.first()?;
    ch.kind = kind_of(first).unwrap_or(Kind::Tv);
    if ch.name.is_empty() {
        ch.name = name_from_url(first);
    }
    Some(ch)
}

/// Not relative to the place of the list, which is not known here.
fn is_address(s: &str) -> bool {
    s.contains("://") || s.starts_with('/')
}

/// Radio or television, when the address tells.
fn kind_of(address: &str) -> Option<Kind> {
    let url = stream::split_headers(address).url;
    let scheme = url.split("://").next().unwrap_or_default();
    if ["rtmp", "rtmps", "rtsp", "rtp", "udp", "srt"].contains(&scheme) {
        return Some(Kind::Tv);
    }
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let extension = path.rsplit('/').next()?.rsplit_once('.')?.1;
    match extension.to_ascii_lowercase().as_str() {
        "mp3" | "aac" | "aacp" | "ogg" | "oga" | "opus" | "flac" | "m4a" | "wma" => {
            Some(Kind::Radio)
        }
        "m3u8" | "mpd" | "ts" | "flv" | "mp4" | "mkv" | "webm" => Some(Kind::Tv),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::{Format, detect, parse};

    #[test]
    fn pls() {
        let data = b"\n[playlist]\r\nNumberOfEntries=4\r\nTitle2=Doi, FM = bun\r\n\
            File2=http://radio.example/2\r\nFile10=http://tv.example/live.m3u8?x=1\r\n\
            Title10=TV\r\nFile1=http://radio.example/unu.mp3\r\nLength1=-1\r\n\
            Title3=Fara adresa\r\nFile4=relativ.mp3\r\nVersion=2\r\n";
        assert_eq!(detect(data), Some(Format::Pls));
        let list = parse(data).unwrap();
        let got: Vec<_> = list
            .channels
            .iter()
            .map(|c| (c.kind, c.name.as_str(), c.urls[0].as_str()))
            .collect();
        assert_eq!(
            got,
            [
                (Kind::Radio, "unu.mp3", "http://radio.example/unu.mp3"),
                (Kind::Radio, "Doi, FM = bun", "http://radio.example/2"),
                (Kind::Tv, "TV", "http://tv.example/live.m3u8?x=1"),
            ]
        );
    }

    #[test]
    fn xspf() {
        let data = r#"<?xml version="1.0" encoding="UTF-8"?>
<playlist version="1" xmlns="http://xspf.org/ns/0/">
  <title>Lista mea</title>
  <trackList>
    <track>
      <location>http://tv.example/live?a=1&amp;b=2</location>
      <location>http://backup.example/live</location>
      <title>Știri &amp; <![CDATA[Sport]]></title>
      <image>http://logo.example/1.png</image>
      <extension application="x"><vlc:id>0</vlc:id></extension>
    </track>
    <track><location>https://radio.example/fm.aac</location></track>
    <track><title>Fara adresa</title></track>
  </trackList>
</playlist>"#;
        assert_eq!(detect(data.as_bytes()), Some(Format::Xspf));
        let list = parse(data.as_bytes()).unwrap();
        assert_eq!(list.name.as_deref(), Some("Lista mea"));
        assert_eq!(list.channels.len(), 2);
        let tv = &list.channels[0];
        assert_eq!((tv.kind, tv.name.as_str()), (Kind::Tv, "Știri & Sport"));
        assert_eq!(
            tv.urls,
            [
                "http://tv.example/live?a=1&b=2",
                "http://backup.example/live"
            ]
        );
        assert_eq!(tv.logo, Logo::Url("http://logo.example/1.png".into()));
        let radio = &list.channels[1];
        assert_eq!((radio.kind, radio.name.as_str()), (Kind::Radio, "fm.aac"));
    }

    #[test]
    fn damaged_playlists() {
        assert!(parse(b"[playlist]\nNumberOfEntries=0\n").is_err());
        let cut = r#"<playlist xmlns="http://xspf.org/ns/0/"><trackList>
            <track><location>http://a/b</location></track><track><location>http://c"#;
        assert_eq!(parse(cut.as_bytes()).unwrap().channels.len(), 1);
    }
}
