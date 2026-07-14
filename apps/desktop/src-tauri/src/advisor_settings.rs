use std::path::Path;

use pinkbin_advisor::AdviceStyle;
use serde::{Deserialize, Serialize};

pub const CREDENTIAL_TARGET: &str = "DiskLens/AI/OpenAICompatible";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdvisorSettings {
    pub base_url: String,
    pub model: String,
    pub style: AdviceStyle,
    pub timeout_seconds: u64,
    pub redact_username_paths: bool,
    pub configured: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AdvisorSettingsInput {
    pub base_url: String,
    pub api_key: Option<String>,
    pub model: String,
    pub style: AdviceStyle,
    pub timeout_seconds: u64,
    #[serde(default = "default_true")]
    pub redact_username_paths: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredSettings {
    base_url: String,
    model: String,
    style: AdviceStyle,
    timeout_seconds: u64,
    #[serde(default = "default_true")]
    redact_username_paths: bool,
}

fn default_true() -> bool {
    true
}

impl Default for StoredSettings {
    fn default() -> Self {
        Self {
            base_url: "https://api.openai.com/v1".into(),
            model: "gpt-4.1-mini".into(),
            style: AdviceStyle::Conservative,
            timeout_seconds: 60,
            redact_username_paths: true,
        }
    }
}

pub trait SecretStore {
    fn read(&self, target: &str) -> anyhow::Result<Option<String>>;
    fn write(&self, target: &str, secret: &str) -> anyhow::Result<()>;
}

pub struct WindowsCredentialStore;

#[cfg(windows)]
impl SecretStore for WindowsCredentialStore {
    fn read(&self, target: &str) -> anyhow::Result<Option<String>> {
        use windows_sys::Win32::Foundation::ERROR_NOT_FOUND;
        use windows_sys::Win32::Security::Credentials::{
            CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC,
        };

        let target: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
        let mut credential: *mut CREDENTIALW = std::ptr::null_mut();
        let ok = unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) };
        if ok == 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_NOT_FOUND as i32) {
                return Ok(None);
            }
            return Err(error.into());
        }

        let result = unsafe {
            let credential_ref = &*credential;
            let blob = std::slice::from_raw_parts(
                credential_ref.CredentialBlob,
                credential_ref.CredentialBlobSize as usize,
            );
            String::from_utf8(blob.to_vec()).map(Some)
        };
        unsafe { CredFree(credential.cast()) };
        result.map_err(Into::into)
    }

    fn write(&self, target: &str, secret: &str) -> anyhow::Result<()> {
        use windows_sys::Win32::Security::Credentials::{
            CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
        };

        let mut target: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
        let mut secret = secret.as_bytes().to_vec();
        let mut credential: CREDENTIALW = unsafe { std::mem::zeroed() };
        credential.Type = CRED_TYPE_GENERIC;
        credential.TargetName = target.as_mut_ptr();
        credential.CredentialBlobSize = secret.len() as u32;
        credential.CredentialBlob = secret.as_mut_ptr();
        credential.Persist = CRED_PERSIST_LOCAL_MACHINE;
        let ok = unsafe { CredWriteW(&credential, 0) };
        secret.fill(0);
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
}

#[cfg(not(windows))]
impl SecretStore for WindowsCredentialStore {
    fn read(&self, _target: &str) -> anyhow::Result<Option<String>> {
        anyhow::bail!("Windows Credential Manager is unavailable on this platform")
    }

    fn write(&self, _target: &str, _secret: &str) -> anyhow::Result<()> {
        anyhow::bail!("Windows Credential Manager is unavailable on this platform")
    }
}

pub fn load_settings(path: &Path, secrets: &impl SecretStore) -> anyhow::Result<AdvisorSettings> {
    let stored = if path.exists() {
        serde_json::from_slice::<StoredSettings>(&std::fs::read(path)?)?
    } else {
        StoredSettings::default()
    };
    Ok(AdvisorSettings {
        base_url: stored.base_url,
        model: stored.model,
        style: stored.style,
        timeout_seconds: stored.timeout_seconds,
        redact_username_paths: stored.redact_username_paths,
        configured: secrets.read(CREDENTIAL_TARGET)?.is_some(),
    })
}

pub fn save_settings(
    path: &Path,
    secrets: &impl SecretStore,
    input: AdvisorSettingsInput,
) -> anyhow::Result<AdvisorSettings> {
    validate(&input)?;
    let stored = StoredSettings {
        base_url: input.base_url.trim().trim_end_matches('/').to_string(),
        model: input.model.trim().to_string(),
        style: input.style,
        timeout_seconds: input.timeout_seconds,
        redact_username_paths: input.redact_username_paths,
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, serde_json::to_vec_pretty(&stored)?)?;
    std::fs::rename(temporary, path)?;

    if let Some(secret) = input
        .api_key
        .as_deref()
        .filter(|secret| !secret.trim().is_empty())
    {
        secrets.write(CREDENTIAL_TARGET, secret.trim())?;
    }
    load_settings(path, secrets)
}

pub fn read_api_key(secrets: &impl SecretStore) -> anyhow::Result<String> {
    secrets
        .read(CREDENTIAL_TARGET)?
        .ok_or_else(|| anyhow::anyhow!("API Key 尚未配置"))
}

pub fn validate(input: &AdvisorSettingsInput) -> anyhow::Result<()> {
    anyhow::ensure!(!input.base_url.trim().is_empty(), "Base URL is required");
    anyhow::ensure!(!input.model.trim().is_empty(), "model is required");
    anyhow::ensure!(
        (5..=120).contains(&input.timeout_seconds),
        "timeout_seconds must be in 5..=120"
    );
    let parsed = reqwest::Url::parse(input.base_url.trim())?;
    anyhow::ensure!(
        matches!(parsed.scheme(), "http" | "https"),
        "Base URL must use http or https"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct MemorySecrets(Mutex<HashMap<String, String>>);

    impl SecretStore for MemorySecrets {
        fn read(&self, target: &str) -> anyhow::Result<Option<String>> {
            Ok(self.0.lock().unwrap().get(target).cloned())
        }

        fn write(&self, target: &str, secret: &str) -> anyhow::Result<()> {
            self.0
                .lock()
                .unwrap()
                .insert(target.to_string(), secret.to_string());
            Ok(())
        }
    }

    fn input(key: Option<&str>) -> AdvisorSettingsInput {
        AdvisorSettingsInput {
            base_url: "https://example.test/v1".into(),
            api_key: key.map(str::to_string),
            model: "test-model".into(),
            style: AdviceStyle::Conservative,
            timeout_seconds: 12,
            redact_username_paths: true,
        }
    }

    #[test]
    fn default_timeout_allows_slow_structured_models() {
        assert!(StoredSettings::default().timeout_seconds >= 60);
    }

    #[test]
    fn legacy_pinkbin_credential_is_never_migrated_or_read() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("advisor.json");
        let secrets = MemorySecrets::default();
        secrets
            .write("Pinkbin/AI/OpenAICompatible", "legacy-secret")
            .unwrap();

        let loaded = load_settings(&path, &secrets).unwrap();

        assert_eq!(CREDENTIAL_TARGET, "DiskLens/AI/OpenAICompatible");
        assert!(!loaded.configured);
        assert_eq!(
            secrets
                .read("Pinkbin/AI/OpenAICompatible")
                .unwrap()
                .as_deref(),
            Some("legacy-secret")
        );
    }

    #[test]
    fn api_key_is_kept_out_of_the_settings_file() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("advisor.json");
        let secrets = MemorySecrets::default();

        let saved = save_settings(&path, &secrets, input(Some("super-secret"))).unwrap();
        let file = std::fs::read_to_string(path).unwrap();

        assert!(saved.configured);
        assert!(!file.contains("super-secret"));
        assert_eq!(
            secrets.read(CREDENTIAL_TARGET).unwrap().as_deref(),
            Some("super-secret")
        );
    }

    #[test]
    fn blank_key_keeps_the_existing_credential() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("advisor.json");
        let secrets = MemorySecrets::default();
        secrets.write(CREDENTIAL_TARGET, "existing").unwrap();

        save_settings(&path, &secrets, input(None)).unwrap();
        let loaded = load_settings(&path, &secrets).unwrap();

        assert!(loaded.configured);
        assert_eq!(
            secrets.read(CREDENTIAL_TARGET).unwrap().as_deref(),
            Some("existing")
        );
    }

    #[test]
    fn settings_can_be_saved_more_than_once_on_windows() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("advisor.json");
        let secrets = MemorySecrets::default();
        save_settings(&path, &secrets, input(Some("existing"))).unwrap();

        let mut updated = input(None);
        updated.model = "updated-model".into();
        let saved = save_settings(&path, &secrets, updated).unwrap();

        assert_eq!(saved.model, "updated-model");
        assert_eq!(
            secrets.read(CREDENTIAL_TARGET).unwrap().as_deref(),
            Some("existing")
        );
    }

    #[test]
    fn invalid_timeout_is_rejected_before_any_write() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("advisor.json");
        let secrets = MemorySecrets::default();
        let mut invalid = input(Some("secret"));
        invalid.timeout_seconds = 121;

        let error = save_settings(&path, &secrets, invalid).unwrap_err();

        assert!(error.to_string().contains("5..=120"));
        assert!(!path.exists());
        assert!(secrets.read(CREDENTIAL_TARGET).unwrap().is_none());
    }
}
