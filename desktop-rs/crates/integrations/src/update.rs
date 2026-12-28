// SPDX-License-Identifier: AGPL-3.0-or-later
//! `UpdateChecker`: whether GitHub has a newer release than this build, and installing it. Nothing is sent but the
//! question. Version numbers aren't compared, since test builds share one: a release is newer if it was made from
//! another commit and after this build.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const RELEASES: &str = "https://api.github.com/repos/velosako3/blossom/releases?per_page=10";
/// GitHub is asked this often at most.
pub const EVERY_MS: i64 = 60 * 60 * 1000;

/// A newer build: its page, and the installer for this computer if there is one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Update {
    pub label: String,
    pub page_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_name: Option<String>,
}

/// The build that asks.
pub struct Build<'a> {
    pub commit: &'a str,
    pub made_at_ms: i64,
    /// Public builds follow public releases only.
    pub public: bool,
}

/// This one. None if it wasn't made for a release: then there is nothing to compare.
pub fn this_build() -> Option<Build<'static>> {
    let [commit, made_at_ms, public] = [env!("BLOSSOM_COMMIT"), env!("BLOSSOM_BUILT_AT_MS"), env!("BLOSSOM_PUBLIC")];
    (!commit.is_empty()).then(|| Build { commit, made_at_ms: made_at_ms.parse().unwrap_or(0), public: public == "true" })
}

/// How this copy of the app can put a new one in its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Installer {
    /// The file is swapped.
    AppImage(PathBuf),
    /// Windows runs the new installer.
    Msi,
}

impl Installer {
    /// None for a copy that came another way, such as the .deb or the portable zip: it gets the release's page.
    pub fn of_this_copy() -> Option<Self> {
        #[cfg(windows)]
        {
            // Where installer/blossom.wxs puts it.
            let folder = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("blossom-preview");
            let own = std::env::current_exe().ok()?;
            return own.parent().is_some_and(|own| own == folder).then_some(Self::Msi);
        }
        #[cfg(not(windows))]
        std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|path| path.is_file()).map(Self::AppImage)
    }

    fn suffix(&self) -> &'static str {
        match self {
            Self::AppImage(_) => ".AppImage",
            Self::Msi => ".msi",
        }
    }
}

/// Asks GitHub for the newest release.
pub fn check(http: &Client, url: &str, build: &Build, installer: Option<&Installer>) -> Result<Option<Update>, String> {
    let request = http.get(url).header("Accept", "application/vnd.github+json").header("User-Agent", "blossom");
    let answer = request.send().and_then(|answer| answer.error_for_status()?.text()).map_err(|e| e.to_string())?;
    let releases: Vec<Value> = serde_json::from_str(&answer).map_err(|e| e.to_string())?;
    Ok(newer(&releases, build, installer))
}

fn newer(releases: &[Value], build: &Build, installer: Option<&Installer>) -> Option<Update> {
    let text = |value: &Value, key: &str| value[key].as_str().unwrap_or_default().to_owned();
    let is = |release: &Value, key: &str| release[key].as_bool() == Some(true);
    let open = releases.iter().filter(|release| !is(release, "draft") && !(build.public && is(release, "prerelease")));
    let newest = open.max_by_key(|release| text(release, "published_at"))?;
    let published: Timestamp = text(newest, "published_at").parse().ok()?;
    if text(newest, "target_commitish").eq_ignore_ascii_case(build.commit) || published.as_millisecond() <= build.made_at_ms {
        return None;
    }
    let suffix = installer.map(Installer::suffix);
    let assets = newest["assets"].as_array().into_iter().flatten();
    let asset = assets.into_iter().find(|asset| suffix.is_some_and(|suffix| text(asset, "name").ends_with(suffix)));
    Some(Update {
        label: Some(text(newest, "name")).filter(|name| !name.trim().is_empty()).unwrap_or_else(|| text(newest, "tag_name")),
        page_url: text(newest, "html_url"),
        asset_url: asset.map(|asset| text(asset, "browser_download_url")),
        asset_name: asset.map(|asset| text(asset, "name")),
    })
}

/// Downloads the update and starts it. After that, this app has to end.
pub fn install(http: &Client, update: &Update, installer: &Installer, progress: impl FnMut(f32)) -> io::Result<()> {
    let url = update.asset_url.as_deref().ok_or(io::ErrorKind::NotFound)?;
    match installer {
        Installer::AppImage(own) => {
            let new = own.with_file_name(format!("{}.new", own.file_name().unwrap_or_default().to_string_lossy()));
            download(http, url, &new, progress)?;
            std::fs::set_permissions(&new, std::fs::metadata(own)?.permissions())?;
            // This copy goes on with its old file, which has no name any more.
            std::fs::rename(&new, own)?;
            std::process::Command::new(own).spawn()?;
        }
        Installer::Msi => {
            let name = update.asset_name.as_deref().and_then(|name| Path::new(name).file_name()).unwrap_or("blossom-update.msi".as_ref());
            let msi = std::env::temp_dir().join(name);
            download(http, url, &msi, progress)?;
            std::process::Command::new("msiexec").arg("/i").arg(msi).spawn()?;
        }
    }
    Ok(())
}

/// Through a file beside the target, so that a broken download never replaces anything.
fn download(http: &Client, url: &str, target: &Path, mut progress: impl FnMut(f32)) -> io::Result<()> {
    let part = target.with_file_name(format!("{}.part", target.file_name().unwrap_or_default().to_string_lossy()));
    let mut answer = http.get(url).header("User-Agent", "blossom").send().and_then(|answer| answer.error_for_status()).map_err(io::Error::other)?;
    let total = answer.content_length();
    let mut file = std::fs::File::create(&part)?;
    let mut buffer = vec![0; 64 * 1024];
    let mut done = 0;
    loop {
        let read = answer.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read])?;
        done += read as u64;
        if let Some(total) = total.filter(|total| *total > 0) {
            progress((done as f32 / total as f32).min(1.0));
        }
    }
    file.sync_all()?;
    drop(file);
    std::fs::rename(part, target)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::testing::{client, serve};

    fn release(commit: &str, published: &str, pre: bool) -> Value {
        json!({
            "tag_name": format!("test-{commit}"), "name": format!("build {commit}"), "draft": false, "prerelease": pre, "target_commitish": commit,
            "published_at": published, "html_url": format!("https://github.com/velosako3/blossom/releases/tag/test-{commit}"),
            "assets": [
                { "name": "blossom-android-universal.apk", "browser_download_url": "https://x/universal.apk" },
                { "name": "blossom-linux-x86_64.AppImage", "browser_download_url": "https://x/app.AppImage" },
                { "name": "blossom-windows-x64.msi", "browser_download_url": "https://x/app.msi" },
            ],
        })
    }

    fn ask(releases: &[Value], public: bool) -> Option<Update> {
        let made_at_ms = "2026-11-22T12:00:00Z".parse::<Timestamp>().unwrap().as_millisecond();
        newer(releases, &Build { commit: "aaa", made_at_ms, public }, Some(&Installer::Msi))
    }

    #[test]
    fn public_builds_only_follow_public_releases() {
        let releases = [release("ccc", "2026-11-23T02:00:00Z", true), release("bbb", "2026-11-23T00:50:00Z", false)];
        assert_eq!(ask(&releases, true).unwrap().label, "build bbb");
        assert_eq!(ask(&releases, false).unwrap().label, "build ccc");
    }

    #[test]
    fn a_newer_release_from_another_commit_is_an_update() {
        let update = ask(&[release("bbb", "2026-11-23T00:50:00Z", true), release("aaa", "2026-11-22T13:00:00Z", true)], false).unwrap();
        assert_eq!((update.label.as_str(), update.asset_url.as_deref()), ("build bbb", Some("https://x/app.msi")));
        let app_image = Installer::AppImage("blossom.AppImage".into());
        let build = Build { commit: "aaa", made_at_ms: 0, public: false };
        let with = |installer| newer(&[release("bbb", "2026-11-23T00:50:00Z", true)], &build, installer).unwrap().asset_url;
        assert_eq!((with(Some(&app_image)).as_deref(), with(None)), (Some("https://x/app.AppImage"), None));
    }

    #[test]
    fn its_own_release_or_an_older_one_is_not() {
        assert_eq!(ask(&[release("AAA", "2026-11-23T00:50:00Z", true)], false), None);
        assert_eq!(ask(&[release("ccc", "2026-11-21T09:00:00Z", false)], false), None);
        assert_eq!(ask(&[], false), None);
    }

    #[test]
    fn reads_what_the_kotlin_app_remembered() {
        let update: Update = serde_json::from_str(r#"{"label":"build b","pageUrl":"https://x"}"#).unwrap();
        assert_eq!((update.label.as_str(), &update.asset_url), ("build b", &None));
        assert_eq!(json!(update), json!({ "label": "build b", "pageUrl": "https://x" }));
    }

    #[test]
    fn a_download_replaces_the_file_once_it_is_whole() {
        let folder = std::env::temp_dir().join(format!("blossom-update-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let target = folder.join("app.msi");
        std::fs::write(&target, "old").unwrap();
        let (url, requests) = serve("the new one");
        let mut seen = Vec::new();
        download(&client(), &url, &target, |done| seen.push(done)).unwrap();
        assert_eq!((std::fs::read_to_string(&target).unwrap().as_str(), seen.last()), ("the new one", Some(&1.0)));
        assert_eq!(requests.recv().unwrap().header("user-agent"), "blossom");
        assert!(download(&client(), "http://127.0.0.1:9/", &target, |_| {}).is_err());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
