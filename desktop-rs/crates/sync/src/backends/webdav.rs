// SPDX-License-Identifier: AGPL-3.0-or-later
//! `WebDavBackend`: a folder on Nextcloud, ownCloud or a NAS, with basic sign-in. Folders are walked one level at a time,
//! as many servers refuse to list everything at once, and missing ones are made before a file is written.

use std::collections::{HashSet, VecDeque};
use std::sync::Mutex;

use percent_encoding::percent_decode_str;
use reqwest::blocking::{Client, RequestBuilder};
use reqwest::{Method, StatusCode};
use roxmltree::Document;
use url::Url;

use super::{Backend, TIME};
use crate::{Error, Result, other};

const PROPS: &str = r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/><d:getcontentlength/><d:getetag/><d:getlastmodified/></d:prop></d:propfind>"#;

pub struct WebDav {
    base: Url,
    user: String,
    http: Client,
    password: Box<dyn Fn() -> Option<String> + Send + Sync>,
    /// Folders that are there for certain.
    made: Mutex<HashSet<String>>,
}

impl WebDav {
    pub fn new(address: &str, user: &str, http: Client, password: impl Fn() -> Option<String> + Send + Sync + 'static) -> Result<Self> {
        let slash = if address.ends_with('/') { "" } else { "/" };
        let base = Url::parse(&format!("{address}{slash}")).map_err(other)?;
        if !matches!(base.scheme(), "http" | "https") {
            return Err(Error::Other(format!("not a web address: {address}")));
        }
        Ok(Self { base, user: user.into(), http, password: Box::new(password), made: Mutex::default() })
    }

    /// The address of a file, or of a folder.
    fn at(&self, path: &str, folder: bool) -> Url {
        let mut url = self.base.clone();
        if let Ok(mut parts) = url.path_segments_mut() {
            parts.pop_if_empty().extend(path.split('/').filter(|part| !part.is_empty()));
            if folder {
                parts.push("");
            }
        }
        url
    }

    fn call(&self, method: &str, url: Url, with: impl FnOnce(RequestBuilder) -> RequestBuilder) -> Result<(StatusCode, Vec<u8>)> {
        let method = Method::from_bytes(method.as_bytes()).map_err(other)?;
        let request = self.http.request(method, url).timeout(TIME).basic_auth(&self.user, Some((self.password)().ok_or(Error::SignIn)?));
        let response = with(request).send()?;
        if response.status() == StatusCode::UNAUTHORIZED {
            return Err(Error::SignIn);
        }
        Ok((response.status(), response.bytes()?.into()))
    }

    /// What a server calls a file, as a path below the base. None if it is somewhere else.
    fn inside(&self, href: &str) -> Option<String> {
        let path = if href.starts_with("http") { Url::parse(href).ok()?.path().to_owned() } else { href.to_owned() };
        let decode = |text: &str| percent_decode_str(text).decode_utf8().ok().map(|text| text.into_owned());
        Some(decode(&path)?.strip_prefix(&decode(self.base.path())?)?.to_owned())
    }
}

/// The addresses in a multistatus answer, and whether each is a folder. Servers differ in the prefix of the names.
fn entries(xml: &str) -> Result<Vec<(String, bool)>> {
    let document = Document::parse(xml).map_err(other)?;
    let named = |name: &'static str| move |node: &roxmltree::Node| node.tag_name().name().eq_ignore_ascii_case(name);
    let read = |response: roxmltree::Node| {
        let href = response.descendants().find(named("href"))?.text()?.trim().to_owned();
        Some((href, response.descendants().any(|node| named("collection")(&node))))
    };
    Ok(document.descendants().filter(named("response")).filter_map(read).collect())
}

impl Backend for WebDav {
    fn list(&self, prefix: &str) -> Result<Vec<String>> {
        let (mut files, mut folders) = (Vec::new(), VecDeque::from([prefix.trim_matches('/').to_owned()]));
        while let Some(folder) = folders.pop_front() {
            let ask = |request: RequestBuilder| request.header("Depth", "1").header("Content-Type", "application/xml; charset=utf-8").body(PROPS);
            let (status, body) = self.call("PROPFIND", self.at(&folder, true), ask)?;
            match status {
                StatusCode::NOT_FOUND => continue,
                StatusCode::MULTI_STATUS => {}
                _ => return Err(Error::Other(format!("PROPFIND HTTP {}", status.as_u16()))),
            }
            for (href, is_folder) in entries(&String::from_utf8_lossy(&body))? {
                let Some(path) = self.inside(&href) else { continue };
                let name = path.trim_end_matches('/');
                if is_folder {
                    // Only ever deeper: a server that answers with a folder further up would send this round in circles.
                    if name.len() > folder.len() && name.starts_with(&folder) {
                        folders.push_back(name.to_owned());
                    }
                } else if name != folder {
                    files.push(path);
                }
            }
        }
        Ok(files)
    }

    fn read(&self, path: &str) -> Result<Vec<u8>> {
        match self.call("GET", self.at(path, false), |request| request)? {
            (StatusCode::NOT_FOUND, _) => Err(Error::Missing(path.into())),
            (status, body) if status.is_success() => Ok(body),
            (status, _) => Err(Error::Other(format!("GET HTTP {}", status.as_u16()))),
        }
    }

    fn write(&self, path: &str, bytes: &[u8]) -> Result<()> {
        for (end, _) in path.match_indices('/') {
            let folder = &path[..end];
            if !self.made.lock().unwrap().contains(folder) {
                let (status, _) = self.call("MKCOL", self.at(folder, true), |request| request)?;
                // The last two say that it is there already.
                if !matches!(status.as_u16(), 201 | 405 | 301) {
                    return Err(Error::Other(format!("MKCOL {folder} HTTP {}", status.as_u16())));
                }
                self.made.lock().unwrap().insert(folder.into());
            }
        }
        let bytes = bytes.to_vec();
        let (status, _) = self.call("PUT", self.at(path, false), |request| request.header("Content-Type", "application/octet-stream").body(bytes))?;
        if status.is_success() { Ok(()) } else { Err(Error::Other(format!("PUT HTTP {}", status.as_u16()))) }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;

    use super::*;
    use crate::testing::{Reply, client, serve};

    /// A small WebDAV server. A file needs its folder first, and folders are listed one level at a time.
    #[derive(Default)]
    struct Dav {
        files: BTreeMap<String, Vec<u8>>,
        folders: BTreeSet<String>,
        asked: Vec<String>,
    }

    fn dav() -> (String, Arc<Mutex<Dav>>) {
        let dav = Arc::new(Mutex::new(Dav { folders: ["/dav/".to_owned()].into(), ..Default::default() }));
        let shared = dav.clone();
        let base = serve(move |request| {
            let mut dav = shared.lock().unwrap();
            // me:s3cret
            if request.header("authorization") != "Basic bWU6czNjcmV0" {
                return Reply::status(401);
            }
            let path = percent_decode_str(&request.path).decode_utf8().unwrap().into_owned();
            dav.asked.push(format!("{} {path}", request.method));
            let parent = |path: &str| path.trim_end_matches('/').rsplit_once('/').unwrap().0.to_owned() + "/";
            let folder = path.trim_end_matches('/').to_owned() + "/";
            match request.method.as_str() {
                "MKCOL" if dav.folders.contains(&folder) => Reply::status(405),
                "MKCOL" | "PUT" if !dav.folders.contains(&parent(&path)) => Reply::status(409),
                "MKCOL" => {
                    dav.folders.insert(folder);
                    Reply::status(201)
                }
                "PUT" => {
                    dav.files.insert(path, request.body);
                    Reply::status(201)
                }
                "GET" => dav.files.get(&path).map_or(Reply::status(404), |file| Reply { status: 200, body: file.clone() }),
                "PROPFIND" if !dav.folders.contains(&folder) => Reply::status(404),
                "PROPFIND" => {
                    let shown = |href: &str, kind: &str| format!("<D:response><D:href>{}</D:href><D:propstat><D:prop>{kind}</D:prop></D:propstat></D:response>", href.replace(' ', "%20"));
                    let folders = dav.folders.iter().filter(|f| **f == folder || (**f != "/dav/" && parent(f) == folder));
                    let folders = folders.map(|f| shown(f, "<D:resourcetype><D:collection/></D:resourcetype>"));
                    let files = dav.files.keys().filter(|f| parent(f) == folder).map(|f| shown(f, "<D:resourcetype/><D:getcontentlength>2</D:getcontentlength>"));
                    let body = folders.chain(files).collect::<String>();
                    Reply { status: 207, body: format!("<?xml version=\"1.0\"?><D:multistatus xmlns:D=\"DAV:\">{body}</D:multistatus>").into() }
                }
                _ => Reply::status(405),
            }
        });
        (base, dav)
    }

    #[test]
    fn folders_are_made_then_files_put_listed_and_read() {
        let (base, dav) = dav();
        let shared = WebDav::new(&format!("{base}/dav"), "me", client(), || Some("s3cret".into())).unwrap();
        assert!(shared.list("blossom/v1/devices").unwrap().is_empty());
        for path in ["blossom/v1/devices/A/manifest.json", "blossom/v1/devices/A/ops-0.jsonl", "blossom/v1/devices/B b/manifest.json"] {
            shared.write(path, path.as_bytes()).unwrap();
        }
        assert_eq!(dav.lock().unwrap().asked.iter().filter(|asked| asked.starts_with("MKCOL")).count(), 5, "each folder once");
        dav.lock().unwrap().files.insert("/dav/other.txt".into(), b"x".into());
        let files = shared.list("blossom/v1/devices").unwrap();
        assert_eq!(files, ["blossom/v1/devices/A/manifest.json", "blossom/v1/devices/A/ops-0.jsonl", "blossom/v1/devices/B b/manifest.json"]);
        assert_eq!(shared.read(&files[2]).unwrap(), files[2].as_bytes());
        assert_eq!(shared.read("blossom/none"), Err(Error::Missing("blossom/none".into())));
    }

    #[test]
    fn a_wrong_password_asks_to_sign_in_again() {
        let (base, _) = dav();
        for password in [Some("wrong"), None] {
            let shared = WebDav::new(&format!("{base}/dav/"), "me", client(), move || password.map(str::to_owned)).unwrap();
            assert_eq!(shared.list("blossom"), Err(Error::SignIn));
        }
        assert!(WebDav::new("file:///etc", "me", client(), || None).is_err() && WebDav::new("nothing", "me", client(), || None).is_err());
    }

    #[test]
    fn answers_are_read_whatever_the_prefix() {
        let xml = r#"<multistatus xmlns="DAV:"><response><href> http://x:80/dav/a%20b/ </href><propstat><prop><resourcetype><collection/></resourcetype></prop></propstat></response>
            <response><href>/dav/c.json</href></response></multistatus>"#;
        assert_eq!(entries(xml).unwrap(), [("http://x:80/dav/a%20b/".to_owned(), true), ("/dav/c.json".to_owned(), false)]);
        let shared = WebDav::new("http://x/dav", "", client(), || None).unwrap();
        assert_eq!(["http://x:80/dav/a%20b/", "/dav/c.json", "/elsewhere/c"].map(|href| shared.inside(href)), [Some("a b/".into()), Some("c.json".into()), None]);
        assert!(entries("<html>").is_err());
    }
}
