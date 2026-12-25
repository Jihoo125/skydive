use crate::error::{AppError, AppResult};
use crate::logging::DiagnosticLogger;
use crate::models::{VaultEntryMetadata, VaultUpsertRequest};
use crate::storage::credentials::CredentialStore;
use crate::storage::Database;
use chrono::Utc;
use std::sync::Arc;

/// Encrypted desktop/sudo/app credential vault backed by Windows Credential Manager.
/// Secret values are never stored in SQLite and never returned to the frontend WebView.
#[derive(Clone)]
pub struct CredentialVault {
    db: Database,
    credentials: Arc<dyn CredentialStore>,
    logger: DiagnosticLogger,
}

impl CredentialVault {
    pub fn new(
        db: Database,
        credentials: Arc<dyn CredentialStore>,
        logger: DiagnosticLogger,
    ) -> Self {
        Self {
            db,
            credentials,
            logger,
        }
    }

    fn cred_key(entry_id: &str) -> String {
        format!("vault:{}", entry_id)
    }

    fn hydrate(&self, mut entry: VaultEntryMetadata) -> VaultEntryMetadata {
        entry.has_secret = self.credentials.has_secret(&Self::cred_key(&entry.id));
        entry
    }

    pub fn list_entries(&self) -> AppResult<Vec<VaultEntryMetadata>> {
        let rows = self.db.list_vault_entries()?;
        Ok(rows.into_iter().map(|e| self.hydrate(e)).collect())
    }

    pub fn upsert_entry(&self, req: VaultUpsertRequest) -> AppResult<VaultEntryMetadata> {
        let label = req.label.trim().to_string();
        if label.is_empty() {
            return Err(AppError::InvalidInput("Vault entry label is required".into()));
        }

        let now = Utc::now();
        let id = req
            .id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

        let existing = self.db.get_vault_entry(&id)?;
        let created_at = existing.map(|e| e.created_at).unwrap_or(now);

        let hints: Vec<String> = req
            .match_hints
            .into_iter()
            .map(|h| h.trim().to_string())
            .filter(|h| !h.is_empty())
            .collect();

        let meta = VaultEntryMetadata {
            id: id.clone(),
            label: label.clone(),
            username: req.username.map(|u| u.trim().to_string()).filter(|u| !u.is_empty()),
            match_hints: hints,
            notes: req.notes.trim().to_string(),
            has_secret: false,
            created_at,
            updated_at: now,
        };

        self.db.upsert_vault_entry(&meta)?;

        if let Some(secret) = req.secret {
            let key = Self::cred_key(&id);
            if secret.is_empty() {
                self.credentials.delete_secret(&key)?;
            } else {
                self.credentials.set_secret(&key, &secret)?;
            }
        }

        self.logger
            .info("vault", format!("Saved encrypted vault entry '{}'", label));
        Ok(self.hydrate(meta))
    }

    pub fn delete_entry(&self, id: &str) -> AppResult<()> {
        let _ = self.credentials.delete_secret(&Self::cred_key(id));
        self.db.delete_vault_entry(id)?;
        self.logger
            .info("vault", format!("Deleted vault entry {}", id));
        Ok(())
    }

    /// Reads the raw secret ONLY for internal backend agent execution (never exposed over IPC).
    pub fn resolve_secret(&self, id: &str) -> AppResult<String> {
        let meta = self
            .db
            .get_vault_entry(id)?
            .ok_or_else(|| AppError::InvalidInput(format!("Vault entry '{}' not found", id)))?;
        let secret = self
            .credentials
            .get_secret(&Self::cred_key(id))?
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                AppError::Credential(format!(
                    "Vault entry '{}' has no stored secret value",
                    meta.label
                ))
            })?;
        self.logger.info(
            "vault",
            format!("Resolved encrypted secret for vault entry '{}' (redacted)", meta.label),
        );
        Ok(secret)
    }

    /// Finds vault entries whose hints, label, or username match an agent clarification question.
    pub fn find_matching_entries(&self, question: &str) -> Vec<VaultEntryMetadata> {
        let lower_q = question.to_ascii_lowercase();
        let all = self.list_entries().unwrap_or_default();
        let mut scored: Vec<(usize, VaultEntryMetadata)> = all
            .into_iter()
            .filter(|e| e.has_secret)
            .map(|e| {
                let mut score = 0usize;
                if lower_q.contains(&e.label.to_ascii_lowercase()) {
                    score += 3;
                }
                if let Some(u) = &e.username {
                    if !u.is_empty() && lower_q.contains(&u.to_ascii_lowercase()) {
                        score += 3;
                    }
                }
                for hint in &e.match_hints {
                    if lower_q.contains(&hint.to_ascii_lowercase()) {
                        score += 2;
                    }
                }
                (score, e)
            })
            .collect();

        scored.sort_by(|a, b| b.0.cmp(&a.0));
        // Return matched entries first; if none specifically matched, still offer all stored entries so user can pick in 1 click
        let matched: Vec<VaultEntryMetadata> = scored
            .iter()
            .filter(|(s, _)| *s > 0)
            .map(|(_, e)| e.clone())
            .collect();
        if !matched.is_empty() {
            matched
        } else {
            scored.into_iter().take(5).map(|(_, e)| e).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::credentials::MemoryCredentialStore;

    #[test]
    fn vault_stores_encrypted_secrets_and_matches_questions() {
        let db = Database::open_in_memory().unwrap();
        let creds = Arc::new(MemoryCredentialStore::new());
        let vault = CredentialVault::new(db, creds, DiagnosticLogger::new(None));

        let saved = vault
            .upsert_entry(VaultUpsertRequest {
                id: None,
                label: "Ubuntu WSL sudo".into(),
                username: Some("iris8".into()),
                match_hints: vec!["sudo".into(), "ubuntu".into(), "wsl".into()],
                notes: "Local WSL2 admin password".into(),
                secret: Some("VaultTestSecret#99".into()),
            })
            .unwrap();
        assert!(saved.has_secret);

        let matches = vault.find_matching_entries("What is the sudo password for iris8 in Ubuntu?");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].id, saved.id);

        assert_eq!(vault.resolve_secret(&saved.id).unwrap(), "VaultTestSecret#99");

        vault.delete_entry(&saved.id).unwrap();
        assert!(vault.list_entries().unwrap().is_empty());
    }
}
