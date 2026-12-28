// SPDX-License-Identifier: AGPL-3.0-or-later
//! The Secret Service (GNOME Keyring, KeePassXC, newer KWallets) or KWallet itself, with entries as java-keyring
//! writes them: an item `service|account` with the attributes `service` and `account`, or an entry in the folder
//! `service`. <https://specifications.freedesktop.org/secret-service/latest/>

use std::collections::HashMap;
use std::future::poll_fn;
use std::pin::pin;
use std::task::Poll;

use zbus::{Connection, ObjectPath, OwnedObjectPath, OwnedVariant, Proxy, Variant};

use crate::secrets::{Keyring, Refusal};

const SECRETS: &str = "org.freedesktop.secrets";
const NOWHERE: &str = "/";

/// Session, parameters, value and content type.
type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

pub fn open() -> Option<Box<dyn Keyring>> {
    let service = zbus::block_on(SecretService::open()).map(|s| Box::new(s) as Box<dyn Keyring>);
    service.or_else(|_| zbus::block_on(Wallet::open()).map(|w| Box::new(w) as Box<dyn Keyring>)).ok()
}

struct SecretService {
    bus: Connection,
    session: OwnedObjectPath,
}

fn attributes<'a>(service: &'a str, account: &'a str) -> HashMap<&'a str, &'a str> {
    HashMap::from([("service", service), ("account", account)])
}

impl SecretService {
    async fn open() -> zbus::Result<Self> {
        let bus = Connection::session().await?;
        let service = Proxy::new(&bus, SECRETS, "/org/freedesktop/secrets", "org.freedesktop.Secret.Service").await?;
        // Unencrypted: the bus is this user's own.
        let (_, session): (OwnedVariant, OwnedObjectPath) = service.call("OpenSession", &("plain", Variant::from(""))).await?;
        Ok(Self { bus, session })
    }

    async fn service(&self) -> zbus::Result<Proxy<'_>> {
        Proxy::new(&self.bus, SECRETS, "/org/freedesktop/secrets", "org.freedesktop.Secret.Service").await
    }

    /// Waits until the user has answered, if there is something to ask.
    async fn answered(&self, prompt: OwnedObjectPath) -> zbus::Result<bool> {
        if prompt.as_str() == NOWHERE {
            return Ok(true);
        }
        let prompt = Proxy::new(&self.bus, SECRETS, prompt, "org.freedesktop.Secret.Prompt").await?;
        let mut completed = pin!(prompt.receive_signal("Completed").await?);
        prompt.call::<_, _, ()>("Prompt", &("",)).await?;
        let answer = poll_fn(|context| match zbus::export::futures_core::Stream::poll_next(completed.as_mut(), context) {
            Poll::Ready(message) => Poll::Ready(message),
            Poll::Pending => Poll::Pending,
        })
        .await;
        let Some(answer) = answer else { return Ok(false) };
        let (dismissed, _): (bool, OwnedVariant) = answer.body().deserialize()?;
        Ok(!dismissed)
    }

    async fn unlock(&self, what: Vec<ObjectPath<'_>>) -> zbus::Result<bool> {
        let (_, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = self.service().await?.call("Unlock", &(what,)).await?;
        self.answered(prompt).await
    }

    async fn find(&self, service: &str, account: &str) -> zbus::Result<Option<OwnedObjectPath>> {
        let (open, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = self.service().await?.call("SearchItems", &(attributes(service, account),)).await?;
        if let Some(item) = open.into_iter().next() {
            return Ok(Some(item));
        }
        let Some(item) = locked.into_iter().next() else { return Ok(None) };
        Ok(self.unlock(vec![item.as_ref()]).await?.then_some(item))
    }

    async fn read(&self, service: &str, account: &str) -> zbus::Result<Option<String>> {
        let Some(item) = self.find(service, account).await? else { return Ok(None) };
        let item = Proxy::new(&self.bus, SECRETS, item, "org.freedesktop.Secret.Item").await?;
        let (secret,): (Secret,) = item.call("GetSecret", &(&self.session,)).await?;
        Ok(String::from_utf8(secret.2).ok())
    }

    async fn write(&self, service: &str, account: &str, value: &str) -> zbus::Result<bool> {
        let path = "/org/freedesktop/secrets/aliases/default";
        let collection = Proxy::new(&self.bus, SECRETS, path, "org.freedesktop.Secret.Collection").await?;
        if collection.get_property::<bool>("Locked").await? && !self.unlock(vec![ObjectPath::try_from(path)?]).await? {
            return Ok(false);
        }
        let properties = HashMap::from([
            ("org.freedesktop.Secret.Item.Label", Variant::from(format!("{service}|{account}"))),
            ("org.freedesktop.Secret.Item.Attributes", Variant::from(attributes(service, account))),
        ]);
        let secret = (&self.session, Vec::<u8>::new(), value.as_bytes(), "text/plain; charset=utf-8");
        let (_, prompt): (OwnedObjectPath, OwnedObjectPath) = collection.call("CreateItem", &(properties, secret, true)).await?;
        self.answered(prompt).await
    }

    async fn delete(&self, service: &str, account: &str) -> zbus::Result<bool> {
        let Some(item) = self.find(service, account).await? else { return Ok(false) };
        let item = Proxy::new(&self.bus, SECRETS, item, "org.freedesktop.Secret.Item").await?;
        let prompt: OwnedObjectPath = item.call("Delete", &()).await?;
        self.answered(prompt).await
    }
}

/// An error means that nobody answers any more.
fn done<T>(answer: zbus::Result<Option<T>>) -> Result<T, Refusal> {
    answer.map_err(|_| Refusal::Gone)?.ok_or(Refusal::Entry)
}

impl Keyring for SecretService {
    fn get(&self, service: &str, account: &str) -> Result<String, Refusal> {
        done(zbus::block_on(self.read(service, account)))
    }

    fn set(&self, service: &str, account: &str, value: &str) -> Result<(), Refusal> {
        done(zbus::block_on(self.write(service, account, value)).map(|done| done.then_some(())))
    }

    fn remove(&self, service: &str, account: &str) -> Result<(), Refusal> {
        done(zbus::block_on(self.delete(service, account)).map(|done| done.then_some(())))
    }
}

struct Wallet {
    bus: Connection,
}

impl Wallet {
    async fn open() -> zbus::Result<Self> {
        let wallet = Self { bus: Connection::session().await? };
        wallet.proxy().await?.call::<_, _, String>("localWallet", &()).await?;
        Ok(wallet)
    }

    async fn proxy(&self) -> zbus::Result<Proxy<'_>> {
        Proxy::new(&self.bus, "org.kde.kwalletd5", "/modules/kwalletd5", "org.kde.KWallet").await
    }

    /// `work` gets the wallet and its handle. The folder is the service, which is also who is asking.
    async fn with<T>(&self, service: &str, account: &str, work: impl AsyncFnOnce(&Proxy<'_>, i32) -> zbus::Result<T>, needs_entry: bool) -> zbus::Result<Option<T>> {
        let wallet = self.proxy().await?;
        let name: String = wallet.call("localWallet", &()).await?;
        let handle: i32 = wallet.call("open", &(name, 0i64, service)).await?;
        if handle < 0 {
            return Ok(None);
        }
        let there = !needs_entry || wallet.call::<_, _, bool>("hasEntry", &(handle, service, account, service)).await?;
        let result = if there { Some(work(&wallet, handle).await?) } else { None };
        wallet.call::<_, _, i32>("close", &(handle, false, service)).await?;
        Ok(result)
    }
}

impl Keyring for Wallet {
    fn get(&self, service: &str, account: &str) -> Result<String, Refusal> {
        let read = async |wallet: &Proxy<'_>, handle| wallet.call("readPassword", &(handle, service, account, service)).await;
        done(zbus::block_on(self.with(service, account, read, true)))
    }

    fn set(&self, service: &str, account: &str, value: &str) -> Result<(), Refusal> {
        let write = async |wallet: &Proxy<'_>, handle| wallet.call::<_, _, i32>("writePassword", &(handle, service, account, value, service)).await;
        done(zbus::block_on(self.with(service, account, write, false)).map(|code| code.filter(|code| *code == 0).map(drop)))
    }

    fn remove(&self, service: &str, account: &str) -> Result<(), Refusal> {
        let remove = async |wallet: &Proxy<'_>, handle| wallet.call::<_, _, i32>("removeEntry", &(handle, service, account, service)).await;
        done(zbus::block_on(self.with(service, account, remove, true)).map(|code| code.map(drop)))
    }
}
