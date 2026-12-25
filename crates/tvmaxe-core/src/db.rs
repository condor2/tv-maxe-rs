//! The application database (`~/.local/share/tvmaxe/tvmaxe.db`).
//!
//! Holds the subscriptions, their channels (a local copy, so the application
//! also starts without internet), the logo cache and the settings.
//! Every thread opens its own connection (WAL).

use crate::epg::{
    Guide, Programme, Wanted, channel_country, id_country, id_name, normalize_name, split_urls,
};
use crate::recording::{Recording, Repeat, Status};
use crate::{Channel, ChannelList, Error, Kind, Logo, Result, StreamOptions};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// The URL reserved for the local list ("My channels").
pub const LOCAL_URL: &str = "local:";

const SCHEMA_VERSION: i64 = 9;

/// Version 2: the TV guide (EPG). Removed in version 6, back in version 7.
const SCHEMA_V2: &str = "
CREATE TABLE epg_sources (
    url        TEXT PRIMARY KEY,
    fetched_at INTEGER,
    last_error TEXT
);
CREATE TABLE epg_channels (
    source TEXT NOT NULL,
    id     TEXT NOT NULL,        -- XMLTV id, lowercase
    name   TEXT NOT NULL         -- normalised name
);
CREATE INDEX epg_channels_by_source ON epg_channels(source);
CREATE TABLE epg_programmes (
    source  TEXT    NOT NULL,
    channel TEXT    NOT NULL,    -- XMLTV id, lowercase
    start   INTEGER NOT NULL,
    stop    INTEGER NOT NULL,
    title   TEXT    NOT NULL,
    descr   TEXT
);
CREATE INDEX epg_programmes_by_channel ON epg_programmes(channel, start);
CREATE INDEX epg_programmes_by_source ON epg_programmes(source);
";

/// Version 3: per-channel HTTP headers (referrer, User-Agent).
const SCHEMA_V3: &str = "
ALTER TABLE channels ADD COLUMN referrer TEXT;
ALTER TABLE channels ADD COLUMN user_agent TEXT;
";

/// Version 4: recordings (scheduled, running and finished).
const SCHEMA_V4: &str = "
CREATE TABLE recordings (
    id         INTEGER PRIMARY KEY,
    title      TEXT NOT NULL DEFAULT '',
    channel    TEXT NOT NULL,
    kind       TEXT NOT NULL,
    urls       TEXT NOT NULL,              -- JSON array, in order of preference
    referrer   TEXT,
    user_agent TEXT,
    start      INTEGER NOT NULL,           -- Unix seconds
    stop       INTEGER,                    -- NULL = until stopped by hand
    repeat     TEXT NOT NULL DEFAULT 'once',
    status     TEXT NOT NULL DEFAULT 'scheduled',
    files      TEXT NOT NULL DEFAULT '[]', -- JSON array of written files
    error      TEXT
);
CREATE INDEX recordings_by_start ON recordings(start);
";

/// Version 8: the aspect ratio chosen for a channel. Like the favourites, kept
/// apart from `channels` and found again by the channel's first URL.
const SCHEMA_V8: &str = "
CREATE TABLE channel_aspects (
    url    TEXT PRIMARY KEY,
    aspect TEXT NOT NULL
);
";

/// Version 9: channels hidden by the user. Found again only by the first URL,
/// not by name like the favourites: the same channel from another list, with a
/// URL that works, must stay visible.
const SCHEMA_V9: &str = "
CREATE TABLE hidden_channels (
    kind TEXT NOT NULL,
    url  TEXT NOT NULL,
    name TEXT NOT NULL,
    list TEXT NOT NULL,          -- the subscription's name, only to be shown
    PRIMARY KEY (kind, url)
);
";

/// Version 5: favourite channels. Kept apart from `channels`, whose rows are
/// rewritten on every list update: a favourite is found again by its first URL
/// (or, if the URL changed, by its name).
const SCHEMA_V5: &str = "
CREATE TABLE favourites (
    kind     TEXT NOT NULL,
    url      TEXT NOT NULL,
    name     TEXT NOT NULL,
    added_at INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY (kind, url)
);
";

/// Version 6: the TV guide was removed, with its tables, columns and settings.
const SCHEMA_V6: &str = "
DROP TABLE IF EXISTS epg_programmes;
DROP TABLE IF EXISTS epg_channels;
DROP TABLE IF EXISTS epg_sources;
ALTER TABLE subscriptions DROP COLUMN epg_url;
ALTER TABLE channels DROP COLUMN guide_id;
DELETE FROM settings WHERE key LIKE '%epg%';
";

/// Version 7: the TV guide again: the tables of version 2 and these columns.
const SCHEMA_V7: &str = "
ALTER TABLE subscriptions ADD COLUMN epg_url TEXT;
ALTER TABLE channels ADD COLUMN guide_id TEXT;
";

const SCHEMA: &str = "
CREATE TABLE subscriptions (
    id          INTEGER PRIMARY KEY,
    name        TEXT    NOT NULL,
    url         TEXT    NOT NULL UNIQUE,
    enabled     INTEGER NOT NULL DEFAULT 1,
    epg_url     TEXT,
    updated_at  INTEGER,
    last_error  TEXT
);
CREATE TABLE channels (
    id              INTEGER PRIMARY KEY,
    subscription_id INTEGER NOT NULL REFERENCES subscriptions(id) ON DELETE CASCADE,
    kind            TEXT    NOT NULL CHECK (kind IN ('tv', 'radio')),
    position        INTEGER NOT NULL,
    name            TEXT    NOT NULL,
    urls            TEXT    NOT NULL,   -- array JSON
    grp             TEXT,
    guide_id        TEXT,
    logo_url        TEXT,
    logo            BLOB                -- logo embedded in the list
);
CREATE INDEX channels_by_sub ON channels(subscription_id, kind, position);
CREATE TABLE logos (
    url        TEXT PRIMARY KEY,
    data       BLOB,                    -- NULL = download failed, do not retry
    fetched_at INTEGER NOT NULL
);
CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subscription {
    pub id: i64,
    pub name: String,
    pub url: String,
    pub enabled: bool,
    pub updated_at: Option<i64>,
    pub last_error: Option<String>,
    pub tv_count: i64,
    pub radio_count: i64,
}

impl Subscription {
    pub fn is_local(&self) -> bool {
        self.url == LOCAL_URL
    }

    /// The address for showing: the password of an Xtream account is hidden.
    pub fn display_url(&self) -> String {
        crate::formats::xtream::mask_password(&self.url)
    }

    /// Display name: the local list gets a translated name ("My channels"),
    /// whatever language the database was created in.
    pub fn display_name(&self) -> &str {
        if self.is_local() {
            crate::i18n::tr("My channels")
        } else {
            &self.name
        }
    }
}

/// A channel hidden by the user, identified by its first URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HiddenChannel {
    pub kind: Kind,
    pub url: String,
    pub name: String,
    /// The name of the subscription it was in, to be shown.
    pub list: String,
}

/// A stored channel, ready to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredChannel {
    pub id: i64,
    pub subscription_id: i64,
    pub kind: Kind,
    pub name: String,
    pub urls: Vec<String>,
    pub group: Option<String>,
    /// `tvg-id` (M3U) or `guide` (TV-Maxe): the key for the TV guide.
    pub guide_id: Option<String>,
    /// Logo embedded in the list or downloaded earlier.
    pub logo: Option<Vec<u8>>,
    /// Where the logo can be downloaded from, if it is not in the database yet.
    pub logo_url: Option<String>,
    /// Downloading the logo already failed (not retried).
    pub logo_failed: bool,
    pub http: StreamOptions,
    pub is_local: bool,
}

pub struct Database {
    conn: Connection,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        // Incremental migrations: an old database only gets what it is missing.
        if version < 1 {
            conn.execute_batch(&format!("BEGIN; {SCHEMA} PRAGMA user_version = 1; COMMIT;"))?;
        }
        if version < 2 {
            conn.execute_batch(&format!(
                "BEGIN; {SCHEMA_V2} PRAGMA user_version = 2; COMMIT;"
            ))?;
        }
        if version < 3 {
            conn.execute_batch(&format!(
                "BEGIN; {SCHEMA_V3} PRAGMA user_version = 3; COMMIT;"
            ))?;
        }
        if version < 4 {
            conn.execute_batch(&format!(
                "BEGIN; {SCHEMA_V4} PRAGMA user_version = 4; COMMIT;"
            ))?;
        }
        if version < 5 {
            conn.execute_batch(&format!(
                "BEGIN; {SCHEMA_V5} PRAGMA user_version = 5; COMMIT;"
            ))?;
        }
        if version < 6 {
            conn.execute_batch(&format!(
                "BEGIN; {SCHEMA_V6} PRAGMA user_version = 6; COMMIT;"
            ))?;
        }
        if version < 7 {
            conn.execute_batch(&format!(
                "BEGIN; {SCHEMA_V2} {SCHEMA_V7} PRAGMA user_version = 7; COMMIT;"
            ))?;
        }
        if version < 8 {
            conn.execute_batch(&format!(
                "BEGIN; {SCHEMA_V8} PRAGMA user_version = 8; COMMIT;"
            ))?;
        }
        if version < 9 {
            conn.execute_batch(&format!(
                "BEGIN; {SCHEMA_V9} PRAGMA user_version = 9; COMMIT;"
            ))?;
        }
        const { assert!(SCHEMA_VERSION == 9, "add the migration for the new version") };
        Ok(Self { conn })
    }

    // ---------- Subscriptions ----------

    pub fn subscriptions(&self) -> Result<Vec<Subscription>> {
        let mut stmt = self.conn.prepare(
            "SELECT s.id, s.name, s.url, s.enabled, s.updated_at, s.last_error,
                    (SELECT count(*) FROM channels c WHERE c.subscription_id = s.id AND c.kind = 'tv'),
                    (SELECT count(*) FROM channels c WHERE c.subscription_id = s.id AND c.kind = 'radio')
             FROM subscriptions s
             ORDER BY s.url = ?1, s.id",
        )?;
        let rows = stmt.query_map([LOCAL_URL], |r| {
            Ok(Subscription {
                id: r.get(0)?,
                name: r.get(1)?,
                url: r.get(2)?,
                enabled: r.get(3)?,
                updated_at: r.get(4)?,
                last_error: r.get(5)?,
                tv_count: r.get(6)?,
                radio_count: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn subscription_url(&self, id: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT url FROM subscriptions WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?)
    }

    /// Adds (or re-enables) a subscription. Returns its id.
    pub fn add_subscription(&self, name: &str, url: &str) -> Result<i64> {
        Ok(self.conn.query_row(
            "INSERT INTO subscriptions (name, url) VALUES (?1, ?2)
             ON CONFLICT(url) DO UPDATE SET enabled = 1
             RETURNING id",
            params![name, url],
            |r| r.get(0),
        )?)
    }

    pub fn set_subscription_enabled(&self, id: i64, enabled: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE subscriptions SET enabled = ?2 WHERE id = ?1",
            params![id, enabled],
        )?;
        Ok(())
    }

    pub fn remove_subscription(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM subscriptions WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn set_subscription_error(&self, id: i64, error: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE subscriptions SET last_error = ?2 WHERE id = ?1",
            params![id, error],
        )?;
        Ok(())
    }

    /// Replaces a subscription's channels with the freshly downloaded content.
    pub fn replace_channels(&mut self, sub_id: i64, list: &ChannelList) -> Result<usize> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM channels WHERE subscription_id = ?1", [sub_id])?;
        {
            let mut ins = tx.prepare(
                "INSERT INTO channels
                   (subscription_id, kind, position, name, urls, grp, guide_id, logo_url, logo,
                    referrer, user_agent)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )?;
            for (pos, ch) in list.channels.iter().enumerate() {
                let (logo_url, logo) = match &ch.logo {
                    Logo::None => (None, None),
                    Logo::Url(u) => (Some(u.as_str()), None),
                    Logo::Embedded(b) => (None, Some(b.as_slice())),
                };
                ins.execute(params![
                    sub_id,
                    ch.kind.as_str(),
                    pos as i64,
                    ch.name,
                    serde_json::to_string(&ch.urls).expect("Vec<String> → JSON"),
                    ch.group,
                    ch.guide_id,
                    logo_url,
                    logo,
                    ch.http.referrer,
                    ch.http.user_agent,
                ])?;
            }
        }
        // The default name (= the URL) is replaced with the one declared in the list
        // or, if the list has no name, with the file name.
        let url: String = tx.query_row(
            "SELECT url FROM subscriptions WHERE id = ?1",
            [sub_id],
            |r| r.get(0),
        )?;
        let name = list.name.clone().unwrap_or_else(|| name_from_source(&url));
        tx.execute(
            "UPDATE subscriptions
             SET name = CASE WHEN name = url THEN ?2 ELSE name END,
                 epg_url = ?3, updated_at = unixepoch(), last_error = NULL
             WHERE id = ?1",
            params![sub_id, name, list.epg_url],
        )?;
        tx.commit()?;
        Ok(list.channels.len())
    }

    // ---------- Local list ----------

    pub fn local_list_id(&self) -> Result<i64> {
        self.add_subscription("My channels", LOCAL_URL)
    }

    pub fn add_local_channel(&self, kind: Kind, name: &str, url: &str) -> Result<i64> {
        self.add_local_channel_urls(kind, name, &[url.to_string()])
    }

    pub fn add_local_channel_urls(&self, kind: Kind, name: &str, urls: &[String]) -> Result<i64> {
        let clean = clean_urls(urls)?;
        let sub = self.local_list_id()?;
        Ok(self.conn.query_row(
            "INSERT INTO channels (subscription_id, kind, position, name, urls)
             VALUES (?1, ?2,
                     (SELECT coalesce(max(position), -1) + 1 FROM channels WHERE subscription_id = ?1),
                     ?3, ?4)
             RETURNING id",
            params![sub, kind.as_str(), name, serde_json::to_string(&clean).unwrap()],
            |r| r.get(0),
        )?)
    }

    /// Changes a channel in the local list (name, type, URLs). Subscription
    /// channels are not changed: the next update would overwrite them.
    /// Returns `false` if `id` is not a local channel.
    pub fn update_local_channel(
        &self,
        id: i64,
        kind: Kind,
        name: &str,
        urls: &[String],
    ) -> Result<bool> {
        let clean = clean_urls(urls)?;
        let n = self.conn.execute(
            "UPDATE channels SET kind = ?2, name = ?3, urls = ?4
             WHERE id = ?1
               AND subscription_id = (SELECT id FROM subscriptions WHERE url = ?5)",
            params![
                id,
                kind.as_str(),
                name,
                serde_json::to_string(&clean).unwrap(),
                LOCAL_URL
            ],
        )?;
        Ok(n > 0)
    }

    /// Deletes a channel — only from the local list; subscriptions are rewritten on update.
    pub fn delete_local_channel(&self, id: i64) -> Result<bool> {
        let n = self.conn.execute(
            "DELETE FROM channels WHERE id = ?1
               AND subscription_id = (SELECT id FROM subscriptions WHERE url = ?2)",
            params![id, LOCAL_URL],
        )?;
        Ok(n > 0)
    }

    /// A subscription's content as a list (for the TV-Maxe `.db` export).
    pub fn export_list(&self, sub_id: i64) -> Result<ChannelList> {
        let (name, epg_url): (String, Option<String>) = self.conn.query_row(
            "SELECT name, epg_url FROM subscriptions WHERE id = ?1",
            [sub_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let mut stmt = self.conn.prepare(
            "SELECT c.kind, c.name, c.urls, c.grp, c.guide_id, c.logo_url, coalesce(c.logo, l.data),
                    c.referrer, c.user_agent
             FROM channels c LEFT JOIN logos l ON l.url = c.logo_url
             WHERE c.subscription_id = ?1 ORDER BY c.kind = 'radio', c.position",
        )?;
        let channels = stmt
            .query_map([sub_id], |r| {
                let logo_url: Option<String> = r.get(5)?;
                let logo: Option<Vec<u8>> = r.get(6)?;
                Ok(Channel {
                    kind: Kind::parse(&r.get::<_, String>(0)?).unwrap_or(Kind::Tv),
                    name: r.get(1)?,
                    urls: parse_urls(&r.get::<_, String>(2)?),
                    group: r.get(3)?,
                    guide_id: r.get(4)?,
                    logo: match (logo, logo_url) {
                        (Some(b), _) => Logo::Embedded(b),
                        (None, Some(u)) => Logo::Url(u),
                        _ => Logo::None,
                    },
                    http: StreamOptions {
                        referrer: r.get(7)?,
                        user_agent: r.get(8)?,
                    },
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ChannelList {
            name: Some(name),
            epg_url,
            channels,
        })
    }

    // ---------- Channels ----------

    /// Channels of one kind from the enabled subscriptions, in list order.
    pub fn channels(&self, kind: Kind) -> Result<Vec<StoredChannel>> {
        let mut stmt = self.conn.prepare(
            "SELECT c.id, c.subscription_id, c.name, c.urls, c.grp,
                    coalesce(c.logo, l.data), s.url = ?2, c.guide_id,
                    c.logo_url, l.url IS NOT NULL AND l.data IS NULL, c.referrer, c.user_agent
             FROM channels c
             JOIN subscriptions s ON s.id = c.subscription_id
             LEFT JOIN logos l ON l.url = c.logo_url
             WHERE s.enabled AND c.kind = ?1
             ORDER BY s.url = ?2, s.id, c.position",
        )?;
        let rows = stmt.query_map(params![kind.as_str(), LOCAL_URL], |r| {
            Ok(StoredChannel {
                id: r.get(0)?,
                subscription_id: r.get(1)?,
                kind,
                name: r.get(2)?,
                urls: parse_urls(&r.get::<_, String>(3)?),
                group: r.get(4)?,
                logo: r.get(5)?,
                is_local: r.get(6)?,
                guide_id: r.get(7)?,
                logo_url: r.get(8)?,
                logo_failed: r.get(9)?,
                http: StreamOptions {
                    referrer: r.get(10)?,
                    user_agent: r.get(11)?,
                },
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ---------- TV guide (EPG) ----------

    /// EPG addresses declared by the enabled subscriptions (`url-tvg`, `epgurl`).
    pub fn epg_source_urls(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT epg_url FROM subscriptions
             WHERE enabled AND epg_url IS NOT NULL AND trim(epg_url) != ''",
        )?;
        let mut urls = Vec::new();
        for declared in stmt.query_map([], |r| r.get::<_, String>(0))? {
            for url in split_urls(&declared?) {
                if !urls.contains(&url) {
                    urls.push(url);
                }
            }
        }
        Ok(urls)
    }

    /// Forgets the guides from other sources than `urls` (a removed list or
    /// address). Returns `true` if there were any.
    pub fn retain_epg_sources(&mut self, urls: &[String]) -> Result<bool> {
        let urls = serde_json::to_string(urls).unwrap();
        let tx = self.conn.transaction()?;
        let mut removed = 0;
        for (table, column) in [
            ("epg_programmes", "source"),
            ("epg_channels", "source"),
            ("epg_sources", "url"),
        ] {
            removed += tx.execute(
                &format!(
                    "DELETE FROM {table} WHERE {column} NOT IN (SELECT value FROM json_each(?1))"
                ),
                [&urls],
            )?;
        }
        tx.commit()?;
        Ok(removed > 0)
    }

    /// Which channels exist in the enabled lists, so the parser keeps only what is needed.
    pub fn epg_wanted(&self) -> Result<Wanted> {
        let mut stmt = self.conn.prepare(
            "SELECT c.guide_id, c.name FROM channels c
             JOIN subscriptions s ON s.id = c.subscription_id WHERE s.enabled",
        )?;
        let mut w = Wanted::default();
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (id, name) = row?;
            if let Some(id) = id.filter(|i| !i.trim().is_empty()) {
                let id = id.trim().to_lowercase();
                // iptv-org: "DisneyChannel.ro@SD" — the guide uses "DisneyChannel.ro".
                if let Some((base, _)) = id.split_once('@') {
                    w.ids.insert(base.to_string());
                }
                w.names.insert(id_name(&id));
                w.ids.insert(id);
            }
            w.names.insert(normalize_name(&name));
        }
        Ok(w)
    }

    pub fn epg_fetched_at(&self, url: &str) -> Option<i64> {
        self.conn
            .query_row(
                "SELECT fetched_at FROM epg_sources WHERE url = ?1",
                [url],
                |r| r.get(0),
            )
            .ok()
            .flatten()
    }

    pub fn set_epg_error(&self, url: &str, error: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO epg_sources (url, last_error) VALUES (?1, ?2)
             ON CONFLICT(url) DO UPDATE SET last_error = excluded.last_error",
            params![url, error],
        )?;
        Ok(())
    }

    /// Replaces everything that came from one EPG source and deletes programmes
    /// that ended more than two days ago (relative to `now`).
    pub fn replace_epg(&mut self, url: &str, guide: &Guide, now: i64) -> Result<usize> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM epg_channels WHERE source = ?1", [url])?;
        tx.execute("DELETE FROM epg_programmes WHERE source = ?1", [url])?;
        {
            let mut ch =
                tx.prepare("INSERT INTO epg_channels (source, id, name) VALUES (?1, ?2, ?3)")?;
            for c in &guide.channels {
                for n in &c.names {
                    ch.execute(params![url, c.id, n])?;
                }
            }
            let mut pr = tx.prepare(
                "INSERT INTO epg_programmes (source, channel, start, stop, title, descr)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for p in &guide.programmes {
                pr.execute(params![url, p.channel, p.start, p.stop, p.title, p.desc])?;
            }
        }
        tx.execute(
            "INSERT INTO epg_sources (url, fetched_at, last_error) VALUES (?1, unixepoch(), NULL)
             ON CONFLICT(url) DO UPDATE SET fetched_at = unixepoch(), last_error = NULL",
            [url],
        )?;
        tx.execute(
            "DELETE FROM epg_programmes WHERE stop < ?1",
            [now - 2 * 86400],
        )?;
        tx.commit()?;
        Ok(guide.programmes.len())
    }

    /// The index for matching channels to the guide.
    pub fn epg_index(&self) -> Result<EpgIndex> {
        let mut idx = EpgIndex::default();
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT channel FROM epg_programmes")?;
        for id in stmt.query_map([], |r| r.get::<_, String>(0))? {
            idx.ids.insert(id?);
        }
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT name, id FROM epg_channels ORDER BY id")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (name, id) = row?;
            // Without programmes (in this period) the channel is no use.
            if idx.ids.contains(&id) {
                idx.add_name(name, &id);
            }
        }
        for id in &idx.ids.clone() {
            idx.add_name(id_name(id), id);
        }
        Ok(idx)
    }

    /// The current programme on every channel in the guide.
    pub fn epg_current(&self, now: i64) -> Result<HashMap<String, Programme>> {
        let mut stmt = self.conn.prepare(
            "SELECT channel, start, stop, title, descr FROM epg_programmes
             WHERE start <= ?1 AND stop > ?1",
        )?;
        let mut out = HashMap::new();
        for p in stmt.query_map([now], programme_row)? {
            let p = p?;
            out.entry(p.channel.clone()).or_insert(p);
        }
        Ok(out)
    }

    /// A channel's programmes that overlap the interval [from, to).
    pub fn epg_range(&self, channel: &str, from: i64, to: i64) -> Result<Vec<Programme>> {
        // GROUP BY start: the same programme can come from several sources.
        let mut stmt = self.conn.prepare(
            "SELECT channel, start, max(stop), title, descr FROM epg_programmes
             WHERE channel = ?1 AND stop > ?2 AND start < ?3
             GROUP BY start ORDER BY start",
        )?;
        let rows = stmt.query_map(params![channel, from, to], programme_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// (now, next) on a channel.
    pub fn epg_now_next(
        &self,
        channel: &str,
        now: i64,
    ) -> Result<(Option<Programme>, Option<Programme>)> {
        let progs = self.epg_range(channel, now, now + 2 * 86400)?;
        let mut it = progs.into_iter();
        let first = it.next();
        match first {
            Some(p) if p.start <= now => Ok((Some(p), it.next())),
            other => Ok((None, other)),
        }
    }

    // ---------- Logos ----------

    /// Logo URLs not looked up yet, from the enabled subscriptions.
    pub fn missing_logo_urls(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT c.logo_url FROM channels c
             JOIN subscriptions s ON s.id = c.subscription_id
             WHERE s.enabled AND c.logo IS NULL AND c.logo_url IS NOT NULL
               AND c.logo_url NOT IN (SELECT url FROM logos)",
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn store_logo(&self, url: &str, data: Option<&[u8]>) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO logos (url, data, fetched_at) VALUES (?1, ?2, unixepoch())",
            params![url, data],
        )?;
        Ok(())
    }

    pub fn logo(&self, url: &str) -> Result<Option<Vec<u8>>> {
        let data = self
            .conn
            .query_row("SELECT data FROM logos WHERE url = ?1", [url], |r| r.get(0))
            .optional()?;
        Ok(data.flatten())
    }

    /// The URLs of the stored logos larger than `bytes`.
    pub fn logos_over(&self, bytes: usize) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT url FROM logos WHERE length(data) > ?1")?;
        let rows = stmt.query_map([bytes as i64], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Replaces the pictures of stored logos: (URL, new picture).
    pub fn replace_logos(&mut self, logos: &[(String, Vec<u8>)]) -> Result<()> {
        let tx = self.conn.transaction()?;
        for (url, data) in logos {
            tx.execute(
                "UPDATE logos SET data = ?2 WHERE url = ?1",
                params![url, data],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Gives the space of deleted data back to the disk.
    pub fn compact(&self) -> Result<()> {
        self.conn.execute_batch("VACUUM")?;
        // The file itself shrinks when the write-ahead log is merged into it.
        self.conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    // ---------- Favourites ----------

    /// The aspect ratio chosen for the channel with this first URL.
    pub fn channel_aspect(&self, url: &str) -> Option<String> {
        self.conn
            .query_row(
                "SELECT aspect FROM channel_aspects WHERE url = ?1",
                [url],
                |r| r.get(0),
            )
            .ok()
    }

    /// Remembers the aspect ratio of a channel; `None` forgets it.
    pub fn set_channel_aspect(&self, url: &str, aspect: Option<&str>) -> Result<()> {
        match aspect {
            Some(aspect) => self.conn.execute(
                "INSERT INTO channel_aspects (url, aspect) VALUES (?1, ?2)
                 ON CONFLICT(url) DO UPDATE SET aspect = excluded.aspect",
                params![url, aspect],
            )?,
            None => self
                .conn
                .execute("DELETE FROM channel_aspects WHERE url = ?1", [url])?,
        };
        Ok(())
    }

    /// The hidden channels, the last one hidden first.
    pub fn hidden_channels(&self) -> Result<Vec<HiddenChannel>> {
        let mut stmt = self
            .conn
            .prepare("SELECT kind, url, name, list FROM hidden_channels ORDER BY rowid DESC")?;
        let rows = stmt.query_map([], |r| {
            Ok(HiddenChannel {
                kind: if r.get::<_, String>(0)? == Kind::Radio.as_str() {
                    Kind::Radio
                } else {
                    Kind::Tv
                },
                url: r.get(1)?,
                name: r.get(2)?,
                list: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn hide_channel(&self, c: &HiddenChannel) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO hidden_channels (kind, url, name, list)
             VALUES (?1, ?2, ?3, ?4)",
            params![c.kind.as_str(), c.url, c.name, c.list],
        )?;
        Ok(())
    }

    pub fn unhide_channel(&self, kind: Kind, url: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM hidden_channels WHERE kind = ?1 AND url = ?2",
            [kind.as_str(), url],
        )?;
        Ok(())
    }

    pub fn unhide_all_channels(&self) -> Result<()> {
        self.conn.execute("DELETE FROM hidden_channels", [])?;
        Ok(())
    }

    /// The favourites of one kind: (first URL, name).
    pub fn favourites(&self, kind: Kind) -> Result<Vec<(String, String)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT url, name FROM favourites WHERE kind = ?1 ORDER BY added_at, rowid")?;
        let rows = stmt.query_map([kind.as_str()], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Adds or removes a favourite (identified by its first URL; removing also
    /// drops entries with the same name, which matched it by name).
    pub fn set_favourite(&self, kind: Kind, url: &str, name: &str, on: bool) -> Result<()> {
        if on {
            self.conn.execute(
                "INSERT INTO favourites (kind, url, name) VALUES (?1, ?2, ?3)
                 ON CONFLICT(kind, url) DO UPDATE SET name = excluded.name",
                params![kind.as_str(), url, name],
            )?;
        } else {
            self.conn.execute(
                "DELETE FROM favourites WHERE kind = ?1 AND (url = ?2 OR name = ?3)",
                params![kind.as_str(), url, name],
            )?;
        }
        Ok(())
    }

    // ---------- Recordings ----------

    /// Stores a new recording and returns its id.
    pub fn add_recording(&self, r: &Recording) -> Result<i64> {
        Ok(self.conn.query_row(
            "INSERT INTO recordings
                 (title, channel, kind, urls, referrer, user_agent, start, stop, repeat, status, files, error)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             RETURNING id",
            params![
                r.title,
                r.channel,
                r.kind.as_str(),
                serde_json::to_string(&r.urls).unwrap(),
                r.http.referrer,
                r.http.user_agent,
                r.start,
                r.stop,
                r.repeat.as_str(),
                r.status.as_str(),
                serde_json::to_string(&r.files).unwrap(),
                r.error,
            ],
            |row| row.get(0),
        )?)
    }

    /// Saves only the files of a running recording. The status is left alone:
    /// the caller may hold a copy of the row from before the recording started.
    pub fn set_recording_files(&self, id: i64, files: &[String]) -> Result<()> {
        self.conn.execute(
            "UPDATE recordings SET files = ?2 WHERE id = ?1",
            params![id, serde_json::to_string(files).unwrap()],
        )?;
        Ok(())
    }

    /// Saves every field of an existing recording. Returns `false` if it no
    /// longer exists.
    pub fn update_recording(&self, r: &Recording) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE recordings SET title = ?2, channel = ?3, kind = ?4, urls = ?5,
                 referrer = ?6, user_agent = ?7, start = ?8, stop = ?9, repeat = ?10,
                 status = ?11, files = ?12, error = ?13
             WHERE id = ?1",
            params![
                r.id,
                r.title,
                r.channel,
                r.kind.as_str(),
                serde_json::to_string(&r.urls).unwrap(),
                r.http.referrer,
                r.http.user_agent,
                r.start,
                r.stop,
                r.repeat.as_str(),
                r.status.as_str(),
                serde_json::to_string(&r.files).unwrap(),
                r.error,
            ],
        )?;
        Ok(n > 0)
    }

    pub fn delete_recording(&self, id: i64) -> Result<bool> {
        Ok(self
            .conn
            .execute("DELETE FROM recordings WHERE id = ?1", [id])?
            > 0)
    }

    pub fn recording(&self, id: i64) -> Result<Option<Recording>> {
        Ok(self.query_recordings("WHERE id = ?1", [id])?.pop())
    }

    /// Every recording, by start time.
    pub fn recordings(&self) -> Result<Vec<Recording>> {
        self.query_recordings("", [])
    }

    fn query_recordings(
        &self,
        filter: &str,
        args: impl rusqlite::Params,
    ) -> Result<Vec<Recording>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT id, title, channel, kind, urls, referrer, user_agent, start, stop,
                    repeat, status, files, error
             FROM recordings {filter} ORDER BY start, id"
        ))?;
        let rows = stmt.query_map(args, |r| {
            let urls: String = r.get(4)?;
            let files: String = r.get(11)?;
            Ok(Recording {
                id: r.get(0)?,
                title: r.get(1)?,
                channel: r.get(2)?,
                kind: Kind::parse(&r.get::<_, String>(3)?).unwrap_or(Kind::Tv),
                urls: serde_json::from_str(&urls).unwrap_or_default(),
                http: StreamOptions {
                    referrer: r.get(5)?,
                    user_agent: r.get(6)?,
                },
                start: r.get(7)?,
                stop: r.get(8)?,
                repeat: Repeat::parse(&r.get::<_, String>(9)?).unwrap_or_default(),
                status: Status::parse(&r.get::<_, String>(10)?).unwrap_or(Status::Failed),
                files: serde_json::from_str(&files).unwrap_or_default(),
                error: r.get(12)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ---------- Settings ----------

    pub fn setting<T: std::str::FromStr>(&self, key: &str) -> Option<T> {
        self.conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get::<_, String>(0)
            })
            .ok()
            .and_then(|v| v.parse().ok())
    }

    /// Reads one setting without opening the application database: nothing is
    /// created or migrated. For what is needed before the window exists.
    pub fn peek_setting(path: &Path, key: &str) -> Option<String> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
        conn.busy_timeout(std::time::Duration::from_secs(1)).ok()?;
        conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
            r.get(0)
        })
        .ok()
    }

    pub fn set_setting(&self, key: &str, value: impl ToString) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value.to_string()],
        )?;
        Ok(())
    }
}

fn programme_row(r: &rusqlite::Row) -> rusqlite::Result<Programme> {
    Ok(Programme {
        channel: r.get(0)?,
        start: r.get(1)?,
        stop: r.get(2)?,
        title: r.get(3)?,
        desc: r.get(4)?,
    })
}

/// Links a channel from the lists to its id in the guide: first by `tvg-id`,
/// then by the normalised name ("Pro TV HD" ↔ "PRO TV"), unless the two are for
/// different countries: "TV2 (Algeria)" must not get the programme of a TV2
/// from elsewhere.
#[derive(Debug, Default, Clone)]
pub struct EpgIndex {
    ids: HashSet<String>,
    by_name: HashMap<String, Vec<String>>,
}

impl EpgIndex {
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    fn add_name(&mut self, name: String, id: &str) {
        let ids = self.by_name.entry(name).or_default();
        if !ids.iter().any(|i| i == id) {
            ids.push(id.to_owned());
        }
    }

    pub fn resolve(&self, guide_id: Option<&str>, name: &str) -> Option<String> {
        if let Some(id) = guide_id.map(|g| g.trim().to_lowercase()) {
            if self.ids.contains(&id) {
                return Some(id);
            }
            if let Some((base, _)) = id.split_once('@')
                && self.ids.contains(base)
            {
                return Some(base.to_string());
            }
        }
        let country = channel_country(guide_id, name);
        let same_country = |id: &&String| match (&country, id_country(id)) {
            (Some(a), Some(b)) => *a == b,
            _ => true,
        };
        [normalize_name(name), id_name(guide_id.unwrap_or_default())]
            .iter()
            .filter(|key| !key.is_empty())
            .find_map(|key| self.by_name.get(key)?.iter().find(same_country))
            .cloned()
    }
}

fn parse_urls(json: &str) -> Vec<String> {
    serde_json::from_str(json).unwrap_or_default()
}

/// `https://x.ro/lists/Romania.db?v=2` → `Romania`
pub fn name_from_source(source: &str) -> String {
    let path = source.split(['?', '#']).next().unwrap_or(source);
    let (host, path) = match path.split_once("://") {
        Some((_, rest)) => rest.split_once('/').unwrap_or((rest, "")),
        None => ("", path),
    };
    let path = path.trim_end_matches('/');
    if path.is_empty() && !host.is_empty() {
        return host.to_string();
    }
    let last = path.rsplit('/').next().unwrap_or(path);
    let stem = last.rsplit_once('.').map_or(last, |(s, _)| s);
    let stem = stem.replace('_', " ");
    if stem.trim().is_empty() {
        source.to_string()
    } else {
        stem
    }
}

/// A channel's URLs: trimmed, without empty lines or duplicates,
/// in the given order. At least one is required.
fn clean_urls(urls: &[String]) -> Result<Vec<&str>> {
    let mut clean = Vec::new();
    for url in urls.iter().map(|u| u.trim()).filter(|u| !u.is_empty()) {
        if !clean.contains(&url) {
            clean.push(url);
        }
    }
    if clean.is_empty() {
        return Err(Error::Invalid(
            crate::i18n::tr("channel without URL").into(),
        ));
    }
    Ok(clean)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ChannelList {
        let mut tvr = Channel::new(Kind::Tv, "TVR 1", "http://a/1");
        tvr.urls.push("http://b/1".into());
        tvr.logo = Logo::Url("http://logo/tvr1.png".into());
        let mut radio = Channel::new(Kind::Radio, "Radio X", "http://r/x");
        radio.logo = Logo::Embedded(b"\x89PNGx".to_vec());
        ChannelList {
            name: Some("Romania".into()),
            epg_url: None,
            channels: vec![tvr, radio],
        }
    }

    #[test]
    fn subscription_lifecycle() {
        let mut db = Database::open_in_memory().unwrap();
        let id = db
            .add_subscription("http://x/list.db", "http://x/list.db")
            .unwrap();
        assert_eq!(
            db.add_subscription("alt nume", "http://x/list.db").unwrap(),
            id,
            "URL unic"
        );

        assert_eq!(db.replace_channels(id, &sample()).unwrap(), 2);
        let s = &db.subscriptions().unwrap()[0];
        assert_eq!(s.name, "Romania", "the list name replaces the URL");
        assert_eq!((s.tv_count, s.radio_count), (1, 1));
        assert!(s.updated_at.is_some());

        let tv = db.channels(Kind::Tv).unwrap();
        assert_eq!(tv.len(), 1);
        assert_eq!(tv[0].urls, vec!["http://a/1", "http://b/1"]);
        assert_eq!(tv[0].logo, None);
        assert_eq!(
            db.channels(Kind::Radio).unwrap()[0].logo.as_deref(),
            Some(&b"\x89PNGx"[..])
        );

        // A second update does not duplicate the channels.
        db.replace_channels(id, &sample()).unwrap();
        assert_eq!(db.channels(Kind::Tv).unwrap().len(), 1);

        db.set_subscription_enabled(id, false).unwrap();
        assert!(db.channels(Kind::Tv).unwrap().is_empty());

        db.remove_subscription(id).unwrap();
        assert!(db.subscriptions().unwrap().is_empty());
        let n: i64 = db
            .conn
            .query_row("SELECT count(*) FROM channels", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0, "channels are deleted with the subscription");
    }

    #[test]
    fn logo_cache() {
        let mut db = Database::open_in_memory().unwrap();
        let id = db.add_subscription("x", "http://x").unwrap();
        db.replace_channels(id, &sample()).unwrap();
        assert_eq!(
            db.missing_logo_urls().unwrap(),
            vec!["http://logo/tvr1.png"]
        );

        db.store_logo("http://logo/tvr1.png", Some(b"img")).unwrap();
        assert!(db.missing_logo_urls().unwrap().is_empty());
        assert_eq!(
            db.channels(Kind::Tv).unwrap()[0].logo.as_deref(),
            Some(&b"img"[..])
        );

        // Failures are remembered so they are not retried on every start.
        db.store_logo("http://logo/tvr1.png", None).unwrap();
        assert!(db.missing_logo_urls().unwrap().is_empty());
    }

    #[test]
    fn local_list() {
        let db = Database::open_in_memory().unwrap();
        let urls = vec!["http://t/a".into(), "http://backup/a".into()];
        let a = db
            .add_local_channel_urls(Kind::Tv, "Test A", &urls)
            .unwrap();
        db.add_local_channel(Kind::Tv, "Test B", "http://t/b")
            .unwrap();
        let tv = db.channels(Kind::Tv).unwrap();
        assert_eq!(
            tv.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            ["Test A", "Test B"]
        );
        assert_eq!(tv[0].urls, ["http://t/a", "http://backup/a"]);
        assert!(tv.iter().all(|c| c.is_local));
        assert!(db.delete_local_channel(a).unwrap());
        assert_eq!(db.channels(Kind::Tv).unwrap().len(), 1);
        assert_eq!(
            db.export_list(db.local_list_id().unwrap())
                .unwrap()
                .channels
                .len(),
            1
        );
    }

    #[test]
    fn hidden_channels() {
        let db = Database::open_in_memory().unwrap();
        let channel = |kind, url: &str, name: &str| HiddenChannel {
            kind,
            url: url.into(),
            name: name.into(),
            list: "List".into(),
        };
        let a = channel(Kind::Tv, "http://a", "A");
        let b = channel(Kind::Radio, "http://a", "Same address, radio");
        db.hide_channel(&a).unwrap();
        db.hide_channel(&a).unwrap();
        db.hide_channel(&b).unwrap();
        assert_eq!(db.hidden_channels().unwrap(), [b.clone(), a]);
        db.unhide_channel(Kind::Tv, "http://a").unwrap();
        assert_eq!(db.hidden_channels().unwrap(), [b]);
        db.unhide_all_channels().unwrap();
        assert!(db.hidden_channels().unwrap().is_empty());
    }

    #[test]
    fn channel_aspects() {
        let db = Database::open_in_memory().unwrap();
        assert_eq!(db.channel_aspect("http://a"), None);
        db.set_channel_aspect("http://a", Some("16:9")).unwrap();
        db.set_channel_aspect("http://a", Some("4:3")).unwrap();
        assert_eq!(db.channel_aspect("http://a").as_deref(), Some("4:3"));
        assert_eq!(db.channel_aspect("http://b"), None);
        db.set_channel_aspect("http://a", None).unwrap();
        assert_eq!(db.channel_aspect("http://a"), None);
    }

    #[test]
    fn favourites() {
        let db = Database::open_in_memory().unwrap();
        db.set_favourite(Kind::Tv, "http://a", "TVR 1", true)
            .unwrap();
        db.set_favourite(Kind::Tv, "http://b", "Pro TV", true)
            .unwrap();
        db.set_favourite(Kind::Radio, "http://r", "Radio", true)
            .unwrap();
        db.set_favourite(Kind::Tv, "http://a", "TVR 1 HD", true)
            .unwrap(); // renamed
        assert_eq!(
            db.favourites(Kind::Tv).unwrap(),
            [
                ("http://a".to_string(), "TVR 1 HD".to_string()),
                ("http://b".to_string(), "Pro TV".to_string())
            ]
        );
        // Removing a channel whose URL changed: matched by name.
        db.set_favourite(Kind::Tv, "http://new-b", "Pro TV", false)
            .unwrap();
        assert_eq!(db.favourites(Kind::Tv).unwrap().len(), 1);
        assert_eq!(db.favourites(Kind::Radio).unwrap().len(), 1);
    }

    #[test]
    fn recordings_roundtrip() {
        let db = Database::open_in_memory().unwrap();
        let mut r = Recording {
            id: 0,
            title: "Știri".into(),
            channel: "TVR 1".into(),
            kind: Kind::Tv,
            urls: vec!["http://a".into(), "http://b".into()],
            http: StreamOptions {
                referrer: Some("https://ref/".into()),
                user_agent: None,
            },
            start: 200,
            stop: Some(300),
            repeat: Repeat::Weekly,
            status: Status::Scheduled,
            files: Vec::new(),
            error: None,
        };
        r.id = db.add_recording(&r).unwrap();
        let mut manual = r.clone();
        manual.start = 100;
        manual.stop = None;
        manual.repeat = Repeat::Once;
        manual.id = db.add_recording(&manual).unwrap();

        let all = db.recordings().unwrap();
        assert_eq!(all, [manual.clone(), r.clone()], "ordered by start");

        r.status = Status::Done;
        r.files = vec!["/v/a.ts".into(), "/v/a (2).ts".into()];
        r.error = Some("x".into());
        assert!(db.update_recording(&r).unwrap());
        assert_eq!(db.recording(r.id).unwrap().unwrap(), r);
        assert!(db.delete_recording(r.id).unwrap());
        assert!(db.recording(r.id).unwrap().is_none());
        assert!(!db.update_recording(&r).unwrap());
    }

    #[test]
    fn peeking_at_a_setting_creates_nothing() {
        let dir = std::env::temp_dir().join(format!("tvmaxe-peek-{}", std::process::id()));
        let path = dir.join("tvmaxe.db");
        assert_eq!(Database::peek_setting(&path, "k"), None);
        assert!(!dir.exists());

        let db = Database::open(&path).unwrap();
        db.set_setting("k", "ro").unwrap();
        // While the database is open, as when a second instance starts.
        assert_eq!(Database::peek_setting(&path, "k").as_deref(), Some("ro"));
        assert_eq!(Database::peek_setting(&path, "other"), None);
        drop(db);
        assert_eq!(Database::peek_setting(&path, "k").as_deref(), Some("ro"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The scheduler saves the files of a recording it has just started, while
    /// still holding the row read before the start.
    #[test]
    fn saving_the_files_keeps_the_recording_status() {
        let db = Database::open_in_memory().unwrap();
        let urls = ["http://a".to_string()];
        let mut r = Recording::new("TVR 1", Kind::Tv, &urls, &Default::default(), 1, Some(9));
        r.id = db.add_recording(&r).unwrap();
        r.status = Status::Recording;
        assert!(db.update_recording(&r).unwrap());

        r.files = vec!["/v/a.ts".into()];
        db.set_recording_files(r.id, &r.files).unwrap();
        assert_eq!(db.recording(r.id).unwrap().unwrap(), r);
    }

    #[test]
    fn edit_local_channel_only() {
        let mut db = Database::open_in_memory().unwrap();
        let id = db
            .add_local_channel(Kind::Tv, "Vechi", "http://t/a")
            .unwrap();
        let urls: Vec<String> = vec![
            " http://t/b ".into(),
            "".into(),
            "http://t/a".into(),
            "http://t/b".into(),
        ];
        assert!(
            db.update_local_channel(id, Kind::Radio, "Nou", &urls)
                .unwrap()
        );
        assert!(
            db.channels(Kind::Tv).unwrap().is_empty(),
            "tipul s-a schimbat"
        );
        let radio = db.channels(Kind::Radio).unwrap();
        assert_eq!(radio[0].name, "Nou");
        assert_eq!(
            radio[0].urls,
            ["http://t/b", "http://t/a"],
            "given order, no duplicates"
        );
        assert!(
            db.update_local_channel(id, Kind::Radio, "Nou", &["  ".into()])
                .is_err()
        );

        // A subscription channel cannot be edited (the next update would overwrite it).
        let sub = db.add_subscription("Lista", "http://lista/x.m3u").unwrap();
        let list = ChannelList {
            channels: vec![Channel::new(Kind::Tv, "Din listă", "http://s/x")],
            ..Default::default()
        };
        db.replace_channels(sub, &list).unwrap();
        let other = db.channels(Kind::Tv).unwrap()[0].id;
        assert!(
            !db.update_local_channel(other, Kind::Tv, "X", &["http://y".into()])
                .unwrap()
        );
        assert_eq!(db.channels(Kind::Tv).unwrap()[0].name, "Din listă");
    }

    #[test]
    fn local_list_cannot_delete_subscription_channels() {
        let mut db = Database::open_in_memory().unwrap();
        let id = db.add_subscription("x", "http://x").unwrap();
        db.replace_channels(id, &sample()).unwrap();
        let ch = db.channels(Kind::Tv).unwrap()[0].id;
        assert!(!db.delete_local_channel(ch).unwrap());
    }

    #[test]
    fn epg_store_and_lookup() {
        use crate::epg::parse_xmltv;
        let mut db = Database::open_in_memory().unwrap();
        let id = db.add_subscription("x", "http://x").unwrap();
        let mut tvr = Channel::new(Kind::Tv, "TVR 1", "http://a");
        tvr.guide_id = Some("TVR1.ro".into());
        let protv = Channel::new(Kind::Tv, "Pro TV", "http://b");
        let list = ChannelList {
            name: None,
            epg_url: Some("http://epg/ro.xml.gz".into()),
            channels: vec![tvr, protv],
        };
        db.replace_channels(id, &list).unwrap();
        assert_eq!(db.epg_source_urls().unwrap(), ["http://epg/ro.xml.gz"]);

        let wanted = db.epg_wanted().unwrap();
        assert!(wanted.ids.contains("tvr1.ro") && wanted.names.contains("protv"));

        let now = 10_000_000;
        let xml = format!(
            r#"<tv><channel id="ProTV.ro"><display-name>PRO TV HD</display-name></channel>
            <programme start="{a}" stop="{b}" channel="TVR1.ro"><title>Acum</title></programme>
            <programme start="{b}" stop="{c}" channel="TVR1.ro"><title>Urmează</title></programme>
            <programme start="{a}" stop="{c}" channel="ProTV.ro"><title>Știri</title></programme>
            <programme start="{a}" stop="{c}" channel="Altul"><title>Nu</title></programme></tv>"#,
            a = ts(now - 600),
            b = ts(now + 600),
            c = ts(now + 3600)
        );
        let guide = parse_xmltv(xml.as_bytes(), Some(&wanted), None).unwrap();
        assert_eq!(
            db.replace_epg("http://epg/ro.xml.gz", &guide, now).unwrap(),
            3
        );
        // Refreshing does not duplicate.
        db.replace_epg("http://epg/ro.xml.gz", &guide, now).unwrap();
        assert!(db.epg_fetched_at("http://epg/ro.xml.gz").is_some());

        let idx = db.epg_index().unwrap();
        let chans = db.channels(Kind::Tv).unwrap();
        let tvr_key = idx
            .resolve(chans[0].guide_id.as_deref(), &chans[0].name)
            .unwrap();
        let pro_key = idx
            .resolve(chans[1].guide_id.as_deref(), &chans[1].name)
            .unwrap();
        assert_eq!(
            (tvr_key.as_str(), pro_key.as_str()),
            ("tvr1.ro", "protv.ro")
        );

        let (cur, next) = db.epg_now_next(&tvr_key, now).unwrap();
        assert_eq!(cur.unwrap().title, "Acum");
        assert_eq!(next.unwrap().title, "Urmează");
        let current = db.epg_current(now).unwrap();
        assert_eq!(current[&pro_key].title, "Știri");
        assert_eq!(
            db.epg_range(&tvr_key, now - 3600, now + 7200)
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn guide_channels_are_matched_within_the_country() {
        let mut idx = EpgIndex::default();
        for id in ["antena.1.ro", "cinemax.ro", "tv2.ro", "tv2.hu", "digi24.tv"] {
            idx.ids.insert(id.into());
            idx.add_name(id_name(id), id);
        }
        idx.add_name("digi24".into(), "digi24.tv");
        for (id, name, expected) in [
            (
                Some("Antena1.ro@HD"),
                "Antena 1 (Romania) HD (1440p)",
                Some("antena.1.ro"),
            ),
            (None, "Antena 1", Some("antena.1.ro")),
            (
                Some("Cinemax.cz@Romania"),
                "Cinemax (Czech Republic) Romania",
                Some("cinemax.ro"),
            ),
            (Some("Cinemax.cz@SD"), "Cinemax", None),
            (Some("TV2.dz@SD"), "TV2 (Algeria) (1080p)", None),
            (Some("TV2.hu@SD"), "TV2", Some("tv2.hu")),
            (Some("Digi24.ro"), "Digi 24", Some("digi24.tv")),
            (Some("x"), "Altceva", None),
        ] {
            assert_eq!(idx.resolve(id, name).as_deref(), expected, "{id:?} {name}");
        }
    }

    #[test]
    fn removed_guide_sources_are_forgotten() {
        let mut db = Database::open_in_memory().unwrap();
        let guide = |channel: &str| Guide {
            channels: Vec::new(),
            programmes: vec![Programme {
                channel: channel.into(),
                start: 100,
                stop: 200,
                title: "t".into(),
                desc: None,
            }],
        };
        db.replace_epg("http://a", &guide("a.ro"), 150).unwrap();
        db.replace_epg("http://b", &guide("b.ro"), 150).unwrap();
        let keep = ["http://b".to_string()];
        assert!(db.retain_epg_sources(&keep).unwrap());
        assert!(!db.retain_epg_sources(&keep).unwrap(), "nothing left to do");
        let now: Vec<String> = db.epg_current(150).unwrap().into_keys().collect();
        assert_eq!(now, ["b.ro"]);
        assert!(db.epg_fetched_at("http://a").is_none());
    }

    /// Unix → XMLTV format in UTC.
    fn ts(t: i64) -> String {
        let (days, rem) = (t.div_euclid(86400), t.rem_euclid(86400));
        // civil_from_days (Hinnant)
        let z = days + 719468;
        let era = z.div_euclid(146097);
        let doe = z - era * 146097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + i64::from(m <= 2);
        format!(
            "{y:04}{m:02}{d:02}{:02}{:02}{:02} +0000",
            rem / 3600,
            rem / 60 % 60,
            rem % 60
        )
    }

    #[test]
    fn http_options_and_feed_suffix() {
        let mut db = Database::open_in_memory().unwrap();
        let id = db.add_subscription("x", "http://x").unwrap();
        let mut ch = Channel::new(Kind::Tv, "Disney Channel (Romania)", "http://d");
        ch.guide_id = Some("DisneyChannel.ro@SD".into());
        ch.http.referrer = Some("https://ref/".into());
        ch.http.user_agent = Some("UA/1".into());
        ch.logo = Logo::Url("http://logo/d.png".into());
        let list = ChannelList {
            channels: vec![ch.clone()],
            ..Default::default()
        };
        db.replace_channels(id, &list).unwrap();
        let s = &db.channels(Kind::Tv).unwrap()[0];
        assert_eq!(s.http, ch.http);
        assert_eq!(s.logo_url.as_deref(), Some("http://logo/d.png"));
        assert!(!s.logo_failed);
        db.store_logo("http://logo/d.png", None).unwrap();
        assert!(db.channels(Kind::Tv).unwrap()[0].logo_failed);
        assert_eq!(db.export_list(id).unwrap().channels[0].http, ch.http);

        let w = db.epg_wanted().unwrap();
        assert!(w.ids.contains("disneychannel.ro") && w.ids.contains("disneychannel.ro@sd"));
        let guide = crate::epg::parse_xmltv(
            br#"<tv><programme start="20261014200000 +0000" stop="20261014210000 +0000" channel="DisneyChannel.ro"><title>Desene</title></programme></tv>"#,
            Some(&w),
            None,
        )
        .unwrap();
        db.replace_epg("g", &guide, 0).unwrap();
        let idx = db.epg_index().unwrap();
        assert_eq!(
            idx.resolve(s.guide_id.as_deref(), &s.name).as_deref(),
            Some("disneychannel.ro")
        );
    }

    #[test]
    fn migrates_v1_database() {
        let p = std::env::temp_dir().join(format!("tvmaxe-v1-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&p);
        {
            let c = Connection::open(&p).unwrap();
            c.execute_batch(&format!("{SCHEMA} PRAGMA user_version = 1;"))
                .unwrap();
            c.execute(
                "INSERT INTO subscriptions (name, url) VALUES ('veche', 'http://v')",
                [],
            )
            .unwrap();
        }
        let db = Database::open(&p).unwrap();
        assert_eq!(
            db.subscriptions().unwrap()[0].name,
            "veche",
            "the data stays"
        );
        assert!(
            db.epg_source_urls().unwrap().is_empty(),
            "the EPG tables exist"
        );
        let v: i64 = db
            .conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(v, SCHEMA_VERSION);
        drop(db);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
        }
    }

    #[test]
    fn migration_starts_with_an_empty_tv_guide() {
        let p = std::env::temp_dir().join(format!("tvmaxe-v5-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&p);
        {
            let c = Connection::open(&p).unwrap();
            c.execute_batch(&format!(
                "{SCHEMA} {SCHEMA_V2} {SCHEMA_V3} {SCHEMA_V4} {SCHEMA_V5} PRAGMA user_version = 5;
                 INSERT INTO subscriptions (id, name, url, epg_url) VALUES (1, 'x', 'http://x', 'http://epg');
                 INSERT INTO channels (subscription_id, kind, position, name, urls, guide_id)
                     VALUES (1, 'tv', 0, 'TVR 1', '[\"http://a/1\"]', 'TVR1.ro');
                 INSERT INTO epg_programmes (source, channel, start, stop, title)
                     VALUES ('http://epg', 'tvr1.ro', 1, 2, 'Acum');
                 INSERT INTO settings VALUES ('pref.epg_urls', 'http://epg');
                 INSERT INTO settings VALUES ('volume', '70');"
            ))
            .unwrap();
        }
        let db = Database::open(&p).unwrap();
        let tv = db.channels(Kind::Tv).unwrap();
        assert_eq!(
            (tv.len(), tv[0].name.as_str()),
            (1, "TVR 1"),
            "channels stay"
        );
        assert_eq!(
            db.setting::<f64>("volume"),
            Some(70.0),
            "other settings stay"
        );
        assert_eq!(db.setting::<String>("pref.epg_urls"), None);
        assert!(db.epg_source_urls().unwrap().is_empty());
        assert!(
            db.epg_index().unwrap().is_empty(),
            "old programmes are gone"
        );
        drop(db);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
        }
    }

    #[test]
    fn names_from_source() {
        assert_eq!(name_from_source("https://x.ro/l/Romania.db?v=2"), "Romania");
        assert_eq!(name_from_source("/home/u/United_Kingdom"), "United Kingdom");
        assert_eq!(name_from_source("https://x.ro/"), "x.ro");
    }

    #[test]
    fn settings() {
        let db = Database::open_in_memory().unwrap();
        assert_eq!(db.setting::<f64>("volume"), None);
        db.set_setting("volume", 75.5).unwrap();
        db.set_setting("volume", 80).unwrap();
        assert_eq!(db.setting::<f64>("volume"), Some(80.0));
    }
}
