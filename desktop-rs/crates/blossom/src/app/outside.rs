// SPDX-License-Identifier: AGPL-3.0-or-later
//! Accounts, what other services are told about what plays, and new versions of the app.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use blossom_integrations::discord::{Presence, Shown};
use blossom_integrations::scrobble::{Item, Queue, Scrobble, Service, Song, should_scrobble};
use blossom_integrations::update::{self, Update};
use blossom_library::op::{PlayEvent, now_ms};
use blossom_shell::model::{self, Account, Destination, Message, Page, Sheet, SignIn};
use blossom_shell::welcome;
use blossom_sources::TrackId;
use blossom_sources::spotify::LIKED_SONGS;
use blossom_ui::theme::Colors;
use blossom_ui::view::View;

use super::{App, Content, Event, Wish};
use crate::accounts::Accounts;
use crate::log;

pub(super) const DISCORD: &str = "integrations.discord";
pub(super) const UPDATE_CHECK: &str = "update.check";
const UPDATE_CHECKED: &str = "update.checkedAt";
const UPDATE_ANSWER: &str = "update.answer";
const SCROBBLES: &str = "scrobble.queue";
const WELCOMED: &str = "ui.onboarded";

#[derive(Default)]
pub(super) struct Outside {
    accounts: Option<Arc<Accounts>>,
    /// Which of them are signed in, once that is known.
    signed_in: Option<model::Accounts>,
    services: BTreeSet<Service>,
    queue: Queue,
    /// A listen is on its way.
    sending: bool,
    /// Those that ended before the services were known.
    early: Vec<Scrobble>,
    /// The song the services were told about, while it plays.
    told: Option<TrackId>,
    presence: Option<Presence>,
    last_fm_token: Option<String>,
    update: Option<Update>,
    /// How much of it is downloaded.
    progress: Option<f32>,
    /// The step the welcome is at.
    welcome: Option<u32>,
}

/// What the threads of this module report.
pub enum News {
    SignedIn(model::Accounts, BTreeSet<Service>),
    /// Whether what was pasted is an account.
    Pasted(Account, bool),
    LastFmPage(Option<(String, String)>),
    /// Who heard about this listen.
    Sent(Item, BTreeSet<Service>),
    Update(Option<Update>),
    Downloaded(f32),
    /// Whether the new version is on its way in.
    Installed(bool),
}

impl App {
    /// Asks something that has to do with accounts, on a thread.
    fn ask_accounts(&self, question: impl FnOnce(&Accounts) -> News + Send + 'static) {
        let Some(accounts) = self.outside.accounts.clone() else { return };
        self.ask(move |_| question(&accounts), Event::Outside);
    }

    pub(super) fn use_accounts(&mut self, accounts: Arc<Accounts>) {
        self.outside.accounts = Some(accounts);
        self.outside.queue = self.preferences.get(SCROBBLES).map(Queue::decode).unwrap_or_default();
        self.read_accounts();
        self.show_on_discord();
        self.look_for_update();
        self.send_scrobbles(Duration::ZERO);
    }

    fn read_accounts(&self) {
        self.ask_accounts(|accounts| News::SignedIn(accounts.signed_in(), accounts.services()));
    }

    pub(super) fn signed_in(&self) -> model::Accounts {
        self.outside.signed_in.clone().unwrap_or_default()
    }

    pub(super) fn news(&mut self, news: News) {
        match news {
            News::SignedIn(accounts, services) => {
                let before = self.outside.signed_in.replace(accounts.clone());
                self.outside.services = services;
                for scrobble in std::mem::take(&mut self.outside.early) {
                    self.queue_scrobble(scrobble);
                }
                // The home page is another one for an account.
                if before.is_some_and(|before| before.youtube_music != accounts.youtube_music) {
                    self.load_home();
                }
            }
            News::Pasted(account, good) => {
                if good {
                    self.read_accounts();
                }
                let page = Destination::SignIn(account);
                if let Some(Content::SignIn(shown)) = self.pages.get_mut(&page) {
                    shown.refused = !good;
                    if good && *self.navigator.current() == page {
                        self.back();
                    }
                }
            }
            News::LastFmPage(None) => {}
            News::LastFmPage(Some((page, token))) => {
                self.outside.last_fm_token = Some(token);
                self.wishes.push(Wish::OpenUrl(page.into()));
            }
            News::Sent(item, to) => {
                self.outside.sending = false;
                let pause = self.outside.queue.sent(&item, &to);
                self.keep_queue();
                self.send_scrobbles(pause);
            }
            News::Update(found) => {
                self.remember_update(found.as_ref());
                self.outside.update = found;
            }
            News::Downloaded(progress) => self.outside.progress = Some(progress),
            News::Installed(true) => self.wishes.push(Wish::Close),
            News::Installed(false) => {
                self.outside.progress = None;
                self.open_update_page();
            }
        }
        self.version += 1;
    }

    pub(super) fn outside_message(&mut self, message: Message) {
        match message {
            Message::SignIn(Account::LastFm) => {
                self.sheet = Some(Sheet::LastFm);
                self.ask_accounts(|accounts| {
                    News::LastFmPage(accounts.start_last_fm().inspect_err(|e| log::line(&format!("could not start signing in: {}", e.0))).ok())
                });
            }
            Message::SignIn(Account::ListenBrainz) => self.sheet = Some(Sheet::Token("".into())),
            Message::SignIn(account) => {
                let page = Destination::SignIn(account);
                self.pages.insert(page.clone(), Content::SignIn(SignIn { account, cookie: "".into(), refused: false }));
                self.go(page);
            }
            Message::SignOut(account) => self.ask_accounts(move |accounts| {
                accounts.sign_out(account);
                News::SignedIn(accounts.signed_in(), accounts.services())
            }),
            Message::Cookie(text) => {
                if let Some(Content::SignIn(page)) = self.pages.get_mut(self.navigator.current()) {
                    (page.cookie, page.refused) = (text.into(), false);
                }
            }
            Message::SaveCookie => {
                if let Some(Content::SignIn(page)) = self.pages.get(self.navigator.current())
                    && !page.cookie.trim().is_empty()
                {
                    let (account, cookie) = (page.account, page.cookie.to_string());
                    self.ask_accounts(move |accounts| News::Pasted(account, accounts.sign_in(account, &cookie)));
                }
            }
            Message::Token(text) => {
                if let Some(Sheet::Token(token)) = &mut self.sheet {
                    *token = text.into();
                }
            }
            Message::SaveToken => {
                if let Some(Sheet::Token(token)) = self.sheet.take_if(|sheet| matches!(sheet, Sheet::Token(token) if !token.trim().is_empty())) {
                    let token = token.to_string();
                    self.ask_accounts(move |accounts| News::Pasted(Account::ListenBrainz, accounts.sign_in(Account::ListenBrainz, &token)));
                }
            }
            Message::LastFmApproved => {
                self.sheet = None;
                if let Some(token) = self.outside.last_fm_token.take() {
                    self.ask_accounts(move |accounts| {
                        if let Err(e) = accounts.finish_last_fm(&token) {
                            log::line(&format!("could not finish signing in: {}", e.0));
                        }
                        News::SignedIn(accounts.signed_in(), accounts.services())
                    });
                }
            }
            Message::ImportLiked => {
                self.import_message(Message::ImportText(LIKED_SONGS.into()));
                self.go(Destination::Import);
            }
            Message::Update => self.install_update(),
            Message::WelcomeNext => self.outside.welcome = self.outside.welcome.map(|step| (step + 1).min(welcome::STEPS - 1)),
            Message::Welcomed(to) => {
                self.outside.welcome = None;
                self.preferences.set(WELCOMED, "true");
                self.save_preferences();
                if let Some(to) = to {
                    self.go(to);
                }
            }
            Message::ShowWelcome => {
                self.preferences.set(WELCOMED, "false");
                self.save_preferences();
                self.outside.welcome = Some(0);
                self.go(Destination::Top(Page::Home));
            }
            _ => return,
        }
        self.version += 1;
    }

    // The welcome

    pub(super) fn greet(&mut self) {
        self.outside.welcome = (self.preferences.get(WELCOMED) != Some("true")).then_some(0);
    }

    pub(super) fn welcome(&self, colors: &Colors) -> Option<View<Message>> {
        self.outside.welcome.map(|step| welcome::welcome(step, self.theme_mode(), colors))
    }

    pub(super) fn welcoming(&self) -> bool {
        self.outside.welcome.is_some()
    }

    // What plays

    /// A listen is over.
    pub(super) fn listened(&mut self, play: &PlayEvent) {
        if should_scrobble(play.track.duration_ms, play.played_ms) {
            let scrobble = Scrobble { track: Song::from(&play.track), started_at: play.started_at };
            if self.outside.signed_in.is_some() { self.queue_scrobble(scrobble) } else { self.outside.early.push(scrobble) }
        }
    }

    fn queue_scrobble(&mut self, scrobble: Scrobble) {
        if !self.outside.services.is_empty() {
            self.outside.queue.add(scrobble, self.outside.services.clone());
            self.keep_queue();
            self.send_scrobbles(Duration::ZERO);
        }
    }

    fn keep_queue(&mut self) {
        match self.outside.queue.encode() {
            Some(waiting) => self.preferences.set(SCROBBLES, waiting),
            None => self.preferences.remove(SCROBBLES),
        }
        self.save_preferences();
    }

    /// Sends the oldest listen, after a while.
    pub(super) fn send_scrobbles(&mut self, wait: Duration) {
        if self.outside.sending || !self.shelves.shown.here.online || self.outside.accounts.is_none() {
            return;
        }
        if let Some(item) = self.outside.queue.next() {
            self.outside.sending = true;
            self.ask_accounts(move |accounts| {
                std::thread::sleep(wait);
                let to = accounts.scrobble(&item);
                News::Sent(item, to)
            });
        }
    }

    /// Tells the services and Discord what plays, if that is something new.
    pub(super) fn tell_others(&mut self) {
        let playing = self.state.current().filter(|_| self.state.playing).cloned();
        if self.outside.told.as_ref() != playing.as_ref().map(|track| &track.id) {
            self.outside.told = playing.as_ref().map(|track| track.id.clone());
            if let Some(track) = playing.filter(|_| !self.outside.services.is_empty() && self.shelves.shown.here.online) {
                let (song, accounts) = (Song::from(&track), self.outside.accounts.clone());
                std::thread::spawn(move || accounts.map(|accounts| accounts.now_playing(&song)));
            }
        }
        let shown = self.state.current().map(|track| Shown { track: track.clone(), playing: self.state.playing, position_ms: self.state.position.ms, at_ms: now_ms() });
        if let Some(presence) = &mut self.outside.presence {
            presence.show(shown);
        }
    }

    pub(super) fn on_discord(&self) -> bool {
        self.preferences.get(DISCORD) == Some("true")
    }

    /// Starts or stops telling Discord, as the setting says.
    pub(super) fn show_on_discord(&mut self) {
        self.outside.presence = self.on_discord().then(Presence::new).flatten();
        self.tell_others();
    }

    // New versions

    pub(super) fn checks_for_updates(&self) -> bool {
        self.preferences.get(UPDATE_CHECK) != Some("false")
    }

    fn look_for_update(&mut self) {
        let Some(build) = update::this_build().filter(|_| self.checks_for_updates()) else { return };
        let last = self.preferences.get(UPDATE_CHECKED).and_then(|at| at.parse::<i64>().ok());
        if last.is_some_and(|at| (0..update::EVERY_MS).contains(&(now_ms() - at))) {
            self.outside.update = self.preferences.get(UPDATE_ANSWER).and_then(|answer| serde_json::from_str(answer).ok());
        } else {
            self.ask_accounts(move |accounts| News::Update(accounts.newer_version(&build)));
        }
    }

    fn remember_update(&mut self, found: Option<&Update>) {
        self.preferences.set(UPDATE_CHECKED, now_ms());
        match found {
            Some(update) => self.preferences.set(UPDATE_ANSWER, serde_json::json!(update)),
            None => self.preferences.remove(UPDATE_ANSWER),
        }
        self.save_preferences();
    }

    fn open_update_page(&mut self) {
        if let Some(update) = self.outside.update.as_ref().filter(|update| update.page_url.starts_with("https://")) {
            self.wishes.push(Wish::OpenUrl(Rc::from(update.page_url.as_str())));
        }
    }

    fn install_update(&mut self) {
        let Some(update) = self.outside.update.clone().filter(|_| self.outside.progress.is_none()) else { return };
        let (Some(installer), Some(_)) = (update::Installer::of_this_copy(), &update.asset_url) else { return self.open_update_page() };
        self.outside.progress = Some(0.0);
        let send = self.send.clone();
        self.ask_accounts(move |accounts| {
            let mut shown = 0;
            let progress = |done: f32| {
                // Each percent once.
                if (done * 100.0) as i32 > shown {
                    shown = (done * 100.0) as i32;
                    send(Event::Outside(News::Downloaded(done)));
                }
            };
            let installed = update::install(&accounts.http, &update, &installer, progress);
            News::Installed(installed.inspect_err(|e| log::line(&format!("could not install the update: {e}"))).is_ok())
        });
    }

    pub(super) fn update_chip(&self, colors: &Colors) -> Option<View<Message>> {
        self.outside.update.as_ref().map(|update| welcome::update(&update.label, self.outside.progress, colors))
    }
}

#[cfg(test)]
mod tests {
    use blossom_shell::model::{Setting, ThemeMode};

    use super::*;
    use crate::app::library::tests::{app, track};

    fn play(n: usize) -> PlayEvent {
        PlayEvent { id: format!("p{n}"), track: blossom_sources::Track { duration_ms: 200_000, ..track(n) }, started_at: n as i64 * 1_000_000, played_ms: 150_000, counted: true, device_id: "d".into() }
    }

    #[test]
    fn listens_wait_until_the_accounts_are_known_and_survive_a_restart() {
        let (mut app, _folder) = app("scrobbles");
        app.listened(&play(1));
        app.listened(&PlayEvent { played_ms: 10_000, ..play(2) });
        app.news(News::SignedIn(model::Accounts { listenbrainz: true, ..Default::default() }, [Service::ListenBrainz].into()));
        app.listened(&play(3));
        let kept = Queue::decode(app.preferences.get(SCROBBLES).unwrap());
        let first = kept.next().unwrap();
        assert_eq!(first.scrobble.started_at, 1_000_000);
        app.news(News::Sent(first, [Service::ListenBrainz].into()));
        app.news(News::Sent(app.outside.queue.next().unwrap(), [Service::ListenBrainz].into()));
        assert_eq!(app.preferences.get(SCROBBLES), None);
        app.news(News::SignedIn(model::Accounts::default(), BTreeSet::new()));
        app.listened(&play(4));
        assert_eq!(app.preferences.get(SCROBBLES), None, "nobody wants to know");
    }

    #[test]
    fn a_wrong_cookie_is_refused_and_a_good_one_leads_back() {
        let (mut app, _folder) = app("sign-in");
        app.message(Message::Go(Page::Settings));
        app.message(Message::SignIn(Account::YoutubeMusic));
        app.message(Message::Cookie("nothing".into()));
        app.message(Message::SaveCookie);
        app.news(News::Pasted(Account::YoutubeMusic, false));
        assert!(matches!(app.pages.get(app.navigator.current()), Some(Content::SignIn(SignIn { refused: true, .. }))));
        app.view();
        app.message(Message::Cookie("SAPISID=x".into()));
        app.news(News::Pasted(Account::YoutubeMusic, true));
        assert_eq!(*app.navigator.current(), Destination::Top(Page::Settings));
        app.message(Message::SignIn(Account::ListenBrainz));
        app.message(Message::Token("t".into()));
        app.view();
        app.message(Message::SaveToken);
        assert_eq!(app.sheet, None);
    }

    #[test]
    fn the_welcome_comes_once_and_leads_where_someone_wants() {
        let (mut app, _folder) = app("welcome");
        app.greet();
        app.view();
        app.message(Message::WelcomeNext);
        app.message(Message::Set(Setting::Theme(ThemeMode::Light)));
        app.view();
        app.message(Message::WelcomeNext);
        app.view();
        app.message(Message::Welcomed(Some(Destination::LocalFiles)));
        assert!(!app.welcoming() && *app.navigator.current() == Destination::LocalFiles);
        app.greet();
        assert!(!app.welcoming());
        app.message(Message::ShowWelcome);
        assert!(app.welcoming());
    }

    #[test]
    fn an_update_is_offered_until_it_is_installed() {
        let (mut app, _folder) = app("update");
        let update = Update { label: "build b".into(), page_url: "https://x/b".into(), asset_url: None, asset_name: None };
        app.news(News::Update(Some(update)));
        assert!(app.update_chip(&app.colors()).is_some() && app.preferences.get(UPDATE_ANSWER).unwrap().contains("build b"));
        app.message(Message::Update);
        assert!(matches!(app.wishes.pop(), Some(Wish::OpenUrl(url)) if &*url == "https://x/b"));
        app.news(News::Downloaded(0.5));
        app.message(Message::Update);
        assert!(app.wishes.is_empty(), "it is under way");
        app.news(News::Installed(true));
        assert!(matches!(app.wishes.pop(), Some(Wish::Close)));
    }
}
