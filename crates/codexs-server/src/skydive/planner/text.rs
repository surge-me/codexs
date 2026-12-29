//! Planner 文本事件辅助（照 freefall `marker_text` / `text_event`）。

use anyhow::{Result, ensure};
use codexs_core::skydive_config::{PLANNER_INTERVAL_MAX, PLANNER_INTERVAL_MIN, PlannerConfig};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{PlannerMode, PlannerTools};

pub fn mode_of(config: &PlannerConfig) -> PlannerMode {
    if config.mode == "continuous" {
        PlannerMode::Continuous
    } else {
        PlannerMode::Step
    }
}
pub fn tools_of(config: &PlannerConfig) -> PlannerTools {
    if config.tools == "full" {
        PlannerTools::Full
    } else {
        PlannerTools::Limited
    }
}
/// `/planner interval`、`/planner reports` 的配置变更（照 freefall `ReviewChange`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewChange {
    IntervalSeconds(u64),
    ReviewOnReport(bool),
}
impl ReviewChange {
    pub(super) fn apply(self, config: &mut PlannerConfig) -> Result<()> {
        match self {
            Self::IntervalSeconds(seconds) => {
                ensure!(
                    (PLANNER_INTERVAL_MIN..=PLANNER_INTERVAL_MAX).contains(&seconds),
                    "Use a planner interval between 5 and 3600 seconds"
                );
                config.interval_seconds = seconds;
            }
            Self::ReviewOnReport(enabled) => config.review_on_report = enabled,
        }
        Ok(())
    }
}
pub(super) fn marker_text(value: &str) -> String {
    value.replace(
        |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'),
        " ",
    )
}
fn unique_id(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{prefix}_{:x}_{:x}_{seq:x}", std::process::id(), nanos)
}
pub(super) fn text_event(text: &str) -> Value {
    json!({
        "event_id": unique_id("evt"),
        "type": "input.text.append",
        "text": text,
        "source": "typed",
        "submission_id": unique_id("sub"),
    })
}
