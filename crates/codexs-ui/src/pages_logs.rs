//! 「运行日志」页，以及日志解析/格式化与未识别请求聚合。

use std::path::Path;

use egui::{Align, Label, Layout, RichText, Ui, Vec2};
use serde_json::Value;

use crate::actions;
use crate::app::App;
use crate::ff_ui;
use crate::theme::{self, Theme};

const LOG_FILTER_TIP: &str =
    "打开后只显示未识别请求、处理错误或状态码 ≥ 400 的日志；关闭显示全部最近 200 条";
const LOG_FILTER_LABEL_TIP: &str = "筛选日志：只看未识别请求、处理错误或状态码 ≥ 400 的记录";

/// 日志事件名 → 中文；未命中的保留原名。
pub(crate) fn log_event_label(event: &str) -> &str {
    match event {
        "request" => "请求",
        "unmodeled_route" => "未识别请求",
        "server_start" => "服务启动",
        "server_stop" => "服务停止",
        "handler_error" => "错误",
        "reload" => "重新加载配置",
        other => other,
    }
}

fn plain_row(ui: &mut Ui, theme: &Theme, label: &str, desc: &str) {
    theme::row(ui, theme, label, desc, None, 0.0, |_| ());
}

impl App {
    /// 页头操作栏：次按钮「刷新」。
    pub(crate) fn logs_actions(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let ctx = ui.ctx().clone();
        let path_text = actions::display_path(&self.cfg.log.file);
        let refresh_tip =
            format!("重新读取日志文件 {path_text} 的最近 200 条记录；只读，不会改动文件");
        let kind = theme::ButtonKind::Secondary;
        if theme::header_button(ui, &theme, "刷新", kind, true, &refresh_tip) {
            self.spawn_logs_load(&ctx);
        }
    }

    pub(crate) fn show_logs(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let path_text = actions::display_path(&self.cfg.log.file);
        let badge: (String, egui::Color32) = match &self.logs {
            None => ("正在加载…".to_string(), theme::ff::SKY),
            Some(Err(_)) => ("读取失败".to_string(), theme::ff::CUTAWAY),
            Some(Ok(entries)) => {
                let shown = entries
                    .iter()
                    .filter(|entry| !self.logs_only_problem || is_problem_entry(entry))
                    .count();
                (format!("{shown} 条"), theme::ff::CANOPY)
            }
        };
        let mut only = self.logs_only_problem;
        ff_ui::card(
            ui,
            &theme,
            theme::Icon::List,
            "最近记录",
            Some((badge.0.as_str(), badge.1)),
            |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let path_w = (ui.available_width() - 200.0).max(180.0);
                    let layout = Layout::left_to_right(Align::Center);
                    ui.allocate_ui_with_layout(
                        Vec2::new(path_w, ui.available_height()),
                        layout,
                        |ui| {
                            ui.set_width(path_w);
                            let text = RichText::new(&path_text)
                                .monospace()
                                .size(11.0)
                                .color(theme.text_weak);
                            let resp = ui.add(Label::new(text).truncate());
                            theme::tip(resp, &theme, format!("日志文件完整路径：{path_text}"));
                        },
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut filter = only;
                        let switch = theme::toggle_switch(ui, &mut filter, &theme);
                        let switch = theme::tip(switch, &theme, LOG_FILTER_TIP);
                        if switch.changed() {
                            only = filter;
                        }
                        ui.add_space(8.0);
                        let label = ui.add(Label::new(theme::value(&theme, "只看未识别或出错的")));
                        theme::tip(label, &theme, LOG_FILTER_LABEL_TIP);
                    });
                });
                let entries = match &self.logs {
                    None => {
                        plain_row(ui, &theme, "正在加载…", "正在读取最近 200 条日志，稍等片刻");
                        return;
                    }
                    Some(Err(e)) => {
                        let desc = format!("无法读取日志：{e}");
                        theme::row(ui, &theme, "读取失败", &desc, None, 0.0, |_| ());
                        return;
                    }
                    Some(Ok(entries)) => entries,
                };
                let shown: Vec<&LogEntry> = entries
                    .iter()
                    .filter(|entry| !only || is_problem_entry(entry))
                    .collect();
                if shown.is_empty() {
                    plain_row(ui, &theme, "没有符合条件的日志", "刷新或关掉筛选试试");
                    return;
                }
                for entry in shown {
                    let color = if is_problem_entry(entry) {
                        theme::ff::CUTAWAY
                    } else {
                        theme.ink
                    };
                    let text = format_log_row(entry);
                    let tip_text = format!("完整日志内容：{text}");
                    theme::mono_pair_row(ui, &theme, &text, 12.5, "", color, 0.0, &tip_text);
                }
            },
        );
        if only != self.logs_only_problem {
            self.logs_only_problem = only;
        }
    }
}

/// 从 RFC3339 时间戳取 `HH:MM:SS`；无法识别时原样返回。
pub(crate) fn short_time(ts: &str) -> String {
    let tail = ts
        .split_once('T')
        .or_else(|| ts.split_once(' '))
        .map_or(ts, |(_, rest)| rest);
    tail.chars().take(8).collect()
}

/// 日志行：`HH:MM:SS 事件中文 方法 host/path → 状态 · 耗时 ms · 路由`；事件行显示 `detail`；非 JSON 原样返回。
pub(crate) fn format_log_row(entry: &LogEntry) -> String {
    if let Some(raw) = &entry.raw {
        return raw.clone();
    }
    let time = short_time(&entry.ts);
    let label = log_event_label(&entry.event);
    if let (Some(method), Some(host), Some(path)) = (&entry.method, &entry.host, &entry.path) {
        let mut tail = Vec::new();
        if let Some(status) = entry.status {
            tail.push(status.to_string());
        }
        if let Some(duration) = entry.duration_ms {
            tail.push(format!("{duration} ms"));
        }
        if let Some(route) = &entry.route_id {
            tail.push(route.clone());
        }
        if let Some(error) = &entry.error_code {
            tail.push(error.clone());
        }
        let mut text = format!("{time} {label} {method} {host}{path}");
        if !tail.is_empty() {
            text.push_str(" → ");
            text.push_str(&tail.join(" · "));
        }
        return text;
    }
    let mut text = format!("{time} {label}");
    if let Some(detail) = &entry.detail {
        text.push_str(" · ");
        text.push_str(detail);
    }
    text
}

/// 未识别请求按（方法, host, 路径）聚合后的条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UnmodeledGroup {
    pub ts: String,
    pub method: Option<String>,
    pub host: Option<String>,
    pub path: Option<String>,
    pub count: usize,
}

/// 聚合未识别请求：同一（方法, host, 路径）合并计数，时间取最新，结果按时间倒序。
pub(crate) fn aggregate_unmodeled(items: &[LogEntry]) -> Vec<UnmodeledGroup> {
    let mut groups: Vec<UnmodeledGroup> = Vec::new();
    for item in items {
        let key = (&item.method, &item.host, &item.path);
        if let Some(group) = groups
            .iter_mut()
            .find(|group| (&group.method, &group.host, &group.path) == key)
        {
            group.count += 1;
            if item.ts >= group.ts {
                group.ts = item.ts.clone();
            }
        } else {
            groups.push(UnmodeledGroup {
                ts: item.ts.clone(),
                method: item.method.clone(),
                host: item.host.clone(),
                path: item.path.clone(),
                count: 1,
            });
        }
    }
    groups.sort_by(|a, b| b.ts.cmp(&a.ts));
    groups
}

/// 未识别请求行：`HH:MM:SS  方法  host/path`。
pub(crate) fn format_unmodeled_group(group: &UnmodeledGroup) -> String {
    let method = group.method.as_deref().unwrap_or("-");
    let host = group.host.as_deref().unwrap_or("");
    let path = group.path.as_deref().unwrap_or("-");
    format!("{}  {method}  {host}{path}", short_time(&group.ts))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub ts: String,
    pub event: String,
    pub method: Option<String>,
    pub host: Option<String>,
    pub path: Option<String>,
    pub status: Option<u64>,
    pub duration_ms: Option<u64>,
    pub route_id: Option<String>,
    pub handler: Option<String>,
    pub error_code: Option<String>,
    pub detail: Option<String>,
    pub raw: Option<String>,
}

fn opt_str(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

impl LogEntry {
    pub fn from_value(value: &Value) -> Self {
        Self {
            ts: opt_str(value, "ts").unwrap_or_else(|| "-".to_string()),
            event: opt_str(value, "event").unwrap_or_else(|| "-".to_string()),
            method: opt_str(value, "method"),
            host: opt_str(value, "host"),
            path: opt_str(value, "path"),
            status: value
                .get("status")
                .and_then(Value::as_u64)
                .filter(|status| *status != 0),
            duration_ms: value.get("duration_ms").and_then(Value::as_u64),
            route_id: opt_str(value, "route_id"),
            handler: opt_str(value, "handler"),
            error_code: opt_str(value, "error_code"),
            detail: opt_str(value, "detail"),
            raw: None,
        }
    }

    fn raw_line(line: &str) -> Self {
        Self {
            raw: Some(line.to_string()),
            ..Self::from_value(&Value::Null)
        }
    }
}

pub fn parse_log_line(line: &str) -> LogEntry {
    match serde_json::from_str::<Value>(line) {
        Ok(value) if value.is_object() => LogEntry::from_value(&value),
        _ => LogEntry::raw_line(line),
    }
}

/// 未建模或错误行：unmodeled_route / handler_error / 带 error_code / 状态码 ≥ 400。
pub fn is_problem_entry(entry: &LogEntry) -> bool {
    if entry.raw.is_some() {
        return false;
    }
    matches!(entry.event.as_str(), "unmodeled_route" | "handler_error")
        || entry.error_code.is_some()
        || entry.status.is_some_and(|status| status >= 400)
}

pub fn read_log_tail(path: &Path, max_lines: usize) -> Result<Vec<LogEntry>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("读取 {} 失败：{e}", actions::display_path(path)))?;
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let start = lines.len().saturating_sub(max_lines);
    Ok(lines[start..]
        .iter()
        .map(|line| parse_log_line(line))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_line_parsing_formatting_and_problem_filter() {
        let line = r#"{"ts":"2026-12-25T04:00:00Z","event":"request","host":"chatgpt.com","method":"GET","path":"/backend-api/models","status":200,"duration_ms":12,"route_id":"models","handler":"models_catalog","error_code":null}"#;
        let entry = parse_log_line(line);
        assert_eq!(entry.status, Some(200));
        assert_eq!(
            format_log_row(&entry),
            "04:00:00 请求 GET chatgpt.com/backend-api/models → 200 · 12 ms · models"
        );
        assert!(!is_problem_entry(&entry));
        let unmodeled = parse_log_line(
            r#"{"ts":"2026-12-25T04:00:05Z","event":"unmodeled_route","host":"chatgpt.com","method":"POST","path":"/x","status":404,"duration_ms":3,"route_id":null,"handler":null,"error_code":"codexs.unmodeled_route"}"#,
        );
        assert!(is_problem_entry(&unmodeled));
        assert_eq!(
            format_log_row(&unmodeled),
            "04:00:05 未识别请求 POST chatgpt.com/x → 404 · 3 ms · codexs.unmodeled_route"
        );
        let failed = parse_log_line(
            r#"{"ts":"t","event":"request","host":"ab.chatgpt.com","method":"GET","path":"/y","status":500,"duration_ms":1,"route_id":"r","handler":"h","error_code":"codexs.handler_error"}"#,
        );
        assert!(is_problem_entry(&failed));
        let event_only = parse_log_line(
            r#"{"ts":"2026-12-25T04:00:10Z","event":"server_start","host":"","method":"","path":"","status":0,"duration_ms":0,"detail":"listeners"}"#,
        );
        assert!(!is_problem_entry(&event_only));
        assert_eq!(event_only.method, None);
        assert_eq!(event_only.status, None);
        assert_eq!(format_log_row(&event_only), "04:00:10 服务启动 · listeners");
        let raw = parse_log_line("not-json line");
        assert_eq!(format_log_row(&raw), "not-json line");
        assert!(!is_problem_entry(&raw));
    }

    #[test]
    fn unmodeled_requests_aggregate_and_sort_newest_first() {
        let a = parse_log_line(
            r#"{"ts":"2026-12-25T04:00:00Z","event":"unmodeled_route","host":"chatgpt.com","method":"GET","path":"/x","status":404,"duration_ms":1}"#,
        );
        let b = parse_log_line(
            r#"{"ts":"2026-12-25T04:00:05Z","event":"unmodeled_route","host":"chatgpt.com","method":"GET","path":"/x","status":404,"duration_ms":2}"#,
        );
        let c = parse_log_line(
            r#"{"ts":"2026-12-25T04:00:03Z","event":"unmodeled_route","host":"ab.chatgpt.com","method":"POST","path":"/y","status":404,"duration_ms":1}"#,
        );
        let groups = aggregate_unmodeled(&[a, b, c]);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].count, 2);
        assert_eq!(
            format_unmodeled_group(&groups[0]),
            "04:00:05  GET  chatgpt.com/x"
        );
        assert_eq!(
            format_unmodeled_group(&groups[1]),
            "04:00:03  POST  ab.chatgpt.com/y"
        );
    }

    #[test]
    fn log_events_map_to_plain_chinese() {
        for (raw, expected) in [
            ("request", "请求"),
            ("unmodeled_route", "未识别请求"),
            ("server_start", "服务启动"),
            ("server_stop", "服务停止"),
            ("handler_error", "错误"),
            ("reload", "重新加载配置"),
            ("unknown_event", "unknown_event"),
        ] {
            assert_eq!(log_event_label(raw), expected, "raw={raw}");
        }
    }
}
