//! Multi-account profile registry so Personal & multiple Business accounts live inside one app
//! with completely isolated SQLite session/message databases, media caches, and sticker folders.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountProfile {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub phone_hint: String,
    #[serde(default)]
    pub is_business: bool,
    #[serde(default)]
    pub uses_root_dir: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountRegistry {
    pub active_id: String,
    pub accounts: Vec<AccountProfile>,
}

#[derive(Debug, Clone)]
pub struct AccountPaths {
    pub data_dir: PathBuf,
    pub messages_db: PathBuf,
    pub session_db: PathBuf,
    pub media_dir: PathBuf,
    pub stickers_dir: PathBuf,
}

impl AccountRegistry {
    fn manifest_path(root_dir: &Path) -> PathBuf {
        root_dir.join("accounts.json")
    }

    pub fn load_or_init(root_dir: &Path) -> Self {
        let path = Self::manifest_path(root_dir);
        if let Ok(raw) = std::fs::read_to_string(&path) {
            if let Ok(mut reg) = serde_json::from_str::<AccountRegistry>(&raw) {
                if !reg.accounts.is_empty() {
                    if !reg.accounts.iter().any(|a| a.id == reg.active_id) {
                        reg.active_id = reg.accounts[0].id.clone();
                    }
                    return reg;
                }
            }
        }
        // Backward-compatible default profile using existing root directory files
        let reg = Self {
            active_id: "default".to_string(),
            accounts: vec![AccountProfile {
                id: "default".to_string(),
                label: "Primary Account".to_string(),
                phone_hint: String::new(),
                is_business: false,
                uses_root_dir: true,
            }],
        };
        reg.save(root_dir);
        reg
    }

    pub fn save(&self, root_dir: &Path) {
        let _ = std::fs::create_dir_all(root_dir);
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::manifest_path(root_dir), json);
        }
    }

    pub fn active(&self) -> &AccountProfile {
        self.accounts
            .iter()
            .find(|a| a.id == self.active_id)
            .unwrap_or(&self.accounts[0])
    }

    pub fn paths_for(&self, root_dir: &Path, id: &str) -> AccountPaths {
        let uses_root = self
            .accounts
            .iter()
            .find(|a| a.id == id)
            .is_some_and(|a| a.uses_root_dir);
        let base = if uses_root {
            root_dir.to_path_buf()
        } else {
            root_dir.join("accounts").join(id)
        };
        let media_dir = base.join("media");
        let stickers_dir = base.join("stickers");
        let _ = std::fs::create_dir_all(&media_dir);
        let _ = std::fs::create_dir_all(&stickers_dir);
        AccountPaths {
            messages_db: base.join("wa_messages.db"),
            session_db: base.join("wa_session.db"),
            data_dir: base,
            media_dir,
            stickers_dir,
        }
    }

    pub fn add_account(&mut self, root_dir: &Path, label: String) -> AccountProfile {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let id = format!("acct_{nanos}");
        let clean_label = if label.trim().is_empty() {
            format!("Account {}", self.accounts.len() + 1)
        } else {
            label.trim().to_string()
        };
        let profile = AccountProfile {
            id: id.clone(),
            label: clean_label,
            phone_hint: String::new(),
            is_business: false,
            uses_root_dir: false,
        };
        self.accounts.push(profile.clone());
        self.active_id = id;
        self.save(root_dir);
        profile
    }

    pub fn update_active_meta(
        &mut self,
        root_dir: &Path,
        push_name: &str,
        phone_hint: &str,
        is_business: bool,
    ) {
        if let Some(a) = self.accounts.iter_mut().find(|a| a.id == self.active_id) {
            if !push_name.trim().is_empty() {
                a.label = push_name.trim().to_string();
            }
            if !phone_hint.trim().is_empty() {
                a.phone_hint = phone_hint.trim().to_string();
            }
            a.is_business = is_business;
        }
        self.save(root_dir);
    }

    pub fn remove_account(&mut self, root_dir: &Path, id: &str) -> bool {
        if self.accounts.len() <= 1 {
            return false;
        }
        let Some(pos) = self.accounts.iter().position(|a| a.id == id) else {
            return false;
        };
        let removed = self.accounts.remove(pos);
        if self.active_id == id {
            self.active_id = self.accounts[0].id.clone();
        }
        self.save(root_dir);
        cleanup_account_files_with_retry(root_dir.to_path_buf(), removed);
        true
    }
}

/// Deletes an account's SQLite & media files with bounded retry backoff so Windows file locks
/// held briefly by a shutting-down WhatsApp/SQLite worker never leave orphaned DB files behind.
fn cleanup_account_files_with_retry(root_dir: PathBuf, removed: AccountProfile) {
    std::thread::spawn(move || {
        for attempt in 0..16 {
            if attempt > 0 {
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            if !removed.uses_root_dir {
                let dir = root_dir.join("accounts").join(&removed.id);
                if !dir.exists() || std::fs::remove_dir_all(&dir).is_ok() {
                    break;
                }
            } else {
                let mut all_gone = true;
                for base in ["wa_messages.db", "wa_session.db"] {
                    for suffix in ["", "-wal", "-shm"] {
                        let p = root_dir.join(format!("{base}{suffix}"));
                        if p.exists() && std::fs::remove_file(&p).is_err() {
                            all_gone = false;
                        }
                    }
                }
                for sub in ["media", "stickers"] {
                    let d = root_dir.join(sub);
                    if d.exists() && std::fs::remove_dir_all(&d).is_err() {
                        all_gone = false;
                    }
                }
                if all_gone {
                    break;
                }
            }
        }
    });
}
