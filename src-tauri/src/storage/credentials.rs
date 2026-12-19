use crate::error::{AppError, AppResult};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

/// Abstract secure credential storage backend.
/// Secrets are keyed by logical ID (e.g. `endpoint:<uuid>` or `voice:api_key`).
pub trait CredentialStore: Send + Sync {
    fn set_secret(&self, key: &str, secret: &str) -> AppResult<()>;
    fn get_secret(&self, key: &str) -> AppResult<Option<String>>;
    fn delete_secret(&self, key: &str) -> AppResult<()>;
    fn has_secret(&self, key: &str) -> bool {
        self.get_secret(key)
            .ok()
            .flatten()
            .map(|s| !s.is_empty())
            .unwrap_or(false)
    }
}

/// In-memory credential store used in isolated automated tests.
#[derive(Default, Clone)]
pub struct MemoryCredentialStore {
    inner: Arc<RwLock<HashMap<String, String>>>,
}

impl MemoryCredentialStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl CredentialStore for MemoryCredentialStore {
    fn set_secret(&self, key: &str, secret: &str) -> AppResult<()> {
        let mut map = self
            .inner
            .write()
            .map_err(|_| AppError::Credential("Lock poisoned".into()))?;
        if secret.is_empty() {
            map.remove(key);
        } else {
            map.insert(key.to_string(), secret.to_string());
        }
        Ok(())
    }

    fn get_secret(&self, key: &str) -> AppResult<Option<String>> {
        let map = self
            .inner
            .read()
            .map_err(|_| AppError::Credential("Lock poisoned".into()))?;
        Ok(map.get(key).cloned())
    }

    fn delete_secret(&self, key: &str) -> AppResult<()> {
        let mut map = self
            .inner
            .write()
            .map_err(|_| AppError::Credential("Lock poisoned".into()))?;
        map.remove(key);
        Ok(())
    }
}

/// Windows Credential Manager backed credential store (`CredWriteW` / `CredReadW` / `CredDeleteW`).
#[cfg(windows)]
pub struct WindowsCredentialStore {
    namespace: String,
}

#[cfg(windows)]
impl WindowsCredentialStore {
    pub fn new(namespace: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
        }
    }

    fn target_name(&self, key: &str) -> Vec<u16> {
        format!("{}:{}", self.namespace, key)
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect()
    }
}

#[cfg(windows)]
impl CredentialStore for WindowsCredentialStore {
    fn set_secret(&self, key: &str, secret: &str) -> AppResult<()> {
        if secret.is_empty() {
            return self.delete_secret(key);
        }

        use windows::core::PWSTR;
        use windows::Win32::Security::Credentials::{
            CredWriteW, CREDENTIALW, CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
        };

        let mut target = self.target_name(key);
        let mut user = "open-skydive\0".encode_utf16().collect::<Vec<u16>>();
        let mut blob = secret.as_bytes().to_vec();

        if blob.len() > 2560 {
            return Err(AppError::Credential(
                "Secret exceeds Windows Credential Manager maximum size (2560 bytes)".into(),
            ));
        }

        let cred = CREDENTIALW {
            Flags: CRED_FLAGS(0),
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target.as_mut_ptr()),
            Comment: PWSTR::null(),
            LastWritten: Default::default(),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: std::ptr::null_mut(),
            TargetAlias: PWSTR::null(),
            UserName: PWSTR(user.as_mut_ptr()),
        };

        unsafe {
            CredWriteW(&cred, 0).map_err(|e| {
                AppError::Credential(format!(
                    "Failed to store secret in Windows Credential Manager: {}",
                    e.message()
                ))
            })?;
        }
        Ok(())
    }

    fn get_secret(&self, key: &str) -> AppResult<Option<String>> {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::ERROR_NOT_FOUND;
        use windows::Win32::Security::Credentials::{
            CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC,
        };

        let target = self.target_name(key);
        let mut cred_ptr: *mut CREDENTIALW = std::ptr::null_mut();

        let result = unsafe {
            CredReadW(
                PCWSTR(target.as_ptr()),
                CRED_TYPE_GENERIC,
                0,
                &mut cred_ptr,
            )
        };

        if let Err(err) = result {
            if err.code() == ERROR_NOT_FOUND.to_hresult() {
                return Ok(None);
            }
            return Err(AppError::Credential(format!(
                "Failed to read secret from Windows Credential Manager: {}",
                err.message()
            )));
        }

        let secret = unsafe {
            let cred = &*cred_ptr;
            let bytes = if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize)
                    .to_vec()
            };
            CredFree(cred_ptr as *const _);
            String::from_utf8(bytes)
                .map_err(|_| AppError::Credential("Stored credential is not valid UTF-8".into()))?
        };

        Ok(Some(secret))
    }

    fn delete_secret(&self, key: &str) -> AppResult<()> {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::ERROR_NOT_FOUND;
        use windows::Win32::Security::Credentials::{CredDeleteW, CRED_TYPE_GENERIC};

        let target = self.target_name(key);
        let result = unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, 0) };
        if let Err(err) = result {
            if err.code() != ERROR_NOT_FOUND.to_hresult() {
                return Err(AppError::Credential(format!(
                    "Failed to delete secret from Windows Credential Manager: {}",
                    err.message()
                )));
            }
        }
        Ok(())
    }
}

/// DPAPI encryption helpers (`CryptProtectData` / `CryptUnprotectData`) for local user-scoped secret blobs.
#[cfg(windows)]
pub mod dpapi {
    use crate::error::{AppError, AppResult};
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB,
    };

    pub fn protect(plaintext: &[u8]) -> AppResult<Vec<u8>> {
        let mut input_bytes = plaintext.to_vec();
        let input_blob = CRYPT_INTEGER_BLOB {
            cbData: input_bytes.len() as u32,
            pbData: input_bytes.as_mut_ptr(),
        };
        let mut output_blob = CRYPT_INTEGER_BLOB::default();

        unsafe {
            CryptProtectData(&input_blob, None, None, None, None, 0, &mut output_blob).map_err(
                |e| AppError::Credential(format!("DPAPI CryptProtectData failed: {}", e.message())),
            )?;

            let result = std::slice::from_raw_parts(output_blob.pbData, output_blob.cbData as usize)
                .to_vec();
            let _ = LocalFree(HLOCAL(output_blob.pbData as *mut _));
            Ok(result)
        }
    }

    pub fn unprotect(ciphertext: &[u8]) -> AppResult<Vec<u8>> {
        let mut input_bytes = ciphertext.to_vec();
        let input_blob = CRYPT_INTEGER_BLOB {
            cbData: input_bytes.len() as u32,
            pbData: input_bytes.as_mut_ptr(),
        };
        let mut output_blob = CRYPT_INTEGER_BLOB::default();

        unsafe {
            CryptUnprotectData(&input_blob, None, None, None, None, 0, &mut output_blob).map_err(
                |e| {
                    AppError::Credential(format!(
                        "DPAPI CryptUnprotectData failed: {}",
                        e.message()
                    ))
                },
            )?;

            let result = std::slice::from_raw_parts(output_blob.pbData, output_blob.cbData as usize)
                .to_vec();
            let _ = LocalFree(HLOCAL(output_blob.pbData as *mut _));
            Ok(result)
        }
    }
}

/// Creates the default platform credential store.
pub fn default_credential_store() -> Arc<dyn CredentialStore> {
    #[cfg(windows)]
    {
        Arc::new(WindowsCredentialStore::new("OpenSkydive"))
    }
    #[cfg(not(windows))]
    {
        Arc::new(MemoryCredentialStore::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_credential_store_crud() {
        let store = MemoryCredentialStore::new();
        assert!(!store.has_secret("ep1"));
        store.set_secret("ep1", "sk-test-secret-123").unwrap();
        assert!(store.has_secret("ep1"));
        assert_eq!(
            store.get_secret("ep1").unwrap().as_deref(),
            Some("sk-test-secret-123")
        );
        store.delete_secret("ep1").unwrap();
        assert_eq!(store.get_secret("ep1").unwrap(), None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_credential_manager_roundtrip_and_cleanup() {
        let store = WindowsCredentialStore::new("OpenSkydiveTest");
        let key = format!("unit-{}", uuid::Uuid::new_v4());
        let secret = "sk-wincred-test-9876543210";

        store.set_secret(&key, secret).unwrap();
        let read_back = store.get_secret(&key).unwrap();
        assert_eq!(read_back.as_deref(), Some(secret));

        store.delete_secret(&key).unwrap();
        let after_delete = store.get_secret(&key).unwrap();
        assert_eq!(after_delete, None);
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_roundtrip_encrypts_and_decrypts() {
        let secret = b"dpapi-secret-token-for-open-skydive";
        let encrypted = dpapi::protect(secret).unwrap();
        assert_ne!(encrypted, secret);
        assert!(!String::from_utf8_lossy(&encrypted).contains("dpapi-secret"));

        let decrypted = dpapi::unprotect(&encrypted).unwrap();
        assert_eq!(decrypted, secret);
    }
}
