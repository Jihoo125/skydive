use crate::error::{AppError, AppResult};
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use rand::rngs::OsRng;
use rand::RngCore;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use zeroize::Zeroizing;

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

/// In-memory credential store used strictly in isolated automated unit/integration tests.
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

/// Fail-closed credential store returned when no OS-backed secure secret storage is available.
/// Never silently writes secrets to plaintext or unauthenticated/weakly-keyed files.
pub struct UnavailableCredentialStore {
    reason: String,
}

impl UnavailableCredentialStore {
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

impl CredentialStore for UnavailableCredentialStore {
    fn set_secret(&self, _key: &str, _secret: &str) -> AppResult<()> {
        Err(AppError::Credential(self.reason.clone()))
    }

    fn get_secret(&self, _key: &str) -> AppResult<Option<String>> {
        Err(AppError::Credential(self.reason.clone()))
    }

    fn delete_secret(&self, _key: &str) -> AppResult<()> {
        Err(AppError::Credential(self.reason.clone()))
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

/// Supplies a genuinely OS-protected 256-bit master key for authenticated file encryption.
/// Implementations MUST fail closed when secure key storage is unavailable.
pub trait MasterKeyProvider: Send + Sync {
    fn load_or_create_key(&self) -> AppResult<Zeroizing<[u8; 32]>>;
    fn load_existing_key(&self) -> AppResult<Option<Zeroizing<[u8; 32]>>>;
}

/// Windows DPAPI-sealed 256-bit master key provider (`CryptProtectData` / `CryptUnprotectData`).
#[cfg(windows)]
pub struct DpapiMasterKeyProvider {
    key_blob_path: std::path::PathBuf,
}

#[cfg(windows)]
impl DpapiMasterKeyProvider {
    pub fn new(key_blob_path: std::path::PathBuf) -> Self {
        Self { key_blob_path }
    }
}

#[cfg(windows)]
impl MasterKeyProvider for DpapiMasterKeyProvider {
    fn load_existing_key(&self) -> AppResult<Option<Zeroizing<[u8; 32]>>> {
        if !self.key_blob_path.exists() {
            return Ok(None);
        }
        let sealed = std::fs::read(&self.key_blob_path)
            .map_err(|e| AppError::Credential(format!("Failed reading DPAPI key blob: {}", e)))?;
        let raw = Zeroizing::new(dpapi::unprotect(&sealed)?);
        if raw.len() != 32 {
            return Err(AppError::Credential(
                "DPAPI-protected master key has invalid length".into(),
            ));
        }
        let mut key = Zeroizing::new([0u8; 32]);
        key.copy_from_slice(&raw);
        Ok(Some(key))
    }

    fn load_or_create_key(&self) -> AppResult<Zeroizing<[u8; 32]>> {
        if let Some(existing) = self.load_existing_key()? {
            return Ok(existing);
        }
        let mut key = Zeroizing::new([0u8; 32]);
        OsRng.fill_bytes(&mut *key);
        let sealed = dpapi::protect(&*key)?;
        if let Some(parent) = self.key_blob_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&self.key_blob_path, sealed)?;
        Ok(key)
    }
}

/// Standard AES-256-GCM authenticated encrypted credential file store.
/// Every write generates a fresh 96-bit CSPRNG nonce (`OsRng`) and binds the format header as AAD.
/// Requires a genuinely protected 256-bit key from a `MasterKeyProvider` and fails closed on
/// missing keys, corrupted headers, or GCM authentication tag mismatches.
pub struct AeadEncryptedFileCredentialStore {
    file_path: std::path::PathBuf,
    key_provider: Arc<dyn MasterKeyProvider>,
    lock: std::sync::Mutex<()>,
}

const AEAD_MAGIC: &[u8; 4] = b"OSK2";
const AEAD_AAD: &[u8] = b"OpenSkydive:CredStore:AES-256-GCM:v2";
const AEAD_NONCE_LEN: usize = 12;

impl AeadEncryptedFileCredentialStore {
    pub fn new(file_path: std::path::PathBuf, key_provider: Arc<dyn MasterKeyProvider>) -> Self {
        Self {
            file_path,
            key_provider,
            lock: std::sync::Mutex::new(()),
        }
    }

    fn load_map(&self) -> AppResult<HashMap<String, String>> {
        if !self.file_path.exists() {
            // Still probe key provider on read so unavailable key storage fails closed consistently
            let _ = self.key_provider.load_existing_key()?;
            return Ok(HashMap::new());
        }

        let key_bytes = self.key_provider.load_existing_key()?.ok_or_else(|| {
            AppError::Credential(
                "Encrypted credential file exists, but no protected master key is available in OS key storage.".into(),
            )
        })?;

        let raw = std::fs::read(&self.file_path)
            .map_err(|e| AppError::Credential(format!("Failed reading credential file: {}", e)))?;

        // Minimum: 4-byte magic + 12-byte nonce + 16-byte GCM tag
        if raw.len() < AEAD_MAGIC.len() + AEAD_NONCE_LEN + 16 || &raw[..4] != AEAD_MAGIC {
            return Err(AppError::Credential(
                "Credential store file header is invalid or uses an unsupported legacy format."
                    .into(),
            ));
        }

        let nonce = Nonce::from_slice(&raw[4..4 + AEAD_NONCE_LEN]);
        let ciphertext = &raw[4 + AEAD_NONCE_LEN..];

        let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&*key_bytes));
        let plaintext = Zeroizing::new(
            cipher
                .decrypt(
                    nonce,
                    Payload {
                        msg: ciphertext,
                        aad: AEAD_AAD,
                    },
                )
                .map_err(|_| {
                    AppError::Credential(
                        "Failed to authenticate/decrypt credential store (wrong key or tampered data)."
                            .into(),
                    )
                })?,
        );

        serde_json::from_slice(&plaintext).map_err(|_| {
            AppError::Credential("Decrypted credential store payload is malformed JSON".into())
        })
    }

    fn save_map(&self, map: &HashMap<String, String>) -> AppResult<()> {
        let key_bytes = self.key_provider.load_or_create_key()?;

        if let Some(parent) = self.file_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let plaintext = Zeroizing::new(serde_json::to_vec(map)?);
        let mut nonce_bytes = [0u8; AEAD_NONCE_LEN];
        OsRng.fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);

        let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&*key_bytes));
        let ciphertext = cipher
            .encrypt(
                nonce,
                Payload {
                    msg: plaintext.as_slice(),
                    aad: AEAD_AAD,
                },
            )
            .map_err(|_| AppError::Credential("AES-256-GCM encryption failed".into()))?;

        let mut blob = Vec::with_capacity(AEAD_MAGIC.len() + AEAD_NONCE_LEN + ciphertext.len());
        blob.extend_from_slice(AEAD_MAGIC);
        blob.extend_from_slice(&nonce_bytes);
        blob.extend_from_slice(&ciphertext);

        let tmp_path = self.file_path.with_extension("enc.tmp");
        std::fs::write(&tmp_path, &blob)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(&tmp_path, &self.file_path)?;
        Ok(())
    }
}

impl CredentialStore for AeadEncryptedFileCredentialStore {
    fn set_secret(&self, key: &str, secret: &str) -> AppResult<()> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| AppError::Credential("Credential lock poisoned".into()))?;
        let mut map = self.load_map()?;
        if secret.is_empty() {
            map.remove(key);
        } else {
            map.insert(key.to_string(), secret.to_string());
        }
        self.save_map(&map)
    }

    fn get_secret(&self, key: &str) -> AppResult<Option<String>> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| AppError::Credential("Credential lock poisoned".into()))?;
        let map = self.load_map()?;
        Ok(map.get(key).cloned())
    }

    fn delete_secret(&self, key: &str) -> AppResult<()> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| AppError::Credential("Credential lock poisoned".into()))?;
        let mut map = self.load_map()?;
        if map.remove(key).is_some() {
            self.save_map(&map)?;
        }
        Ok(())
    }
}

/// Linux OS-keyring credential store backed strictly by Freedesktop Secret Service
/// (`secret-tool` / GNOME Keyring / KWallet).
/// Fails closed if no active Secret Service keyring is available — never silently falls back
/// to an unprotected or machine-id-keyed local file.
#[cfg(target_os = "linux")]
pub struct LinuxCredentialStore {
    namespace: String,
}

#[cfg(target_os = "linux")]
impl LinuxCredentialStore {
    pub fn new(namespace: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
        }
    }

    fn ensure_secret_service() -> AppResult<()> {
        let has_dbus = std::env::var("DBUS_SESSION_BUS_ADDRESS")
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false);
        if !has_dbus {
            return Err(AppError::Credential(
                "Linux Secret Service unavailable: DBUS_SESSION_BUS_ADDRESS is not set. Refusing to store secrets without a secure OS keyring (install and start gnome-keyring or kwallet with libsecret-tools).".into(),
            ));
        }
        let ok = std::process::Command::new("secret-tool")
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !ok {
            return Err(AppError::Credential(
                "Linux Secret Service CLI ('secret-tool') not found. Refusing to fall back to unprotected local storage. Install it via: sudo apt install libsecret-tools gnome-keyring".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
impl CredentialStore for LinuxCredentialStore {
    fn set_secret(&self, key: &str, secret: &str) -> AppResult<()> {
        if secret.is_empty() {
            return self.delete_secret(key);
        }
        Self::ensure_secret_service()?;

        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut child = Command::new("secret-tool")
            .args([
                "store",
                &format!("--label=Open Skydive ({})", key),
                "application",
                &self.namespace,
                "account",
                key,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                AppError::Credential(format!(
                    "Failed launching 'secret-tool' for Linux Secret Service: {}",
                    e
                ))
            })?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(secret.as_bytes()).map_err(|e| {
                AppError::Credential(format!("Failed piping secret to 'secret-tool': {}", e))
            })?;
        }

        let output = child.wait_with_output().map_err(|e| {
            AppError::Credential(format!("Failed waiting for 'secret-tool': {}", e))
        })?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(AppError::Credential(format!(
                "Linux Secret Service refused to store secret (is your desktop keyring unlocked?): {}",
                if stderr.is_empty() { "unknown error".into() } else { stderr }
            )));
        }
        Ok(())
    }

    fn get_secret(&self, key: &str) -> AppResult<Option<String>> {
        Self::ensure_secret_service()?;
        let out = std::process::Command::new("secret-tool")
            .args(["lookup", "application", &self.namespace, "account", key])
            .output()
            .map_err(|e| {
                AppError::Credential(format!(
                    "Failed querying Linux Secret Service ('secret-tool'): {}",
                    e
                ))
            })?;

        if out.status.success() {
            let val = String::from_utf8_lossy(&out.stdout)
                .trim_end_matches(['\r', '\n'])
                .to_string();
            if val.is_empty() {
                Ok(None)
            } else {
                Ok(Some(val))
            }
        } else {
            // secret-tool exits 1 with empty stderr when key is simply not found; non-empty stderr signals keyring error
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if stderr.is_empty() {
                Ok(None)
            } else {
                Err(AppError::Credential(format!(
                    "Linux Secret Service lookup failed: {}",
                    stderr
                )))
            }
        }
    }

    fn delete_secret(&self, key: &str) -> AppResult<()> {
        Self::ensure_secret_service()?;
        let out = std::process::Command::new("secret-tool")
            .args(["clear", "application", &self.namespace, "account", key])
            .output()
            .map_err(|e| {
                AppError::Credential(format!(
                    "Failed clearing secret in Linux Secret Service: {}",
                    e
                ))
            })?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if !stderr.is_empty() {
                return Err(AppError::Credential(format!(
                    "Linux Secret Service clear failed: {}",
                    stderr
                )));
            }
        }
        Ok(())
    }
}

/// macOS OS-keyring credential store backed natively by macOS Keychain (`/usr/bin/security`).
/// Uses `security -i` stdin piping with `-X <hex>` so secrets never appear in `ps` process arguments
/// and special characters/newlines are preserved losslessly. Fails closed if Keychain is unavailable.
#[cfg(target_os = "macos")]
pub struct MacOsCredentialStore {
    namespace: String,
}

#[cfg(target_os = "macos")]
impl MacOsCredentialStore {
    pub fn new(namespace: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
        }
    }

    fn hex_encode(bytes: &[u8]) -> String {
        let mut s = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            s.push_str(&format!("{:02x}", b));
        }
        s
    }

    fn sanitize_key(key: &str) -> AppResult<String> {
        let trimmed = key.trim();
        if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c == '"' || c == '\\') {
            return Err(AppError::Credential(
                "Invalid credential key name for macOS Keychain.".into(),
            ));
        }
        Ok(trimmed.to_string())
    }
}

#[cfg(target_os = "macos")]
impl CredentialStore for MacOsCredentialStore {
    fn set_secret(&self, key: &str, secret: &str) -> AppResult<()> {
        if secret.is_empty() {
            return self.delete_secret(key);
        }
        let safe_key = Self::sanitize_key(key)?;
        let hex_val = Self::hex_encode(secret.as_bytes());
        let cmd_line = format!(
            "add-generic-password -U -s \"{}\" -a \"{}\" -X {}\n",
            self.namespace, safe_key, hex_val
        );

        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut child = Command::new("/usr/bin/security")
            .arg("-i")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                AppError::Credential(format!(
                    "Failed launching macOS Keychain CLI (/usr/bin/security): {}",
                    e
                ))
            })?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(cmd_line.as_bytes()).map_err(|e| {
                AppError::Credential(format!("Failed writing command to macOS Keychain: {}", e))
            })?;
        }

        let output = child.wait_with_output().map_err(|e| {
            AppError::Credential(format!("Failed waiting for macOS Keychain: {}", e))
        })?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(AppError::Credential(format!(
                "macOS Keychain refused to store secret (is your login keychain unlocked?): {}",
                if stderr.is_empty() {
                    "unknown error".into()
                } else {
                    stderr
                }
            )));
        }
        Ok(())
    }

    fn get_secret(&self, key: &str) -> AppResult<Option<String>> {
        let safe_key = Self::sanitize_key(key)?;
        let out = std::process::Command::new("/usr/bin/security")
            .args([
                "find-generic-password",
                "-s",
                &self.namespace,
                "-a",
                &safe_key,
                "-w",
            ])
            .output()
            .map_err(|e| {
                AppError::Credential(format!(
                    "Failed querying macOS Keychain (/usr/bin/security): {}",
                    e
                ))
            })?;

        if out.status.success() {
            let val = String::from_utf8_lossy(&out.stdout)
                .trim_end_matches(['\r', '\n'])
                .to_string();
            if val.is_empty() {
                Ok(None)
            } else {
                Ok(Some(val))
            }
        } else {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            // Exit status 44 = errSecItemNotFound on macOS Keychain
            if out.status.code() == Some(44)
                || stderr.to_ascii_lowercase().contains("could not be found")
            {
                Ok(None)
            } else {
                Err(AppError::Credential(format!(
                    "macOS Keychain lookup failed: {}",
                    stderr
                )))
            }
        }
    }

    fn delete_secret(&self, key: &str) -> AppResult<()> {
        let safe_key = Self::sanitize_key(key)?;
        let out = std::process::Command::new("/usr/bin/security")
            .args([
                "delete-generic-password",
                "-s",
                &self.namespace,
                "-a",
                &safe_key,
            ])
            .output()
            .map_err(|e| {
                AppError::Credential(format!(
                    "Failed clearing secret in macOS Keychain: {}",
                    e
                ))
            })?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if out.status.code() != Some(44)
                && !stderr.to_ascii_lowercase().contains("could not be found")
                && !stderr.is_empty()
            {
                return Err(AppError::Credential(format!(
                    "macOS Keychain delete failed: {}",
                    stderr
                )));
            }
        }
        Ok(())
    }
}

/// Android Keystore-bridged `MasterKeyProvider` for `AeadEncryptedFileCredentialStore`.
/// Expects a 32-byte key (64 hex chars or base64) unwrapped by the Android Keystore inside the
/// native Android APK (`OPEN_SKYDIVE_ANDROID_KEYSTORE_KEY`). Strictly fails closed if absent so
/// secrets are never written with an unprotected or hardcoded key.
#[cfg(any(target_os = "android", test))]
pub struct AndroidKeystoreMasterKeyProvider {
    env_var: String,
}

#[cfg(any(target_os = "android", test))]
impl AndroidKeystoreMasterKeyProvider {
    pub fn new(env_var: impl Into<String>) -> Self {
        Self {
            env_var: env_var.into(),
        }
    }

    fn decode_key(raw: &str) -> AppResult<Zeroizing<[u8; 32]>> {
        let trimmed = raw.trim();
        if trimmed.len() == 64 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
            let mut key = Zeroizing::new([0u8; 32]);
            for i in 0..32 {
                key[i] = u8::from_str_radix(&trimmed[i * 2..i * 2 + 2], 16)
                    .map_err(|_| AppError::Credential("Invalid hex Android Keystore key".into()))?;
            }
            return Ok(key);
        }
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(trimmed)
            .map_err(|_| {
                AppError::Credential(
                    "OPEN_SKYDIVE_ANDROID_KEYSTORE_KEY must be 64 hex chars or 32-byte base64".into(),
                )
            })?;
        if bytes.len() != 32 {
            return Err(AppError::Credential(
                "Android Keystore master key must decode to exactly 32 bytes (256 bits)".into(),
            ));
        }
        let mut key = Zeroizing::new([0u8; 32]);
        key.copy_from_slice(&bytes);
        Ok(key)
    }
}

#[cfg(any(target_os = "android", test))]
impl MasterKeyProvider for AndroidKeystoreMasterKeyProvider {
    fn load_or_create_key(&self) -> AppResult<Zeroizing<[u8; 32]>> {
        let raw = std::env::var(&self.env_var).map_err(|_| {
            AppError::Credential(format!(
                "Android Keystore master key unavailable ({} not provided by host APK). Refusing insecure plaintext fallback.",
                self.env_var
            ))
        })?;
        Self::decode_key(&raw)
    }

    fn load_existing_key(&self) -> AppResult<Option<Zeroizing<[u8; 32]>>> {
        match std::env::var(&self.env_var) {
            Ok(raw) if !raw.trim().is_empty() => Ok(Some(Self::decode_key(&raw)?)),
            _ => Ok(None),
        }
    }
}

/// Creates the default platform credential store. Fails closed if the OS has no secure store.
pub fn default_credential_store() -> Arc<dyn CredentialStore> {
    #[cfg(windows)]
    {
        Arc::new(WindowsCredentialStore::new("OpenSkydive"))
    }
    #[cfg(target_os = "linux")]
    {
        Arc::new(LinuxCredentialStore::new("OpenSkydive"))
    }
    #[cfg(target_os = "macos")]
    {
        Arc::new(MacOsCredentialStore::new("OpenSkydive"))
    }
    #[cfg(target_os = "android")]
    {
        let store_path = crate::cli::default_app_data_dir().join("android_keystore_vault.aead");
        Arc::new(AeadEncryptedFileCredentialStore::new(
            store_path,
            Arc::new(AndroidKeystoreMasterKeyProvider::new(
                "OPEN_SKYDIVE_ANDROID_KEYSTORE_KEY",
            )),
        ))
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
    {
        Arc::new(UnavailableCredentialStore::new(
            "No OS-backed secure credential storage is configured for this platform.",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestStaticKeyProvider([u8; 32]);

    impl MasterKeyProvider for TestStaticKeyProvider {
        fn load_or_create_key(&self) -> AppResult<Zeroizing<[u8; 32]>> {
            Ok(Zeroizing::new(self.0))
        }
        fn load_existing_key(&self) -> AppResult<Option<Zeroizing<[u8; 32]>>> {
            Ok(Some(Zeroizing::new(self.0)))
        }
    }

    struct FailingKeyProvider;

    impl MasterKeyProvider for FailingKeyProvider {
        fn load_or_create_key(&self) -> AppResult<Zeroizing<[u8; 32]>> {
            Err(AppError::Credential("OS keyring unavailable".into()))
        }
        fn load_existing_key(&self) -> AppResult<Option<Zeroizing<[u8; 32]>>> {
            Err(AppError::Credential("OS keyring unavailable".into()))
        }
    }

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

    #[cfg(windows)]
    #[test]
    fn windows_dpapi_master_key_provider_protects_aead_store() {
        let dir = tempfile::tempdir().unwrap();
        let key_path = dir.path().join("master.dpapi");
        let cred_path = dir.path().join("creds.enc");
        let provider = Arc::new(DpapiMasterKeyProvider::new(key_path.clone()));
        let store = AeadEncryptedFileCredentialStore::new(cred_path.clone(), provider.clone());

        store.set_secret("ep:dpapi", "sk-dpapi-aead-999").unwrap();
        assert!(key_path.exists());
        assert_eq!(
            store.get_secret("ep:dpapi").unwrap().as_deref(),
            Some("sk-dpapi-aead-999")
        );

        let store2 = AeadEncryptedFileCredentialStore::new(cred_path, provider);
        assert_eq!(
            store2.get_secret("ep:dpapi").unwrap().as_deref(),
            Some("sk-dpapi-aead-999")
        );
    }

    #[test]
    fn aead_encrypted_file_store_roundtrip_fresh_nonces_and_tamper_detection() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".credentials.enc");
        let key_a = Arc::new(TestStaticKeyProvider([0x42u8; 32]));
        let store = AeadEncryptedFileCredentialStore::new(path.clone(), key_a.clone());
        let secret = "sk-aead-authenticated-secret-999888";

        store.set_secret("endpoint:ep1", secret).unwrap();
        let first_blob = std::fs::read(&path).unwrap();
        assert_eq!(&first_blob[..4], b"OSK2");
        assert!(!String::from_utf8_lossy(&first_blob).contains("sk-aead-authenticated"));
        assert_eq!(
            store.get_secret("endpoint:ep1").unwrap().as_deref(),
            Some(secret)
        );

        // Writing again produces a distinct fresh 96-bit nonce
        store.set_secret("endpoint:ep1", secret).unwrap();
        let second_blob = std::fs::read(&path).unwrap();
        assert_ne!(&first_blob[4..16], &second_blob[4..16]);

        // Wrong key MUST fail authentication
        let wrong_key = Arc::new(TestStaticKeyProvider([0x99u8; 32]));
        let wrong_store = AeadEncryptedFileCredentialStore::new(path.clone(), wrong_key);
        assert!(wrong_store.get_secret("endpoint:ep1").is_err());

        // Flipping 1 bit in ciphertext MUST fail GCM tag authentication
        let mut tampered = second_blob.clone();
        let last_idx = tampered.len() - 1;
        tampered[last_idx] ^= 0x01;
        std::fs::write(&path, &tampered).unwrap();
        assert!(store.get_secret("endpoint:ep1").is_err());

        // Restore valid ciphertext and verify delete works cleanly
        std::fs::write(&path, &second_blob).unwrap();
        store.delete_secret("endpoint:ep1").unwrap();
        assert_eq!(store.get_secret("endpoint:ep1").unwrap(), None);
    }

    #[test]
    fn credential_stores_fail_closed_when_secure_key_storage_unavailable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".credentials.enc");
        let store = AeadEncryptedFileCredentialStore::new(
            path.clone(),
            Arc::new(FailingKeyProvider),
        );

        assert!(store.set_secret("endpoint:ep1", "sk-secret").is_err());
        assert!(store.get_secret("endpoint:ep1").is_err());
        assert!(!path.exists(), "must never write fallback file when key storage fails");

        let unavail = UnavailableCredentialStore::new("No OS keyring");
        assert!(unavail.set_secret("k", "v").is_err());
        assert!(unavail.get_secret("k").is_err());
        assert!(unavail.delete_secret("k").is_err());
    }

    #[test]
    fn android_keystore_provider_decodes_valid_keys_and_fails_closed_when_missing() {
        let missing = AndroidKeystoreMasterKeyProvider::new("OPEN_SKYDIVE_TEST_MISSING_KEY_VAR");
        assert!(missing.load_or_create_key().is_err());
        assert!(missing.load_existing_key().unwrap().is_none());

        let hex_key = "11".repeat(32);
        let decoded = AndroidKeystoreMasterKeyProvider::decode_key(&hex_key).unwrap();
        assert_eq!(*decoded, [0x11u8; 32]);
        assert!(AndroidKeystoreMasterKeyProvider::decode_key("too-short").is_err());
    }
}
