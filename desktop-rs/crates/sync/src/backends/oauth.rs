// SPDX-License-Identifier: AGPL-3.0-or-later
//! `OAuthPkce` and `DesktopOAuth`: signing in on the provider's own page in the browser, which then comes back to an
//! address on this computer. The tokens are kept with the other secrets.

use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aws_lc_rs::{digest, rand};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use blossom_library::op::now_ms;
use blossom_store::Secrets;
use reqwest::blocking::RequestBuilder;
use reqwest::{StatusCode, Url};
use serde::{Deserialize, Serialize};

use super::TIME;
use crate::{Error, Result, other};

/// Dropbox only comes back to the address that is registered with it.
pub const DROPBOX_PORT: u16 = 53682;
pub const DROPBOX_PATH: &str = "/dropbox";
/// How long someone has to sign in.
const PATIENCE: Duration = Duration::from_secs(300);
const PAGE: &str = "<!doctype html><meta charset=utf-8><title>blossom</title><body style=\"font-family:sans-serif;padding:3em\"><h2>You're signed in.</h2><p>You can close this tab and return to blossom.</p>";

/// A provider, and what blossom is called there.
pub struct Client {
    pub id: String,
    /// Google gives one to desktop apps too.
    pub secret: Option<String>,
    pub authorize: String,
    pub token: String,
    pub scope: Option<&'static str>,
}

impl Client {
    pub fn google_drive(id: &str, secret: &str) -> Self {
        Self {
            id: id.into(),
            secret: Some(secret.into()),
            authorize: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: "https://oauth2.googleapis.com/token".into(),
            scope: Some("https://www.googleapis.com/auth/drive.appdata"),
        }
    }

    pub fn dropbox(key: &str) -> Self {
        Self { id: key.into(), secret: None, authorize: "https://www.dropbox.com/oauth2/authorize".into(), token: "https://api.dropboxapi.com/oauth2/token".into(), scope: None }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    pub access: String,
    pub refresh: Option<String>,
    pub expires_at_ms: i64,
}

/// Proves that who trades the code in is who asked for it.
struct Pkce {
    verifier: String,
    challenge: String,
}

fn random(bytes: usize) -> String {
    let mut random = vec![0; bytes];
    rand::fill(&mut random).expect("the system's random numbers");
    URL_SAFE_NO_PAD.encode(random)
}

impl Pkce {
    fn new() -> Self {
        let verifier = random(48);
        let challenge = URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, verifier.as_bytes()));
        Self { verifier, challenge }
    }
}

pub struct OAuth {
    client: Client,
    secrets: Arc<Secrets>,
    name: String,
    http: reqwest::blocking::Client,
    renewing: Mutex<()>,
}

impl OAuth {
    pub fn new(client: Client, secrets: Arc<Secrets>, name: &str, http: reqwest::blocking::Client) -> Self {
        Self { client, secrets, name: format!("oauth.{name}"), http, renewing: Mutex::default() }
    }

    pub fn http(&self) -> &reqwest::blocking::Client {
        &self.http
    }

    pub fn tokens(&self) -> Option<Tokens> {
        serde_json::from_str(&self.secrets.get(&self.name)?).ok()
    }

    pub fn keep(&self, tokens: &Tokens) -> Result<()> {
        Ok(self.secrets.put(&self.name, &serde_json::to_string(tokens).map_err(other)?)?)
    }

    fn page(&self, pkce: &Pkce, redirect: &str, state: &str) -> Result<String> {
        let mut url = Url::parse(&self.client.authorize).map_err(other)?;
        let mut ask = url.query_pairs_mut();
        ask.extend_pairs([("client_id", self.client.id.as_str()), ("redirect_uri", redirect), ("response_type", "code"), ("code_challenge", &pkce.challenge)]);
        ask.extend_pairs([("code_challenge_method", "S256"), ("state", state)]);
        if let Some(scope) = self.client.scope {
            ask.append_pair("scope", scope);
        }
        // Google and Dropbox each have their own name for staying signed in, and ignore the other's.
        ask.extend_pairs([("access_type", "offline"), ("token_access_type", "offline")]);
        drop(ask);
        Ok(url.into())
    }

    /// Opens the provider's page and waits until it comes back.
    pub fn sign_in(&self, browse: &dyn Fn(String), port: u16, path: &str) -> Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let redirect = format!("http://127.0.0.1:{}{path}", listener.local_addr()?.port());
        let (pkce, state) = (Pkce::new(), random(16));
        browse(self.page(&pkce, &redirect, &state)?);
        let code = wait_for_code(&listener, path, &state, PATIENCE)?;
        let answer = [("grant_type", "authorization_code"), ("code", &code), ("code_verifier", &pkce.verifier), ("redirect_uri", &redirect)];
        self.keep(&self.ask_for_tokens(&answer)?)
    }

    fn ask_for_tokens(&self, fields: &[(&str, &str)]) -> Result<Tokens> {
        #[derive(Deserialize)]
        struct Answer {
            access_token: Option<String>,
            refresh_token: Option<String>,
            expires_in: Option<i64>,
        }
        let own = [Some(("client_id", self.client.id.as_str())), self.client.secret.as_deref().map(|secret| ("client_secret", secret))];
        let form: Vec<(&str, &str)> = fields.iter().copied().chain(own.into_iter().flatten()).collect();
        let response = self.http.post(&self.client.token).timeout(TIME).form(&form).send()?;
        match response.status() {
            StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED => return Err(Error::SignIn),
            status if !status.is_success() => return Err(Error::Other(format!("token endpoint HTTP {}", status.as_u16()))),
            _ => {}
        }
        let answer: Answer = serde_json::from_slice(&response.bytes()?).map_err(other)?;
        let access = answer.access_token.ok_or_else(|| Error::Other("no access token".into()))?;
        Ok(Tokens { access, refresh: answer.refresh_token, expires_at_ms: now_ms() + answer.expires_in.unwrap_or(3600) * 1000 })
    }

    fn renew(&self, stale: &Tokens) -> Result<Tokens> {
        let _one_at_a_time = self.renewing.lock().unwrap();
        // Someone else may have done it in the meantime.
        if let Some(tokens) = self.tokens().filter(|tokens| tokens.access != stale.access) {
            return Ok(tokens);
        }
        let refresh = stale.refresh.as_deref().ok_or(Error::SignIn)?;
        let renewed = self.ask_for_tokens(&[("grant_type", "refresh_token"), ("refresh_token", refresh)]);
        if renewed == Err(Error::SignIn) {
            // Taken back. Without the tokens, choosing the service again leads to its page.
            self.secrets.remove(&self.name)?;
        }
        let mut tokens = renewed?;
        tokens.refresh.get_or_insert_with(|| refresh.into());
        self.keep(&tokens)?;
        Ok(tokens)
    }

    /// Sends a request with a valid token. If that is refused, once more with a new one.
    pub fn send(&self, request: impl Fn() -> RequestBuilder) -> Result<(StatusCode, Vec<u8>)> {
        let send = |tokens: &Tokens| {
            let response = request().timeout(TIME).bearer_auth(&tokens.access).send()?;
            Ok::<_, Error>((response.status(), response.bytes()?.into()))
        };
        let mut tokens = self.tokens().ok_or(Error::SignIn)?;
        if tokens.expires_at_ms < now_ms() + 60_000 {
            tokens = self.renew(&tokens)?;
        }
        let first = send(&tokens)?;
        if first.0 != StatusCode::UNAUTHORIZED {
            return Ok(first);
        }
        let second = send(&self.renew(&tokens)?)?;
        if second.0 == StatusCode::UNAUTHORIZED { Err(Error::SignIn) } else { Ok(second) }
    }
}

/// Waits for the browser to come back with the code for `state`.
fn wait_for_code(listener: &TcpListener, path: &str, state: &str, patience: Duration) -> Result<String> {
    let until = Instant::now() + patience;
    listener.set_nonblocking(true)?;
    while Instant::now() < until {
        match listener.accept() {
            Ok((stream, _)) => {
                // Browsers ask for an icon too, and open connections they don't use.
                if let Ok(Some(query)) = answer(stream, path, state) {
                    return query.ok_or(Error::SignIn);
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e.into()),
        }
    }
    Err(Error::SignIn)
}

/// Some if this was the provider coming back, with the code unless the user declined.
fn answer(stream: TcpStream, path: &str, state: &str) -> std::io::Result<Option<Option<String>>> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut lines = BufReader::new(&stream).lines();
    let first = lines.next().transpose()?.unwrap_or_default();
    while lines.next().transpose()?.is_some_and(|line| !line.is_empty()) {}
    let asked = first.split(' ').nth(1).and_then(|asked| Url::parse("http://127.0.0.1").ok()?.join(asked).ok());
    let value = |name: &str| asked.as_ref()?.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned());
    let ours = asked.as_ref().is_some_and(|asked| asked.path() == path) && value("state").as_deref() == Some(state);
    let (status, page) = if ours { ("200 OK", PAGE) } else { ("404 Not Found", "") };
    write!(&stream, "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len())?;
    Ok(ours.then(|| value("code")))
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;
    use crate::testing::{Folder, Reply, client, serve};

    pub fn get(address: &str) -> String {
        let url = Url::parse(address).unwrap();
        let mut stream = TcpStream::connect((url.host_str().unwrap(), url.port().unwrap())).unwrap();
        write!(stream, "GET {}?{} HTTP/1.1\r\nHost: x\r\n\r\n", url.path(), url.query().unwrap_or_default()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    fn oauth(base: &str, folder: &Folder) -> OAuth {
        let provider = Client { id: "client-1".into(), secret: Some("secret-1".into()), authorize: format!("{base}/auth"), token: format!("{base}/token"), scope: Some("https://www.googleapis.com/auth/drive.appdata") };
        OAuth::new(provider, Secrets::in_file(folder.0.join("secrets")).into(), "gdrive", client())
    }

    #[test]
    fn signing_in_goes_through_the_browser_and_back() {
        let folder = Folder::new();
        let base = serve(|request| {
            let form = String::from_utf8(request.body).unwrap();
            assert!(form.starts_with("grant_type=authorization_code&code=the-code&code_verifier=") && form.contains("client_secret=secret-1"), "{form}");
            Reply::json(r#"{"access_token":"a","refresh_token":"r","expires_in":3600,"token_type":"Bearer"}"#)
        });
        let browse = |page: String| {
            let page = Url::parse(&page).unwrap();
            let asked = |name: &str| page.query_pairs().find(|(key, _)| key == name).unwrap().1.into_owned();
            assert_eq!([asked("code_challenge_method"), asked("response_type"), asked("access_type"), asked("client_id")], ["S256", "code", "offline", "client-1"]);
            assert_eq!((asked("scope").as_str(), asked("code_challenge").len()), ("https://www.googleapis.com/auth/drive.appdata", 43));
            let (redirect, state) = (asked("redirect_uri"), asked("state"));
            std::thread::spawn(move || {
                assert!(get(&format!("{redirect}favicon.ico")).starts_with("HTTP/1.1 404"));
                assert!(get(&format!("{redirect}?state=other&code=stolen")).starts_with("HTTP/1.1 404"));
                assert!(get(&format!("{redirect}?state={state}&code=the-code")).contains("You're signed in."));
            });
        };
        let oauth = oauth(&base, &folder);
        oauth.sign_in(&browse, 0, "/").unwrap();
        let tokens = oauth.tokens().unwrap();
        assert_eq!((tokens.access.as_str(), tokens.refresh.as_deref()), ("a", Some("r")));
        assert!((3_500_000..=3_600_000).contains(&(tokens.expires_at_ms - now_ms())));
        // Who declines comes back without a code.
        let decline = |page: String| {
            let state = page.split("state=").nth(1).unwrap().split('&').next().unwrap().to_owned();
            let redirect = Url::parse(&page).unwrap().query_pairs().find(|(key, _)| key == "redirect_uri").unwrap().1.into_owned();
            std::thread::spawn(move || get(&format!("{redirect}?state={state}&error=access_denied")));
        };
        assert_eq!(oauth.sign_in(&decline, 0, "/"), Err(Error::SignIn));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        assert_eq!(wait_for_code(&listener, "/", "s", Duration::from_millis(150)), Err(Error::SignIn));
    }

    #[test]
    fn a_revoked_sign_in_has_to_be_done_again() {
        let folder = Folder::new();
        let oauth = oauth(&serve(|_| Reply::status(400)), &folder);
        let ask = || oauth.http().get("http://127.0.0.1:1/");
        assert_eq!(oauth.send(ask), Err(Error::SignIn), "never signed in");
        for refresh in [Some("r".to_owned()), None] {
            oauth.keep(&Tokens { access: "old".into(), refresh, expires_at_ms: 0 }).unwrap();
            assert_eq!(oauth.send(ask), Err(Error::SignIn));
        }
        oauth.keep(&Tokens { access: "old".into(), refresh: Some("r".into()), expires_at_ms: 0 }).unwrap();
        assert!(oauth.send(ask).is_err() && oauth.tokens().is_none());
        assert_eq!(serde_json::to_string(&Tokens { access: "a".into(), refresh: None, expires_at_ms: 5 }).unwrap(), r#"{"access":"a","refresh":null,"expiresAtMs":5}"#);
    }

    #[test]
    fn the_challenge_is_that_of_the_specification() {
        // RFC 7636, appendix B.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, verifier.as_bytes())), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!(Pkce::new().verifier.len(), 64);
    }
}
