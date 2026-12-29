//! 假账号档案（`data/fake_account.json`）。

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{CodexsError, Result};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Account {
    pub account_id: String,
    pub user_id: String,
    pub account_user_id: String,
    pub email: String,
    pub plan_type: String,
    pub structure: String,
    pub name: String,
}

impl Account {
    pub fn load(path: &Path) -> Result<Self> {
        let text = CodexsError::read_to_string(path)?;
        let acct: Account = serde_json::from_str(&text).map_err(|source| CodexsError::Json {
            path: path.to_path_buf(),
            source,
        })?;
        acct.validate()?;
        Ok(acct)
    }

    pub fn validate(&self) -> Result<()> {
        for (key, value) in [
            ("account_id", &self.account_id),
            ("user_id", &self.user_id),
            ("account_user_id", &self.account_user_id),
            ("email", &self.email),
            ("plan_type", &self.plan_type),
            ("structure", &self.structure),
        ] {
            if value.trim().is_empty() {
                return Err(CodexsError::Config(format!("账号字段 {key} 为空")));
            }
        }
        Ok(())
    }

    /// 小写化后的档位键（查档位目录用）。
    pub fn plan_key(&self) -> String {
        self.plan_type.trim().to_ascii_lowercase()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let mut text = serde_json::to_string_pretty(self)
            .map_err(|e| CodexsError::Message(format!("序列化账号失败：{e}")))?;
        text.push('\n');
        CodexsError::write_atomic(path, &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let pid = std::process::id();
            let dir = std::env::temp_dir().join(format!("codexs-core-account-{tag}-{pid}-{nanos}"));
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sample_account() -> Account {
        Account {
            account_id: "acc-0001".to_string(),
            user_id: "user-0001".to_string(),
            account_user_id: "acc-user-0001".to_string(),
            email: "dev@example.test".to_string(),
            plan_type: "pro".to_string(),
            structure: "personal".to_string(),
            name: "Dev".to_string(),
        }
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = TempDir::new("roundtrip");
        let path = dir.path().join("nested").join("fake_account.json");
        let acct = sample_account();
        acct.save(&path).unwrap();
        let loaded = Account::load(&path).unwrap();
        assert_eq!(loaded, acct);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.ends_with('\n'));
        assert!(text.contains("\"plan_type\": \"pro\""));
    }

    #[test]
    fn validate_rejects_empty_fields() {
        for field in [
            "account_id",
            "user_id",
            "account_user_id",
            "email",
            "plan_type",
            "structure",
        ] {
            let mut acct = sample_account();
            let slot = match field {
                "account_id" => &mut acct.account_id,
                "user_id" => &mut acct.user_id,
                "account_user_id" => &mut acct.account_user_id,
                "email" => &mut acct.email,
                "plan_type" => &mut acct.plan_type,
                "structure" => &mut acct.structure,
                _ => unreachable!(),
            };
            *slot = "   ".to_string();
            let err = acct.validate().unwrap_err();
            let msg = err.to_string();
            assert!(
                matches!(err, CodexsError::Config(_)),
                "unexpected error: {msg}"
            );
            assert!(msg.contains(field), "error should name {field}: {msg}");
            assert!(msg.contains("为空"), "error should say empty: {msg}");
        }
    }

    #[test]
    fn load_rejects_empty_field_from_file() {
        let dir = TempDir::new("empty-file");
        let path = dir.path().join("fake_account.json");
        let raw = r#"{
          "account_id": "acc-0001",
          "user_id": "user-0001",
          "account_user_id": "acc-user-0001",
          "email": "",
          "plan_type": "pro",
          "structure": "personal",
          "name": "Dev"
        }"#;
        fs::write(&path, raw).unwrap();
        let err = Account::load(&path).unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::Config(_)),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("email"), "error should name email: {msg}");
        assert!(msg.contains("为空"), "error should say empty: {msg}");
    }

    #[test]
    fn load_rejects_invalid_json() {
        let dir = TempDir::new("invalid-json");
        let path = dir.path().join("fake_account.json");
        fs::write(&path, "{ not json").unwrap();
        let err = Account::load(&path).unwrap_err();
        assert!(
            matches!(err, CodexsError::Json { .. }),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn plan_key_lowercases_and_trims() {
        let mut acct = sample_account();
        acct.plan_type = "  ProMAX ".to_string();
        assert_eq!(acct.plan_key(), "promax");
        acct.plan_type = "Plus".to_string();
        assert_eq!(acct.plan_key(), "plus");
    }
}
