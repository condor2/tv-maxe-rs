//! Updating and showing the TV guide.

use super::{MainWindow, hhmm};
use crate::dialogs;
use gtk::prelude::*;
use gtk::{gio, glib};
use std::rc::Rc;
use tvmaxe_core::epg::Programme;
use tvmaxe_core::formats::xtream::mask_password;
use tvmaxe_core::i18n::{fill, tr};
use tvmaxe_core::net;
use tvmaxe_core::recording::{Recording, Status};

/// A guide is downloaded again after this time.
const MAX_AGE_SECS: i64 = 12 * 3600;

/// Margins around a recorded programme: broadcasts rarely start and end on time.
const EARLY_SECS: i64 = 2 * 60;
const LATE_SECS: i64 = 5 * 60;

impl MainWindow {
    /// Downloads the guides declared by the lists or added in Preferences.
    /// Without `force`, only the ones older than 12 hours; with it, all of them:
    /// only the channels known at download time are kept, so a new list needs
    /// its programmes extracted again.
    pub fn refresh_epg(self: &Rc<Self>, force: bool) {
        if self.epg_running.get() {
            if force {
                self.epg_again.set(true);
            }
            return;
        }
        let mut urls = self.db.borrow().epg_source_urls().unwrap_or_default();
        for u in &self.settings.borrow().extra_epg_urls {
            if !urls.contains(u) {
                urls.push(u.clone());
            }
        }
        let removed = self.db.borrow_mut().retain_epg_sources(&urls);
        if removed.unwrap_or(false) {
            self.epg_changed();
        }
        let now = net::unix_now();
        urls.retain(|u| {
            force
                || self
                    .db
                    .borrow()
                    .epg_fetched_at(u)
                    .is_none_or(|t| now - t > MAX_AGE_SECS)
        });
        if urls.is_empty() {
            return;
        }
        self.epg_running.set(true);
        let this = self.clone();
        glib::spawn_future_local(async move {
            this.begin_busy();
            let total = urls.len();
            let mut failed = Vec::new();
            for (i, url) in urls.into_iter().enumerate() {
                this.list_status.set_label(&fill(
                    tr("Downloading the TV guide (%1/%2)…"),
                    &[&(i + 1), &total],
                ));
                let path = this.db_path.clone();
                let u = url.clone();
                let error = match gio::spawn_blocking(move || net::update_epg(&path, &u)).await {
                    Ok(Ok(_)) => continue,
                    Ok(Err(e)) => e.to_string(),
                    Err(_) => tr("internal error").to_string(),
                };
                // The guide of an Xtream account has the password in its address.
                failed.push(format!("{}: {error}", mask_password(&url)));
            }
            this.end_busy();
            this.epg_changed();
            if !failed.is_empty() && !this.player.is_active() {
                this.set_status(&fill(tr("TV guide unavailable: %1"), &[&failed.join("; ")]));
            }
            this.epg_running.set(false);
            if this.epg_again.take() {
                this.refresh_epg(true);
            }
        });
    }

    /// Links the channels to the new guide and shows it.
    fn epg_changed(&self) {
        let index = self.db.borrow().epg_index().unwrap_or_default();
        *self.epg_index.borrow_mut() = index;
        self.reload();
        self.retarget_current_epg();
    }

    /// After a guide update, the current channel may now have a key.
    fn retarget_current_epg(&self) {
        let found = {
            let cur = self.current.borrow();
            cur.as_ref().and_then(|c| {
                let url = c.urls.first()?;
                [&self.tv, &self.radio]
                    .iter()
                    .find_map(|l| l.epg_key_for_url(url))
            })
        };
        if let Some(c) = self.current.borrow_mut().as_mut() {
            c.epg_key = found;
        }
        self.update_epg_info();
    }

    /// "Now playing" in the lists + the panel under the video.
    pub fn refresh_epg_view(&self) {
        let current = self
            .db
            .borrow()
            .epg_current(net::unix_now())
            .unwrap_or_default();
        for list in [&self.tv, &self.radio] {
            list.update_now(|key| current.get(key).map(|p| p.title.clone()));
        }
        self.update_epg_info();
    }

    pub fn update_epg_info(&self) {
        self.next_programme.take();
        let key = self
            .current
            .borrow()
            .as_ref()
            .and_then(|c| c.epg_key.clone());
        let Some(key) = key else {
            self.epg_box.set_visible(false);
            return;
        };
        let now = net::unix_now();
        let (cur, next) = self
            .db
            .borrow()
            .epg_now_next(&key, now)
            .unwrap_or((None, None));
        if cur.is_none() && next.is_none() {
            self.epg_box.set_visible(false);
            return;
        }
        match &cur {
            Some(p) => {
                self.epg_now
                    .set_label(&format!("{}–{}  {}", hhmm(p.start), hhmm(p.stop), p.title));
                self.epg_now.set_tooltip_text(p.desc.as_deref());
                self.epg_progress.set_fraction(p.progress(now));
                self.epg_progress.set_visible(true);
            }
            None => {
                self.epg_now.set_label(tr("Now: no programme in the guide"));
                self.epg_now.set_tooltip_text(None);
                self.epg_progress.set_visible(false);
            }
        }
        match &next {
            Some(p) => {
                self.epg_next
                    .set_label(&fill(tr("Next %1  %2"), &[&hhmm(p.start), &p.title]));
                if self.scheduled_recording(p).is_some() {
                    self.epg_next_icon.add_css_class("recording-active");
                    self.epg_next_btn
                        .set_tooltip_text(Some(tr("The recording is scheduled; click to edit it")));
                } else {
                    self.epg_next_icon.remove_css_class("recording-active");
                    self.epg_next_btn
                        .set_tooltip_text(Some(tr("Record this programme…")));
                }
                self.epg_next_btn.set_visible(true);
            }
            None => self.epg_next_btn.set_visible(false),
        }
        self.next_programme.replace(next);
        self.epg_box.set_visible(true);
    }

    /// The recording already scheduled for a programme of the current channel.
    fn scheduled_recording(&self, p: &Programme) -> Option<Recording> {
        let cur = self.current.borrow();
        let c = cur.as_ref()?;
        let recordings = self.db.borrow().recordings().ok()?;
        recordings.into_iter().find(|r| {
            r.status == Status::Scheduled
                && r.channel == c.name
                && r.start <= p.start
                && r.stop.is_some_and(|stop| stop >= p.stop)
        })
    }

    /// A click on the next programme: the form for recording it, filled in, or
    /// for changing the recording if it is already scheduled.
    pub(super) fn record_next_programme(self: &Rc<Self>) {
        let Some(p) = self.next_programme.borrow().clone() else {
            return;
        };
        let rec = self.scheduled_recording(&p).or_else(|| {
            let cur = self.current.borrow();
            let c = cur.as_ref()?;
            let (start, stop) = (p.start - EARLY_SECS, p.stop + LATE_SECS);
            let mut rec = Recording::new(&c.name, c.kind, &c.urls, &c.http, start, Some(stop));
            rec.title = p.title.clone();
            Some(rec)
        });
        if let Some(rec) = rec {
            dialogs::schedule_dialog(self, rec);
        }
    }
}
