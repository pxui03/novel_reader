use tauri::{plugin::Builder as PluginBuilder, Manager, Wry};

use crate::app::AppResult;

#[cfg(target_os = "android")]
use serde::{Deserialize, Serialize};

#[cfg(target_os = "android")]
const PLUGIN_IDENTIFIER: &str = "com.local.mimo";

pub trait CredentialStore: Send + Sync {
    fn get(&self, account: &str) -> AppResult<Option<String>>;
    fn set(&self, account: &str, value: &str) -> AppResult<()>;
    #[allow(dead_code)]
    fn delete(&self, account: &str) -> AppResult<()>;
}

#[cfg(target_os = "android")]
#[derive(Clone)]
pub struct PlatformCredentials {
    handle: tauri::plugin::PluginHandle<Wry>,
}

#[cfg(not(target_os = "android"))]
#[derive(Clone)]
pub struct PlatformCredentials;

pub fn init() -> tauri::plugin::TauriPlugin<Wry> {
    PluginBuilder::<Wry>::new("mimoPlatform")
        .setup(|app, api| {
            #[cfg(target_os = "android")]
            {
                let handle = api.register_android_plugin(PLUGIN_IDENTIFIER, "PlatformPlugin")?;
                app.manage(PlatformCredentials { handle });
            }

            #[cfg(not(target_os = "android"))]
            {
                let _ = api;
                app.manage(PlatformCredentials);
            }

            Ok(())
        })
        .build()
}

#[cfg(target_os = "windows")]
impl CredentialStore for PlatformCredentials {
    fn get(&self, account: &str) -> AppResult<Option<String>> {
        match keyring::Entry::new(super::super::app::SERVICE_NAME, account)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn set(&self, account: &str, value: &str) -> AppResult<()> {
        keyring::Entry::new(super::super::app::SERVICE_NAME, account)?.set_password(value)?;
        Ok(())
    }

    fn delete(&self, account: &str) -> AppResult<()> {
        match keyring::Entry::new(super::super::app::SERVICE_NAME, account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

#[cfg(target_os = "android")]
#[derive(Debug, Deserialize)]
struct CredentialGetResponse {
    value: Option<String>,
}

#[cfg(target_os = "android")]
#[derive(Debug, Deserialize)]
struct PickBookResponse {
    path: Option<String>,
}

#[cfg(target_os = "android")]
#[derive(Debug, Serialize)]
struct CredentialPayload<'a> {
    account: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<&'a str>,
}

#[cfg(target_os = "android")]
impl CredentialStore for PlatformCredentials {
    fn get(&self, account: &str) -> AppResult<Option<String>> {
        let response = self
            .handle
            .run_mobile_plugin::<CredentialGetResponse>(
                "credentialGet",
                CredentialPayload {
                    account,
                    value: None,
                },
            )
            .map_err(|error| crate::app::AppError::Message(error.to_string()))?;
        Ok(response.value)
    }

    fn set(&self, account: &str, value: &str) -> AppResult<()> {
        self.handle
            .run_mobile_plugin::<()>(
                "credentialSet",
                CredentialPayload {
                    account,
                    value: Some(value),
                },
            )
            .map_err(|error| crate::app::AppError::Message(error.to_string()))?;
        Ok(())
    }

    fn delete(&self, account: &str) -> AppResult<()> {
        self.handle
            .run_mobile_plugin::<()>(
                "credentialDelete",
                CredentialPayload {
                    account,
                    value: None,
                },
            )
            .map_err(|error| crate::app::AppError::Message(error.to_string()))?;
        Ok(())
    }
}

impl PlatformCredentials {
    #[cfg(target_os = "android")]
    pub async fn pick_book(&self) -> AppResult<Option<String>> {
        let response = self
            .handle
            .run_mobile_plugin_async::<PickBookResponse>("pickBook", ())
            .await
            .map_err(|error| crate::app::AppError::Message(error.to_string()))?;
        Ok(response.path)
    }

    #[cfg(not(target_os = "android"))]
    pub async fn pick_book(&self) -> AppResult<Option<String>> {
        Err(crate::app::AppError::Message(
            "The native document picker is only available on Android".into(),
        ))
    }
}

#[cfg(all(not(target_os = "android"), not(target_os = "windows")))]
impl CredentialStore for PlatformCredentials {
    fn get(&self, _account: &str) -> AppResult<Option<String>> {
        Err(crate::app::AppError::Message(
            "This platform does not have a credential store".into(),
        ))
    }

    fn set(&self, _account: &str, _value: &str) -> AppResult<()> {
        Err(crate::app::AppError::Message(
            "This platform does not have a credential store".into(),
        ))
    }

    fn delete(&self, _account: &str) -> AppResult<()> {
        Err(crate::app::AppError::Message(
            "This platform does not have a credential store".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::HashMap, sync::Mutex};

    struct MemoryStore(Mutex<HashMap<String, String>>);

    impl CredentialStore for MemoryStore {
        fn get(&self, account: &str) -> AppResult<Option<String>> {
            Ok(self.0.lock().unwrap().get(account).cloned())
        }

        fn set(&self, account: &str, value: &str) -> AppResult<()> {
            self.0
                .lock()
                .unwrap()
                .insert(account.to_owned(), value.to_owned());
            Ok(())
        }

        fn delete(&self, account: &str) -> AppResult<()> {
            self.0.lock().unwrap().remove(account);
            Ok(())
        }
    }

    #[test]
    fn credentials_round_trip_without_entering_sqlite() {
        let store = MemoryStore(Mutex::new(HashMap::new()));
        store.set("mimo-api-key", "secret").unwrap();
        assert_eq!(
            store.get("mimo-api-key").unwrap().as_deref(),
            Some("secret")
        );
        store.delete("mimo-api-key").unwrap();
        assert_eq!(store.get("mimo-api-key").unwrap(), None);
    }
}
