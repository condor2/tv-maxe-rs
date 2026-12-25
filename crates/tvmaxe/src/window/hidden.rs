//! Hiding channels: they leave the list (and so zapping) until they are shown
//! again from Channels → Hidden channels.

use super::MainWindow;
use crate::channel_list::row_of;
use gtk::prelude::*;
use tvmaxe_core::HiddenChannel;
use tvmaxe_core::i18n::{fill, tr};

impl MainWindow {
    /// Hides a channel. If it is playing, it goes on playing.
    pub(super) fn hide_channel(&self, id: i64) {
        let Some(obj) = self.item_by_id(id) else {
            return;
        };
        let hidden = {
            let row = row_of(obj.upcast_ref());
            let Some(url) = row.channel.urls.first().cloned() else {
                return;
            };
            HiddenChannel {
                kind: row.channel.kind,
                url,
                name: row.channel.name.clone(),
                list: row.subscription.clone(),
            }
        };
        if let Err(e) = self.db.borrow().hide_channel(&hidden) {
            return self.set_status(&e.to_string());
        }
        self.list(hidden.kind).remove_by_url(&hidden.url);
        self.apply_favourites();
        self.update_list_status();
        self.set_status(&fill(
            tr("“%1” is hidden; bring it back from Channels → Hidden channels…"),
            &[&hidden.name],
        ));
    }

    pub fn unhide_channel(&self, channel: &HiddenChannel) {
        let result = self.db.borrow().unhide_channel(channel.kind, &channel.url);
        self.after_unhide(result);
    }

    pub fn unhide_all_channels(&self) {
        let result = self.db.borrow().unhide_all_channels();
        self.after_unhide(result);
    }

    fn after_unhide(&self, result: tvmaxe_core::Result<()>) {
        match result {
            Ok(()) => self.reload(),
            Err(e) => self.set_status(&e.to_string()),
        }
    }
}
