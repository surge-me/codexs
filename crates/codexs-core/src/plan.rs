//! 档位目录（`config/plans.toml`）：档位 → 限额窗口。
//!
//! 档位与窗口的对应关系是数据，不是代码：Pro 三档（prolite/pro/promax）只有周窗口，
//! 其余档位是 5 小时 + 周窗口。改档位限额只改 `config/plans.toml`。

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{CodexsError, Result};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PlanCatalog {
    pub plans: Vec<PlanSpec>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PlanSpec {
    /// 档位键，如 `pro`、`plus`、`prolite`、`promax`、`team`。
    pub id: String,
    /// 界面显示名，如 `Pro 200`。
    pub display_name: String,
    /// 档位族，如 `pro` / `plus` / `team` / `free`。
    pub family: String,
    pub primary: WindowSpec,
    #[serde(default)]
    pub secondary: Option<WindowSpec>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct WindowSpec {
    pub limit_window_seconds: u64,
    pub reset_after_seconds: u64,
    #[serde(default)]
    pub used_percent: f64,
}

impl PlanCatalog {
    pub fn load(path: &Path) -> Result<Self> {
        let text = CodexsError::read_to_string(path)?;
        let catalog: PlanCatalog = toml::from_str(&text).map_err(|source| CodexsError::Toml {
            path: path.to_path_buf(),
            source,
        })?;
        catalog.validate(path)?;
        Ok(catalog)
    }

    pub fn validate(&self, path: &Path) -> Result<()> {
        if self.plans.is_empty() {
            return Err(CodexsError::Config(format!(
                "档位目录为空：{}",
                path.display()
            )));
        }
        for p in &self.plans {
            if p.id.trim().is_empty() {
                return Err(CodexsError::Config(format!(
                    "档位目录存在空 id：{}",
                    path.display()
                )));
            }
            if p.primary.limit_window_seconds == 0 {
                return Err(CodexsError::Config(format!(
                    "档位 {} 的 primary.limit_window_seconds 为 0",
                    p.id
                )));
            }
        }
        Ok(())
    }

    /// 按档位键查目录；未知档位返回错误（不静默兜底）。
    pub fn lookup(&self, plan_type: &str) -> Result<&PlanSpec> {
        let key = plan_type.trim().to_ascii_lowercase();
        self.plans
            .iter()
            .find(|p| p.id.eq_ignore_ascii_case(&key))
            .ok_or_else(|| CodexsError::UnknownPlan(plan_type.to_string()))
    }

    pub fn ids(&self) -> Vec<&str> {
        self.plans.iter().map(|p| p.id.as_str()).collect()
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
            let dir = std::env::temp_dir().join(format!("codexs-core-plan-{tag}-{pid}-{nanos}"));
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

    fn window(limit: u64) -> WindowSpec {
        WindowSpec {
            limit_window_seconds: limit,
            reset_after_seconds: limit,
            used_percent: 0.0,
        }
    }

    fn sample_catalog() -> PlanCatalog {
        PlanCatalog {
            plans: vec![
                PlanSpec {
                    id: "pro".to_string(),
                    display_name: "Pro 200".to_string(),
                    family: "pro".to_string(),
                    primary: window(604_800),
                    secondary: None,
                },
                PlanSpec {
                    id: "plus".to_string(),
                    display_name: "Plus".to_string(),
                    family: "plus".to_string(),
                    primary: window(18_000),
                    secondary: Some(window(604_800)),
                },
            ],
        }
    }

    #[test]
    fn lookup_is_case_insensitive() {
        let catalog = sample_catalog();
        assert_eq!(catalog.lookup("pro").unwrap().id, "pro");
        assert_eq!(catalog.lookup("PRO").unwrap().display_name, "Pro 200");
        assert_eq!(catalog.lookup("  Plus ").unwrap().id, "plus");
        assert_eq!(catalog.ids(), vec!["pro", "plus"]);
    }

    #[test]
    fn lookup_unknown_plan_errors() {
        let catalog = sample_catalog();
        let err = catalog.lookup("enterprise").unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::UnknownPlan(ref plan) if plan == "enterprise"),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("未知档位"), "unexpected message: {msg}");
        assert!(msg.contains("enterprise"), "unexpected message: {msg}");
    }

    #[test]
    fn validate_rejects_empty_catalog() {
        let empty = PlanCatalog { plans: Vec::new() };
        let err = empty.validate(Path::new("config/plans.toml")).unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::Config(_)),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("档位目录为空"), "unexpected message: {msg}");

        let dir = TempDir::new("empty");
        let file = dir.path().join("plans.toml");
        fs::write(&file, "plans = []\n").unwrap();
        let err = PlanCatalog::load(&file).unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::Config(_)),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("档位目录为空"), "unexpected message: {msg}");
    }

    #[test]
    fn validate_rejects_zero_window() {
        let mut catalog = sample_catalog();
        catalog.plans[0].primary.limit_window_seconds = 0;
        let err = catalog
            .validate(Path::new("config/plans.toml"))
            .unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::Config(_)),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("pro"), "unexpected message: {msg}");
        assert!(
            msg.contains("limit_window_seconds 为 0"),
            "unexpected message: {msg}"
        );

        let dir = TempDir::new("zero-window");
        let file = dir.path().join("plans.toml");
        fs::write(
            &file,
            r#"
[[plans]]
id = "pro"
display_name = "Pro 200"
family = "pro"

[plans.primary]
limit_window_seconds = 0
reset_after_seconds = 604800
"#,
        )
        .unwrap();
        let err = PlanCatalog::load(&file).unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::Config(_)),
            "unexpected error: {msg}"
        );
        assert!(
            msg.contains("limit_window_seconds 为 0"),
            "unexpected message: {msg}"
        );
    }

    #[test]
    fn validate_rejects_empty_id() {
        let mut catalog = sample_catalog();
        catalog.plans[1].id = "   ".to_string();
        let err = catalog
            .validate(Path::new("config/plans.toml"))
            .unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::Config(_)),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("空 id"), "unexpected message: {msg}");
    }

    #[test]
    fn load_parses_catalog_from_toml() {
        let dir = TempDir::new("load");
        let file = dir.path().join("plans.toml");
        fs::write(
            &file,
            r#"
[[plans]]
id = "pro"
display_name = "Pro 200"
family = "pro"

[plans.primary]
limit_window_seconds = 604800
reset_after_seconds = 604800

[[plans]]
id = "plus"
display_name = "Plus"
family = "plus"

[plans.primary]
limit_window_seconds = 18000
reset_after_seconds = 18000
used_percent = 12.5

[plans.secondary]
limit_window_seconds = 604800
reset_after_seconds = 604800
"#,
        )
        .unwrap();
        let catalog = PlanCatalog::load(&file).unwrap();
        assert_eq!(catalog.ids(), vec!["pro", "plus"]);
        let pro = catalog.lookup("pro").unwrap();
        assert_eq!(pro.primary.limit_window_seconds, 604_800);
        assert_eq!(pro.primary.used_percent, 0.0);
        assert!(pro.secondary.is_none());
        let plus = catalog.lookup("plus").unwrap();
        assert_eq!(plus.primary.used_percent, 12.5);
        let secondary = plus.secondary.as_ref().unwrap();
        assert_eq!(secondary.limit_window_seconds, 604_800);
    }
}
