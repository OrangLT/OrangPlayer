use crate::cookies::Problem;

#[cfg(not(unix))]
pub async fn passwords(_: bool) -> Result<Vec<Vec<u8>>, Problem> {
    Err(Problem::Protected)
}

#[cfg(unix)]
pub use wallet::passwords;

#[cfg(unix)]
mod wallet {
    use super::Problem;
    use futures_util::StreamExt;
    use std::time::Duration;
    use tokio::sync::OnceCell;
    use zbus::{Connection, MatchRule, MessageStream, OwnedObjectPath, OwnedVariant, Variant, message::Type};

    const SECRETS: &str = "org.freedesktop.secrets";
    const ROOT: &str = "/org/freedesktop/secrets";
    const SERVICE: &str = "org.freedesktop.Secret.Service";
    const COLLECTION: &str = "org.freedesktop.Secret.Collection";
    const ITEM: &str = "org.freedesktop.Secret.Item";
    const APP: &str = "OrangPlayer";
    // forks keep the key under the name of the browser they come from
    const NAMES: [&str; 7] = ["Chrome", "Chromium", "Brave", "Microsoft Edge", "Vivaldi", "Opera", "Helium"];

    // asks to unlock the wallet only when the user just pressed connect
    pub async fn passwords(ask: bool) -> Result<Vec<Vec<u8>>, Problem> {
        static FOUND: OnceCell<Result<Vec<Vec<u8>>, Problem>> = OnceCell::const_new();
        FOUND
            .get_or_init(|| async {
                let wait = Duration::from_secs(if ask { 90 } else { 10 });
                tokio::time::timeout(wait, read(ask)).await.unwrap_or(Err(Problem::Locked))
            })
            .await
            .clone()
    }

    async fn read(ask: bool) -> Result<Vec<Vec<u8>>, Problem> {
        let bus = Connection::session().await.map_err(|_| Problem::NoKey)?;
        let secrets = Secrets { bus: &bus, ask };
        let first = secrets.read().await.unwrap_or(Err(Problem::NoKey));
        if first.as_ref().is_ok_and(|f| !f.is_empty()) {
            return first;
        }
        // KDE can have its wallet without the shared secret service
        for (dest, path) in [("org.kde.kwalletd6", "/modules/kwalletd6"), ("org.kde.kwalletd5", "/modules/kwalletd5")] {
            match kwallet(&bus, dest, path, ask).await {
                Ok(Ok(found)) if !found.is_empty() => return Ok(found),
                Ok(Err(e)) => return Err(e),
                _ => {}
            }
        }
        match first {
            Ok(_) => Err(Problem::NoKey),
            e => e,
        }
    }

    struct Secrets<'a> {
        bus: &'a Connection,
        ask: bool,
    }

    impl Secrets<'_> {
        async fn prop<T: TryFrom<OwnedVariant>>(&self, path: &str, iface: &str, prop: &str) -> Option<T> {
            let reply = self.bus.call_method(Some(SECRETS), path, Some("org.freedesktop.DBus.Properties"), "Get", &(iface, prop)).await.ok()?;
            T::try_from(reply.body().deserialize::<OwnedVariant>().ok()?).ok()
        }

        async fn read(&self) -> zbus::Result<Result<Vec<Vec<u8>>, Problem>> {
            let reply = self.bus.call_method(Some(SECRETS), ROOT, Some(SERVICE), "OpenSession", &("plain", Variant::from(""))).await?;
            let (_, session): (OwnedVariant, OwnedObjectPath) = reply.body().deserialize()?;
            let collections: Vec<OwnedObjectPath> = self.prop(ROOT, SERVICE, "Collections").await.unwrap_or_default();
            let mut found = Vec::new();
            let mut locked = false;
            for collection in &collections {
                if self.prop(collection.as_str(), COLLECTION, "Locked").await.unwrap_or(false) && !self.unlock(collection).await? {
                    locked = true;
                }
                let items: Vec<OwnedObjectPath> = self.prop(collection.as_str(), COLLECTION, "Items").await.unwrap_or_default();
                for item in &items {
                    let label: String = self.prop(item.as_str(), ITEM, "Label").await.unwrap_or_default();
                    if !NAMES.iter().any(|n| is_safe_storage(&label, n)) {
                        continue;
                    }
                    if self.prop(item.as_str(), ITEM, "Locked").await.unwrap_or(false) && !self.unlock(item).await? {
                        locked = true;
                        continue;
                    }
                    let reply = self.bus.call_method(Some(SECRETS), item.as_str(), Some(ITEM), "GetSecret", &session).await?;
                    let (_, _, secret, _): (OwnedObjectPath, Vec<u8>, Vec<u8>, String) = reply.body().deserialize()?;
                    found.push(secret);
                }
            }
            Ok(if found.is_empty() && locked { Err(Problem::Locked) } else { Ok(found) })
        }

        async fn unlock(&self, path: &OwnedObjectPath) -> zbus::Result<bool> {
            if !self.ask {
                return Ok(false);
            }
            let reply = self.bus.call_method(Some(SECRETS), ROOT, Some(SERVICE), "Unlock", &(vec![path],)).await?;
            let (unlocked, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = reply.body().deserialize()?;
            if prompt.as_str() == "/" {
                return Ok(!unlocked.is_empty());
            }
            // listen first, the answer can come before the prompt call returns
            let rule = MatchRule::builder().msg_type(Type::Signal).interface("org.freedesktop.Secret.Prompt").member("Completed").path(prompt.as_str()).build()?;
            let mut done = MessageStream::for_match_rule(rule, self.bus, None).await?;
            self.bus.call_method(Some(SECRETS), prompt.as_str(), Some("org.freedesktop.Secret.Prompt"), "Prompt", &"").await?;
            let Some(msg) = done.next().await else { return Ok(false) };
            let (dismissed, _): (bool, OwnedVariant) = msg?.body().deserialize()?;
            Ok(!dismissed)
        }
    }

    async fn kwallet(bus: &Connection, dest: &str, path: &str, ask: bool) -> zbus::Result<Result<Vec<Vec<u8>>, Problem>> {
        const IFACE: Option<&str> = Some("org.kde.KWallet");
        let reply = bus.call_method(Some(dest), path, IFACE, "networkWallet", &()).await?;
        let wallet: String = reply.body().deserialize()?;
        let open: bool = bus.call_method(Some(dest), path, IFACE, "isOpen", &wallet).await?.body().deserialize()?;
        if !open && !ask {
            return Ok(Err(Problem::Locked));
        }
        let handle: i32 = bus.call_method(Some(dest), path, IFACE, "open", &(&wallet, 0i64, APP)).await?.body().deserialize()?;
        if handle < 0 {
            return Ok(Err(Problem::Locked));
        }
        let mut found = Vec::new();
        for name in NAMES {
            let entry = (handle, format!("{name} Keys"), format!("{name} Safe Storage"), APP);
            let password: String = bus.call_method(Some(dest), path, IFACE, "readPassword", &entry).await?.body().deserialize()?;
            if !password.is_empty() {
                found.push(password.into_bytes());
            }
        }
        let _ = bus.call_method(Some(dest), path, IFACE, "close", &(handle, false, APP)).await;
        Ok(Ok(found))
    }

    // KDE puts the folder in front ("Chrome Keys/Chrome Safe Storage")
    fn is_safe_storage(label: &str, name: &str) -> bool {
        let want = format!("{name} Safe Storage");
        label == want || label.strip_suffix(&want).is_some_and(|folder| folder.ends_with('/'))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn finds_the_key_in_gnome_and_kde_keyrings() {
            assert!(is_safe_storage("Chrome Safe Storage", "Chrome"));
            assert!(is_safe_storage("Brave Keys/Brave Safe Storage", "Brave"));
            assert!(!is_safe_storage("Chromium Keys/Chromium Safe Storage", "Brave"));
            assert!(!is_safe_storage("Code Keys/Code Safe Storage", "Chrome"));
            assert!(!is_safe_storage("NotChrome Safe Storage", "Chrome"));
        }
    }
}
