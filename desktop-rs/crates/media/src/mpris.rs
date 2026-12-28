// SPDX-License-Identifier: AGPL-3.0-or-later
//! MPRIS: `org.mpris.MediaPlayer2` on the session bus. <https://specifications.freedesktop.org/mpris-spec/latest/>

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};
use std::time::Instant;

use zbus::object_server::SignalEmitter;
use zbus::{ObjectPath, Variant};

use crate::{Changes, Now, Request, Song, Update};

const NAME: &str = "org.mpris.MediaPlayer2.blossom";
const PATH: &str = "/org/mpris/MediaPlayer2";

#[derive(Default)]
struct Queue {
    updates: VecDeque<Update>,
    waiting: Option<Waker>,
    closed: bool,
}

/// Wakes the one thread that also answers the bus.
pub struct Sender(Arc<Mutex<Queue>>);
pub struct Receiver(Arc<Mutex<Queue>>);

pub fn channel() -> (Sender, Receiver) {
    let queue = Arc::<Mutex<Queue>>::default();
    (Sender(queue.clone()), Receiver(queue))
}

impl Sender {
    pub fn send(&self, update: Update) -> Result<(), ()> {
        let mut queue = self.0.lock().map_err(|_| ())?;
        if queue.closed {
            return Err(());
        }
        queue.updates.push_back(update);
        if let Some(waker) = queue.waiting.take() {
            waker.wake();
        }
        Ok(())
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        if let Ok(mut queue) = self.0.lock() {
            queue.closed = true;
            if let Some(waker) = queue.waiting.take() {
                waker.wake();
            }
        }
    }
}

impl Receiver {
    async fn next(&self) -> Option<Update> {
        std::future::poll_fn(|context| {
            let mut queue = self.0.lock().expect("nothing panics while it is locked");
            if let Some(update) = queue.updates.pop_front() {
                return Poll::Ready(Some(update));
            }
            if queue.closed {
                return Poll::Ready(None);
            }
            queue.waiting = Some(context.waker().clone());
            Poll::Pending
        })
        .await
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        if let Ok(mut queue) = self.0.lock() {
            (queue.closed, queue.updates) = (true, VecDeque::new());
        }
    }
}

struct Root;

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {}

    fn quit(&self) {}

    #[zbus(property)]
    fn can_quit(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn can_raise(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn identity(&self) -> &str {
        "blossom"
    }

    #[zbus(property)]
    fn desktop_entry(&self) -> &str {
        "blossom"
    }

    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }
}

struct Player<F> {
    now: Now,
    ask: F,
}

/// `MprisMetadataMapper.map`: an object path takes letters, digits and underscores.
fn track_path(song: &Song) -> String {
    let id: String = song.id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    format!("/io/github/velosako3/blossom/track/{id}")
}

fn metadata(song: &Song) -> HashMap<&'static str, Variant<'static>> {
    let mut all = HashMap::from([
        ("mpris:trackid", Variant::from(ObjectPath::try_from(track_path(song)).expect("a path"))),
        ("mpris:length", Variant::from(song.length_ms * 1000)),
        ("xesam:title", Variant::from(song.title.clone())),
        ("xesam:artist", Variant::from(song.artists.clone())),
    ]);
    all.extend(song.album.clone().map(|album| ("xesam:album", Variant::from(album))));
    all.extend(song.cover.clone().map(|cover| ("mpris:artUrl", Variant::from(cover))));
    all
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl<F: Fn(Request) + Send + Sync + 'static> Player<F> {
    fn play(&self) {
        (self.ask)(Request::Play);
    }

    fn pause(&self) {
        (self.ask)(Request::Pause);
    }

    fn stop(&self) {
        (self.ask)(Request::Pause);
    }

    fn play_pause(&self) {
        (self.ask)(Request::PlayPause);
    }

    fn next(&self) {
        (self.ask)(Request::Next);
    }

    fn previous(&self) {
        (self.ask)(Request::Previous);
    }

    fn seek(&self, offset: i64) {
        (self.ask)(Request::SeekBy(offset / 1000));
    }

    fn set_position(&self, track_id: ObjectPath<'_>, position: i64) {
        // The song may have changed since it was asked for.
        if let Some(song) = &self.now.song
            && track_path(song) == track_id.as_str()
            && (0..=song.length_ms).contains(&(position / 1000))
        {
            (self.ask)(Request::SeekTo(position / 1000));
        }
    }

    fn open_uri(&self, _uri: &str) {}

    #[zbus(signal)]
    async fn seeked(emitter: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> &str {
        match (&self.now.song, self.now.playing) {
            (None, _) => "Stopped",
            (_, true) => "Playing",
            (_, false) => "Paused",
        }
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<&'static str, Variant<'static>> {
        self.now.song.as_ref().map(metadata).unwrap_or_default()
    }

    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.now.volume.into()
    }

    #[zbus(property)]
    fn set_volume(&mut self, volume: f64) {
        if volume.is_finite() {
            // Those who follow along hear of it as soon as this returns.
            self.now.volume = volume.clamp(0.0, 1.0) as f32;
            (self.ask)(Request::Volume(self.now.volume));
        }
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        self.now.position_ms(Instant::now()) * 1000
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        true
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_control(&self) -> bool {
        true
    }
}

pub fn run<F: Fn(Request) + Send + Sync + 'static>(_window: isize, updates: Receiver, ask: F) -> zbus::Result<()> {
    zbus::block_on(async {
        let player = Player { now: Now::new(Instant::now()), ask };
        let connection = zbus::connection::Builder::session().serve_at(PATH, Root).serve_at(PATH, player).build().await?;
        // A second player has a name of its own.
        if connection.request_name(NAME).await.is_err() {
            connection.request_name(format!("{NAME}.instance{}", std::process::id())).await?;
        }
        let player = connection.object_server().interface::<_, Player<F>>(PATH).await?;
        while let Some(update) = updates.next().await {
            let now = Instant::now();
            let changes = player.get_mut().await.now.update(update, now);
            if changes == Changes::default() {
                continue;
            }
            let (shown, emitter) = (player.get().await, player.signal_emitter());
            if changes.song {
                shown.metadata_changed(emitter).await?;
            }
            if changes.song || changes.playing {
                shown.playback_status_changed(emitter).await?;
            }
            if changes.volume {
                shown.volume_changed(emitter).await?;
            }
            if changes.jumped {
                Player::<F>::seeked(emitter, shown.now.position_ms(now) * 1000).await?;
            }
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `MprisMetadataMapperTest`.
    #[test]
    fn metadata_has_the_names_and_types_of_the_specification() {
        let song = crate::tests::song();
        let all = metadata(&song);
        assert_eq!(all["mpris:trackid"], Variant::from(ObjectPath::try_from("/io/github/velosako3/blossom/track/ytm_abc_123_x").unwrap()));
        assert_eq!(all["mpris:length"], Variant::from(275_000_000_i64));
        assert_eq!(all["xesam:title"], Variant::from("Love Galore"));
        assert_eq!(all["xesam:artist"], Variant::from(vec!["SZA".to_owned(), "Travis Scott".to_owned()]));
        assert_eq!((&all["xesam:album"], &all["mpris:artUrl"]), (&Variant::from("Ctrl"), &Variant::from("https://img/x.jpg")));
        let bare = metadata(&Song { album: None, cover: None, ..song });
        assert!(!bare.contains_key("xesam:album") && !bare.contains_key("mpris:artUrl"));
    }
}
