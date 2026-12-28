// SPDX-License-Identifier: AGPL-3.0-or-later
//! The System Media Transport Controls: media keys, the overlay of the volume keys and the lock screen.

use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs, SystemMediaTransportControls, SystemMediaTransportControlsButton as Button,
    SystemMediaTransportControlsButtonPressedEventArgs, SystemMediaTransportControlsTimelineProperties,
};
use windows::Storage::Streams::RandomAccessStreamReference;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::WinRT::{ISystemMediaTransportControlsInterop, RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::{HSTRING, Ref, Result, factory};

use crate::{Now, Request, Song, Update};

pub type Sender = mpsc::Sender<Update>;
pub type Receiver = mpsc::Receiver<Update>;

pub fn channel() -> (Sender, Receiver) {
    mpsc::channel()
}

/// How often the overlay hears where the song is, if nothing else happens; it moves on by itself in between.
const TIMELINE: Duration = Duration::from_secs(5);

fn span(ms: i64) -> TimeSpan {
    TimeSpan { Duration: ms * 10_000 }
}

fn show_song(controls: &SystemMediaTransportControls, song: Option<&Song>) -> Result<()> {
    let updater = controls.DisplayUpdater()?;
    updater.ClearAll()?;
    if let Some(song) = song {
        updater.SetType(MediaPlaybackType::Music)?;
        let music = updater.MusicProperties()?;
        music.SetTitle(&HSTRING::from(&song.title))?;
        music.SetArtist(&HSTRING::from(song.artists.join(", ")))?;
        music.SetAlbumTitle(&HSTRING::from(song.album.as_deref().unwrap_or_default()))?;
        // Windows loads it by itself, and only from the web.
        if let Some(cover) = song.cover.as_ref().filter(|cover| cover.starts_with("http"))
            && let Ok(uri) = Uri::CreateUri(&HSTRING::from(cover))
        {
            updater.SetThumbnail(&RandomAccessStreamReference::CreateFromUri(&uri)?)?;
        }
    }
    updater.Update()
}

fn show_position(controls: &SystemMediaTransportControls, now: &Now) -> Result<()> {
    let length = span(now.song.as_ref().map_or(0, |song| song.length_ms));
    let line = SystemMediaTransportControlsTimelineProperties::new()?;
    line.SetStartTime(span(0))?;
    line.SetMinSeekTime(span(0))?;
    line.SetPosition(span(now.position_ms))?;
    line.SetMaxSeekTime(length)?;
    line.SetEndTime(length)?;
    controls.UpdateTimelineProperties(&line)
}

pub fn run(window: isize, updates: Receiver, ask: impl Fn(Request) + Send + Sync + 'static) -> Result<()> {
    // SAFETY: this thread is new and stays for as long as the controls are used.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }?;
    let interop: ISystemMediaTransportControlsInterop = factory::<SystemMediaTransportControls, _>()?;
    // SAFETY: Windows checks the handle.
    let controls: SystemMediaTransportControls = unsafe { interop.GetForWindow(HWND(window as _)) }?;
    let ask = Arc::new(ask);
    let press = ask.clone();
    controls.ButtonPressed(&TypedEventHandler::new(move |_, pressed: Ref<SystemMediaTransportControlsButtonPressedEventArgs>| {
        if let Some(pressed) = pressed.as_ref() {
            match pressed.Button()? {
                Button::Play => press(Request::Play),
                Button::Pause | Button::Stop => press(Request::Pause),
                Button::Next => press(Request::Next),
                Button::Previous => press(Request::Previous),
                _ => {}
            }
        }
        Ok(())
    }))?;
    controls.PlaybackPositionChangeRequested(&TypedEventHandler::new(move |_, wanted: Ref<PlaybackPositionChangeRequestedEventArgs>| {
        if let Some(wanted) = wanted.as_ref() {
            ask(Request::SeekTo(wanted.RequestedPlaybackPosition()?.Duration / 10_000));
        }
        Ok(())
    }))?;
    controls.SetIsEnabled(true)?;
    controls.SetIsPlayEnabled(true)?;
    controls.SetIsPauseEnabled(true)?;
    controls.SetIsStopEnabled(true)?;
    controls.SetIsNextEnabled(true)?;
    controls.SetIsPreviousEnabled(true)?;

    let mut now = Now::new(Instant::now());
    let mut told = Instant::now();
    while let Ok(update) = updates.recv() {
        let at = Instant::now();
        let changes = now.update(update, at);
        if changes.song {
            show_song(&controls, now.song.as_ref())?;
        }
        if changes.song || changes.playing {
            controls.SetPlaybackStatus(match (&now.song, now.playing) {
                (None, _) => MediaPlaybackStatus::Stopped,
                (_, true) => MediaPlaybackStatus::Playing,
                (_, false) => MediaPlaybackStatus::Paused,
            })?;
        }
        if changes.song || changes.playing || changes.jumped || (now.playing && at >= told + TIMELINE) {
            show_position(&controls, &now)?;
            told = at;
        }
    }
    // Nothing of a closed window stays in the overlay.
    controls.SetIsEnabled(false)
}

#[cfg(test)]
mod tests {
    use windows::Media::Control::{GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager};
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW};
    use windows::core::w;

    use super::*;

    /// Asks Windows itself what it shows for a window of ours, and has it press the pause key.
    #[test]
    fn windows_shows_the_song_and_its_keys_arrive() {
        // SAFETY: a plain window of a class that Windows has, on this thread, which also takes its messages.
        let window = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("blossom test"), WS_OVERLAPPEDWINDOW, 0, 0, 100, 100, None, None, None, None) }.unwrap();
        let (send, asked) = mpsc::channel();
        let (failed, failure) = mpsc::channel();
        let controls = crate::MediaControls::new(window.0 as isize, move |request| _ = send.send(request), move |e| _ = failed.send(e));
        controls.song(Some(Song { cover: None, ..crate::tests::song() }));
        controls.playback(true, 61_000, 1.0);

        let ours = || -> Result<Option<GlobalSystemMediaTransportControlsSession>> {
            for session in GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.join()?.GetSessions()? {
                if session.TryGetMediaPropertiesAsync()?.join()?.Title()? == "Love Galore" {
                    return Ok(Some(session));
                }
            }
            Ok(None)
        };
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut paused = false;
        while Instant::now() < deadline {
            let mut message = MSG::default();
            // SAFETY: the messages of this thread.
            while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&message) };
            }
            assert_eq!(failure.try_recv().ok(), None);
            if asked.try_recv() == Ok(Request::Pause) {
                return;
            }
            if !paused && let Some(session) = ours().unwrap() {
                let song = session.TryGetMediaPropertiesAsync().unwrap().join().unwrap();
                assert_eq!((song.Artist().unwrap(), song.AlbumTitle().unwrap()), ("SZA, Travis Scott".into(), "Ctrl".into()));
                let line = session.GetTimelineProperties().unwrap();
                assert_eq!((line.Position().unwrap(), line.EndTime().unwrap()), (span(61_000), span(275_000)));
                session.TryPauseAsync().unwrap();
                paused = true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("{}", if paused { "the key didn't arrive" } else { "Windows doesn't show the song" });
    }
}
