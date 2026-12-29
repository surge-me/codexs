//! 运行模式页：当前模式（local / official）、非法 marker 红色横幅、hosts 3 条状态、
//! official profile 路径，以及确认弹窗后的切换流程
//! （写 marker → 结束 Codex/Skydive → 清 DNS → 带 `CODEX_HOME` 启动 Codex）。
use crate::actions;
use crate::app::{App, TaskMessage};
use crate::ff_ui::{self, PillKind};
use crate::theme::{self, Theme};
use codexs_core::config::CodexsConfig;
use codexs_core::mode::{self, Mode};
use codexs_ctl::ProfileName;
use codexs_ctl::files;
use codexs_ctl::mode_cmd::{self, ModeStatus};
use egui::{Align2, Label, RichText, Ui, Vec2};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
/// 后台切换任务的忙标记（与页头胶囊联动）。
pub(crate) const MODE_SWITCH_BUSY: &str = "切换运行模式";
/// 正常切换写入 marker 的 reason（与 CLI 缺省一致）。
pub(crate) const SWITCH_REASON: &str = mode_cmd::DEFAULT_REASON;
/// 显式回滚写入 marker 的 reason。
pub(crate) const ROLLBACK_REASON: &str = "rollback";
/// 确认弹窗正文：写清每一步与明确不结束的进程。
pub(crate) const CONFIRM_STEPS_TEXT: &str = "确认后将依次执行：\n\
1. 写入模式 marker（mode.json，先自动备份）\n\
2. 结束 Codex 与 Skydive 进程（taskkill /IM codex.exe /F 与 /IM Skydive.exe /F）\n\
3. 清理 DNS 缓存（ipconfig /flushdns；失败可见但不阻断）\n\
4. 用 CODEX_HOME=<目标 profile 目录> 启动 Codex（%LOCALAPPDATA%\\Microsoft\\WindowsApps\\chatgpt-desktop.exe）\n\
\n\
不会结束 codexs-server、codexs-ui 或 Magpie。";
/// 切换步骤标题（按规格 §2.3 的 1–6 编号）。
pub(crate) const STEP_HOSTS: &str = "校验 hosts（只读）";
pub(crate) const STEP_PROFILE: &str = "准备目标 profile";
pub(crate) const STEP_MARKER: &str = "写入 mode.json";
pub(crate) const STEP_PROCESSES: &str = "结束 Codex 与 Skydive 进程";
pub(crate) const STEP_DNS: &str = "清理 DNS 缓存";
pub(crate) const STEP_LAUNCH: &str = "启动 Codex";
/// 单步结果：成功 / 失败（失败带原因）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StepStatus {
    Ok(String),
    Failed(String),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StepOutcome {
    pub step: u8,
    pub label: &'static str,
    pub status: StepStatus,
}
impl StepOutcome {
    fn new(step: u8, label: &'static str, status: StepStatus) -> Self {
        Self {
            step,
            label,
            status,
        }
    }
    pub(crate) fn detail(&self) -> &str {
        match &self.status {
            StepStatus::Ok(d) | StepStatus::Failed(d) => d,
        }
    }
    pub(crate) fn is_failed(&self) -> bool {
        matches!(self.status, StepStatus::Failed(_))
    }
}
/// 一次切换的最终结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SwitchResult {
    /// 全部步骤完成（清 DNS 失败只记入步骤，不阻断）。
    Switched,
    /// 步骤 1–3 失败中止（未动进程）。
    Aborted { stage: u8, error: String },
    /// 步骤 4 结束进程失败：已尽力把 marker 回滚到旧模式（`Err` 为回滚失败原因）。
    RolledBack {
        stage: u8,
        error: String,
        rollback: Result<(), String>,
    },
    /// 步骤 6 启动 Codex 失败：不自动二次切换，页面提供显式回滚按钮。
    LaunchFailed { error: String },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SwitchOutcome {
    pub target: Mode,
    pub old_mode: Mode,
    pub steps: Vec<StepOutcome>,
    pub result: SwitchResult,
}
impl SwitchOutcome {
    fn aborted(
        target: Mode,
        old_mode: Mode,
        steps: Vec<StepOutcome>,
        stage: u8,
        error: String,
    ) -> Self {
        Self {
            target,
            old_mode,
            steps,
            result: SwitchResult::Aborted { stage, error },
        }
    }
    pub(crate) fn is_error(&self) -> bool {
        !matches!(self.result, SwitchResult::Switched)
    }
    /// 页面与横幅显示的一句话摘要；失败统一带 `mode_switch_failed stage=<n> error=<原因>`。
    pub(crate) fn summary(&self) -> String {
        match &self.result {
            SwitchResult::Switched => {
                let dns = self.steps.iter().any(|s| s.step == 5 && s.is_failed());
                let warn = if dns {
                    "；注意：清 DNS 失败（已继续）"
                } else {
                    ""
                };
                format!(
                    "已切换到 {} 模式（旧模式 {}）{warn}",
                    self.target, self.old_mode
                )
            }
            SwitchResult::Aborted { stage, error } => {
                format!("mode_switch_failed stage={stage} error={error}")
            }
            SwitchResult::RolledBack {
                stage,
                error,
                rollback,
            } => {
                let tail = match rollback {
                    Ok(()) => format!("已回滚到 {} 模式", self.old_mode),
                    Err(why) => format!("回滚失败：{why}"),
                };
                format!("mode_switch_failed stage={stage} error={error}；{tail}")
            }
            SwitchResult::LaunchFailed { error } => format!(
                "mode_switch_failed stage=6 error={error}；可点击「回滚到{}模式」显式回滚",
                self.old_mode
            ),
        }
    }
    /// 需要页面显示「回滚到旧模式」按钮的目标：启动失败，或自动回滚本身失败。
    pub(crate) fn rollback_target(&self) -> Option<Mode> {
        match &self.result {
            SwitchResult::LaunchFailed { .. } => Some(self.old_mode),
            SwitchResult::RolledBack {
                rollback: Err(_), ..
            } => Some(self.old_mode),
            _ => None,
        }
    }
}
/// 外部动作注入口：生产用 [`SystemRunner`]，测试用 FakeRunner（不实际杀进程/清 DNS/启动 Codex）。
pub(crate) trait SwitchRunner {
    fn taskkill(&mut self, image: &str) -> Result<(), String>;
    fn flush_dns(&mut self) -> Result<(), String>;
    fn launch_codex(&mut self, codex_home: &Path) -> Result<(), String>;
}
/// 生产实现：`taskkill /IM <image> /F`（`CREATE_NO_WINDOW`）、`ipconfig /flushdns`、
/// 用 `CODEX_HOME=<profile 目录>` 启动 `%LOCALAPPDATA%\Microsoft\WindowsApps\chatgpt-desktop.exe`。
pub(crate) struct SystemRunner;
fn hidden_command(program: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut cmd = Command::new(program);
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd
    }
    #[cfg(not(windows))]
    {
        Command::new(program)
    }
}
/// `taskkill /IM <image> /F`（Windows 下隐藏控制台窗口）。
pub(crate) fn taskkill_command(image: &str) -> Command {
    let mut cmd = hidden_command("taskkill");
    cmd.args(["/IM", image, "/F"]);
    cmd
}
/// `ipconfig /flushdns`（Windows 下隐藏控制台窗口）。
pub(crate) fn flush_dns_command() -> Command {
    let mut cmd = hidden_command("ipconfig");
    cmd.arg("/flushdns");
    cmd
}
/// 在给定 `%LOCALAPPDATA%` 根下拼出 Codex 启动器路径（不写死机器路径）。
pub(crate) fn codex_launcher_in(localappdata: &Path) -> PathBuf {
    localappdata
        .join("Microsoft")
        .join("WindowsApps")
        .join("chatgpt-desktop.exe")
}
/// 从环境变量 `LOCALAPPDATA` 解析 Codex 启动器路径。
pub(crate) fn codex_launcher_path() -> Result<PathBuf, String> {
    let local = std::env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "未设置 LOCALAPPDATA 环境变量，无法定位 Codex 启动器".to_string())?;
    Ok(codex_launcher_in(Path::new(&local)))
}
/// 构造启动 Codex 的命令：`CODEX_HOME=<codex_home>`。
pub(crate) fn launch_codex_command(exe: &Path, codex_home: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.env("CODEX_HOME", codex_home);
    cmd
}
fn command_error(what: &str, output: &Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    format!(
        "{what} 失败（退出码 {:?}）：{} {}",
        output.status.code(),
        stdout.trim(),
        stderr.trim()
    )
}
impl SwitchRunner for SystemRunner {
    fn taskkill(&mut self, image: &str) -> Result<(), String> {
        let what = format!("taskkill /IM {image} /F");
        let output = taskkill_command(image)
            .output()
            .map_err(|e| format!("执行 {what} 失败：{e}"))?;
        // 无匹配进程时 taskkill 退出码为 128，按成功处理（不阻断切换）。
        if output.status.success() || output.status.code() == Some(128) {
            return Ok(());
        }
        Err(command_error(&what, &output))
    }
    fn flush_dns(&mut self) -> Result<(), String> {
        let output = flush_dns_command()
            .output()
            .map_err(|e| format!("执行 ipconfig /flushdns 失败：{e}"))?;
        if output.status.success() {
            return Ok(());
        }
        Err(command_error("ipconfig /flushdns", &output))
    }
    fn launch_codex(&mut self, codex_home: &Path) -> Result<(), String> {
        let exe = codex_launcher_path()?;
        if !exe.is_file() {
            return Err(format!(
                "未找到 Codex 启动器：{}（请确认已安装 Codex 桌面端）",
                exe.display()
            ));
        }
        launch_codex_command(&exe, codex_home)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("启动 Codex 失败（{}）：{e}", exe.display()))
    }
}
/// 模式 → profile 名（两者取值一致：local / official）。
pub(crate) fn profile_for(mode: Mode) -> ProfileName {
    match mode {
        Mode::Local => ProfileName::Local,
        Mode::Official => ProfileName::Official,
    }
}
/// 按规格 §2.3 执行完整切换（仅用户确认或显式回滚后调用）。
///
/// 步骤 1 hosts 只读校验 → 2 目标 profile 目录/模板准备 → 3 写 marker → 4 结束 codex.exe / Skydive.exe
/// （失败回滚 marker）→ 5 清 DNS（失败可见不阻断）→ 6 带 `CODEX_HOME` 启动 Codex（失败给显式回滚按钮）。
pub(crate) fn run_switch(
    cfg: &CodexsConfig,
    target: Mode,
    reason: &str,
    runner: &mut dyn SwitchRunner,
) -> SwitchOutcome {
    let old_mode = mode::read_mode(&cfg.data.dir).mode_or_local();
    let mut steps: Vec<StepOutcome> = Vec::new();
    let profile = profile_for(target);
    // 1. hosts 3 条齐全（只读，不写 hosts）
    if let Err(e) = mode_cmd::check_hosts_ready(cfg) {
        let error = e.to_string();
        steps.push(StepOutcome::new(
            1,
            STEP_HOSTS,
            StepStatus::Failed(error.clone()),
        ));
        return SwitchOutcome::aborted(target, old_mode, steps, 1, error);
    }
    steps.push(StepOutcome::new(
        1,
        STEP_HOSTS,
        StepStatus::Ok("hosts 3 条齐全".into()),
    ));
    // 2. 目标 profile 目录校验/创建（official 另写最小 config.toml 模板；local 即现有 codex_home）
    match mode_cmd::ensure_profile(cfg, profile) {
        Ok(prepared) => {
            let detail = format!(
                "{} profile 就绪：{}",
                target.as_str(),
                prepared.dir.display()
            );
            steps.push(StepOutcome::new(2, STEP_PROFILE, StepStatus::Ok(detail)));
        }
        Err(e) => {
            let error = e.to_string();
            steps.push(StepOutcome::new(
                2,
                STEP_PROFILE,
                StepStatus::Failed(error.clone()),
            ));
            return SwitchOutcome::aborted(target, old_mode, steps, 2, error);
        }
    }
    // 3. 写 marker（持锁、备份、原子写、epoch+1）
    let written = match mode::set_mode(&cfg.data.dir, target, "ui", reason) {
        Ok(file) => file,
        Err(e) => {
            let error = e.to_string();
            steps.push(StepOutcome::new(
                3,
                STEP_MARKER,
                StepStatus::Failed(error.clone()),
            ));
            return SwitchOutcome::aborted(target, old_mode, steps, 3, error);
        }
    };
    let detail = format!(
        "已写入 {} 模式（epoch {}，updated_by ui）",
        written.mode, written.epoch
    );
    steps.push(StepOutcome::new(3, STEP_MARKER, StepStatus::Ok(detail)));
    // 4. 结束 Codex 与 Skydive 进程（不杀 codexs-server / codexs-ui / Magpie）
    let mut kill_errors: Vec<String> = Vec::new();
    for image in ["codex.exe", "Skydive.exe"] {
        if let Err(e) = runner.taskkill(image) {
            kill_errors.push(format!("{image}：{e}"));
        }
    }
    if !kill_errors.is_empty() {
        let error = kill_errors.join("；");
        steps.push(StepOutcome::new(
            4,
            STEP_PROCESSES,
            StepStatus::Failed(error.clone()),
        ));
        let rollback = match mode::set_mode(&cfg.data.dir, old_mode, "ui", ROLLBACK_REASON) {
            Ok(_) => Ok(()),
            Err(e) => Err(e.to_string()),
        };
        return SwitchOutcome {
            target,
            old_mode,
            steps,
            result: SwitchResult::RolledBack {
                stage: 4,
                error,
                rollback,
            },
        };
    }
    let detail =
        "已结束 Codex 与 Skydive 进程（无进程按成功；未结束 codexs-server / codexs-ui / Magpie）";
    steps.push(StepOutcome::new(
        4,
        STEP_PROCESSES,
        StepStatus::Ok(detail.to_string()),
    ));
    // 5. 清 DNS 缓存：失败可见但不阻断
    match runner.flush_dns() {
        Ok(()) => steps.push(StepOutcome::new(
            5,
            STEP_DNS,
            StepStatus::Ok("已清理 DNS 缓存".into()),
        )),
        Err(e) => {
            let detail = format!("清理 DNS 缓存失败（已继续下一步）：{e}");
            steps.push(StepOutcome::new(5, STEP_DNS, StepStatus::Failed(detail)));
        }
    }
    // 6. 带 CODEX_HOME 启动 Codex：失败不自动二次切换，交给页面显式回滚按钮
    let codex_home = mode_cmd::profile_dir(cfg, profile);
    match runner.launch_codex(&codex_home) {
        Ok(()) => {
            let detail = format!("已用 CODEX_HOME={} 启动 Codex", codex_home.display());
            steps.push(StepOutcome::new(6, STEP_LAUNCH, StepStatus::Ok(detail)));
            SwitchOutcome {
                target,
                old_mode,
                steps,
                result: SwitchResult::Switched,
            }
        }
        Err(error) => {
            steps.push(StepOutcome::new(
                6,
                STEP_LAUNCH,
                StepStatus::Failed(error.clone()),
            ));
            SwitchOutcome {
                target,
                old_mode,
                steps,
                result: SwitchResult::LaunchFailed { error },
            }
        }
    }
}
/// 运行模式页的界面状态：最近一次读取的 marker、待确认目标与上次切换结果。
#[derive(Debug, Clone, Default)]
pub(crate) struct ModeUiState {
    pub status: Option<ModeStatus>,
    pub confirm: Option<Mode>,
    pub outcome: Option<SwitchOutcome>,
}
impl ModeUiState {
    /// 进页或切换完成后重读 `<data.dir>/mode.json`。
    pub(crate) fn refresh(&mut self, cfg: &CodexsConfig) {
        self.status = Some(mode_cmd::mode_status(&cfg.data.dir));
    }
    pub(crate) fn current_mode(&self) -> Mode {
        match &self.status {
            Some(ModeStatus::Valid { file, .. }) => file.mode,
            _ => Mode::Local,
        }
    }
    pub(crate) fn is_invalid(&self) -> bool {
        matches!(self.status, Some(ModeStatus::Invalid { .. }))
    }
    pub(crate) fn next_target(&self) -> Mode {
        match self.current_mode() {
            Mode::Local => Mode::Official,
            Mode::Official => Mode::Local,
        }
    }
}
/// 页头状态胶囊（≤10 字）：切换中 / 正在读取 / marker 非法 / 本地模式 / 官方模式。
pub(crate) fn mode_pill(status: Option<&ModeStatus>, switching: bool) -> (&'static str, PillKind) {
    if switching {
        return ("切换中…", PillKind::Sky);
    }
    match status {
        None => ("正在读取…", PillKind::Sky),
        Some(ModeStatus::Invalid { .. }) => ("marker 非法", PillKind::Cutaway),
        Some(ModeStatus::Missing { .. }) => ("本地模式", PillKind::Neutral),
        Some(ModeStatus::Valid { file, .. }) => match file.mode {
            Mode::Local => ("本地模式", PillKind::Landed),
            Mode::Official => ("官方模式", PillKind::Sky),
        },
    }
}
fn mode_value_row(ui: &mut Ui, t: &Theme, label: &str, value: &str, tip: &str) {
    let _ = theme::row_tip(ui, t, label, "", None, tip, 340.0, |ui| {
        let resp = ui.add(Label::new(theme::value(t, value)).wrap());
        theme::tip(resp, t, tip)
    });
}
fn step_row(ui: &mut Ui, t: &Theme, step: &StepOutcome) {
    let (word, color) = match &step.status {
        StepStatus::Ok(_) => ("成功", theme::ff::LANDED),
        StepStatus::Failed(_) => ("失败", theme::ff::CUTAWAY),
    };
    let title = format!("{}. {}", step.step, step.label);
    let detail = step.detail().to_string();
    let _ = theme::row_custom(
        ui,
        t,
        72.0,
        |ui| {
            ui.add(Label::new(theme::bold(title, 14.0, t.ink)));
            if !detail.is_empty() {
                ui.add(Label::new(theme::weak(t, detail)).wrap());
            }
        },
        |ui| theme::badge(ui, t, word, color),
    );
}
impl App {
    /// 页头操作栏：主按钮「切换到官方模式」/「切换到本地模式」→ 打开确认弹窗。
    pub(crate) fn mode_actions(&mut self, ui: &mut Ui) {
        let t = self.theme.clone();
        let busy = self.busy.is_some();
        let target = self.mode.next_target();
        let invalid = self.mode.is_invalid();
        let profile = actions::display_path(&mode_cmd::profile_dir(&self.cfg, profile_for(target)));
        let label = match target {
            Mode::Official => "切换到官方模式",
            Mode::Local => "切换到本地模式",
        };
        let tip = if invalid {
            "mode.json 非法：请先修复或删除该文件后再切换".to_string()
        } else if busy {
            "正在执行，请稍候…".to_string()
        } else {
            format!(
                "确认后：写 marker → 结束 Codex/Skydive → 清 DNS → 用 CODEX_HOME={profile} 启动 Codex"
            )
        };
        let resp = ui
            .add_enabled_ui(!busy && !invalid, |ui| theme::primary_button(ui, label, &t))
            .inner;
        if theme::tip(resp, &t, &tip).clicked() {
            self.mode.confirm = Some(target);
        }
    }
    pub(crate) fn show_mode(&mut self, ui: &mut Ui) {
        let t = self.theme.clone();
        let ctx = ui.ctx().clone();
        let status = self.mode.status.clone();
        let outcome = self.mode.outcome.clone();
        let rollback_to = outcome.as_ref().and_then(SwitchOutcome::rollback_target);
        let (mode_text, epoch, updated_at, updated_by, invalid) = match &status {
            None => (
                "正在读取…".to_string(),
                "-".to_string(),
                "-".to_string(),
                "-".to_string(),
                None,
            ),
            Some(ModeStatus::Missing { .. }) => (
                "local（默认）".to_string(),
                "0（缺失）".to_string(),
                "-".to_string(),
                "-".to_string(),
                None,
            ),
            Some(ModeStatus::Valid { file, .. }) => (
                file.mode.as_str().to_string(),
                file.epoch.to_string(),
                file.updated_at.clone(),
                file.updated_by.clone(),
                None,
            ),
            Some(ModeStatus::Invalid { path, reason }) => {
                let shown = actions::display_path(path);
                (
                    "local（回落，marker 非法）".to_string(),
                    "-".to_string(),
                    "-".to_string(),
                    "-".to_string(),
                    Some((shown, reason.clone())),
                )
            }
        };
        if let Some((path, reason)) = &invalid {
            let text = format!("mode.json 非法（{path}）：{reason}");
            theme::banner_widget(ui, &t, &text, true);
            ui.add_space(12.0);
        }
        let (badge, kind) = mode_pill(status.as_ref(), false);
        ff_ui::card(
            ui,
            &t,
            theme::Icon::Shield,
            "当前模式",
            Some((badge, kind.color())),
            |ui| {
                let marker_path = actions::display_path(&mode::mode_path(&self.cfg.data.dir));
                let marker_tip = format!(
                    "mode.json：{marker_path}；缺失按 local 处理，非法时服务端保留最近有效模式并记 mode_invalid"
                );
                let items = [
                    ("当前模式", mode_text.as_str(), marker_tip.as_str()),
                    (
                        "epoch",
                        epoch.as_str(),
                        "每次成功写入 marker 递增 1；用于日志对账",
                    ),
                    (
                        "updated_at",
                        updated_at.as_str(),
                        "最近一次写入 marker 的 UTC 时间",
                    ),
                    (
                        "updated_by",
                        updated_by.as_str(),
                        "写入者：ui / cli / server",
                    ),
                ];
                for (label, value, tip) in items {
                    mode_value_row(ui, &t, label, value, tip);
                }
            },
        );
        self.show_mode_hosts_card(ui, &t);
        let local_dir =
            actions::display_path(&mode_cmd::profile_dir(&self.cfg, ProfileName::Local));
        let official_dir =
            actions::display_path(&mode_cmd::profile_dir(&self.cfg, ProfileName::Official));
        ff_ui::card(
            ui,
            &t,
            theme::Icon::Gear,
            "Codex 配置目录（profile）",
            None,
            |ui| {
                let items = [
                    (
                        "local profile",
                        local_dir.as_str(),
                        "现有 codex_home；不迁移、不改位置；local 模式用它作为 CODEX_HOME 启动 Codex",
                    ),
                    (
                        "official profile",
                        official_dir.as_str(),
                        "首次切换到 official 时创建目录与最小 config.toml；不复制 local 的 auth.json 与会话历史",
                    ),
                ];
                for (label, value, tip) in items {
                    mode_value_row(ui, &t, label, value, tip);
                }
            },
        );
        let mut rollback_click = false;
        if let Some(outcome) = &outcome {
            let (badge, color) = if outcome.is_error() {
                ("失败", theme::ff::CUTAWAY)
            } else {
                ("成功", theme::ff::LANDED)
            };
            ff_ui::card(
                ui,
                &t,
                theme::Icon::List,
                "上次切换结果",
                Some((badge, color)),
                |ui| {
                    let text_color = if outcome.is_error() {
                        t.danger_ink
                    } else {
                        t.text_secondary
                    };
                    let summary = RichText::new(outcome.summary())
                        .size(13.0)
                        .color(text_color);
                    ui.add(Label::new(summary).wrap());
                    ui.add_space(4.0);
                    for step in &outcome.steps {
                        step_row(ui, &t, step);
                    }
                    if let Some(old) = rollback_to {
                        ui.add_space(8.0);
                        let label = format!("回滚到{}模式", old);
                        let tip = "显式回滚：按完整切换流程切回旧模式（写 marker → 结束 Codex/Skydive → 清 DNS → 用旧 profile 启动 Codex）；不会自动执行";
                        let resp = theme::danger_button(ui, &label, &t);
                        if theme::tip(resp, &t, tip).clicked() {
                            rollback_click = true;
                        }
                    }
                },
            );
        }
        if rollback_click && let Some(old) = rollback_to {
            self.start_switch(&ctx, old, ROLLBACK_REASON);
        }
        self.show_mode_confirm(&ctx);
    }
    fn show_mode_hosts_card(&self, ui: &mut Ui, t: &Theme) {
        let missing = self.hosts.present.iter().filter(|p| !**p).count();
        let hosts_path = actions::display_path(&self.hosts.path);
        let failed = self.hosts.error.is_some();
        let badge_text = match (failed, missing > 0) {
            (true, _) => "读取失败".to_string(),
            (_, true) => format!("缺 {missing} 条"),
            _ => "齐全".to_string(),
        };
        let badge_color = if failed || missing > 0 {
            theme::ff::CUTAWAY
        } else {
            theme::ff::LANDED
        };
        ff_ui::card(
            ui,
            t,
            theme::Icon::Plug,
            "域名指向（hosts）",
            Some((badge_text.as_str(), badge_color)),
            |ui| {
                if let Some(error) = &self.hosts.error {
                    let _ = theme::row_tip(ui, t, "读取失败", error, None, error, 0.0, |_| ());
                }
                for (entry, present) in files::REQUIRED_HOSTS.iter().zip(self.hosts.present.iter())
                {
                    let mapping = format!("{} {}", entry.ip, entry.host);
                    let (word, color) = if *present {
                        ("正常", theme::ff::LANDED)
                    } else {
                        ("缺失", theme::ff::CUTAWAY)
                    };
                    let desc = if *present {
                        "已在 hosts 文件里"
                    } else {
                        "缺失：切换前需补齐"
                    };
                    let tip = if *present {
                        format!("{mapping} 已在 {hosts_path}")
                    } else {
                        format!(
                            "hosts 缺少 {mapping}；请先运行 codexs hosts ensure 补齐（写前自动备份）\n文件：{hosts_path}"
                        )
                    };
                    let _ = theme::row_tip(ui, t, entry.host, desc, None, &tip, 72.0, |ui| {
                        let resp = theme::badge(ui, t, word, color);
                        theme::tip(resp, t, &tip)
                    });
                }
                if !failed && missing > 0 {
                    let note = ff_ui::callout(
                        ui,
                        t,
                        ff_ui::CalloutKind::Warn,
                        "缺条目：请先运行 codexs hosts ensure",
                    );
                    let tip = format!(
                        "hosts 缺少 {missing} 条；切换模式只校验不写 hosts，请先运行 codexs hosts ensure 补齐（先自动备份）；文件：{hosts_path}"
                    );
                    theme::tip(note, t, tip);
                }
            },
        );
    }
    fn show_mode_confirm(&mut self, ctx: &egui::Context) {
        let Some(target) = self.mode.confirm else {
            return;
        };
        let t = self.theme.clone();
        let profile = actions::display_path(&mode_cmd::profile_dir(&self.cfg, profile_for(target)));
        let mut choice: Option<bool> = None;
        egui::Window::new("确认切换运行模式")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_max_width(540.0);
                let title = match target {
                    Mode::Official => "切换到官方模式（official）",
                    Mode::Local => "切换到本地模式（local）",
                };
                ui.add(Label::new(theme::bold(title, 16.0, t.ink)));
                ui.add_space(8.0);
                let body = RichText::new(CONFIRM_STEPS_TEXT)
                    .size(13.0)
                    .color(t.text_secondary);
                ui.add(Label::new(body).wrap());
                ui.add_space(6.0);
                ui.add(Label::new(theme::weak(&t, format!("目标 CODEX_HOME：{profile}"))).wrap());
                ui.add_space(12.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if theme::primary_button(ui, "确认切换", &t).clicked() {
                        choice = Some(true);
                    }
                    if theme::secondary_button(ui, "取消", &t).clicked() {
                        choice = Some(false);
                    }
                });
            });
        match choice {
            Some(true) => {
                self.mode.confirm = None;
                self.start_switch(ctx, target, SWITCH_REASON);
            }
            Some(false) => self.mode.confirm = None,
            None => {}
        }
    }
    /// 在后台线程执行切换（仅用户确认或显式回滚后调用）；完成后刷新 marker、hosts 与页面结果。
    pub(crate) fn start_switch(&mut self, ctx: &egui::Context, target: Mode, reason: &'static str) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(MODE_SWITCH_BUSY.to_string());
        let cfg = self.cfg.clone();
        let cfg_after = cfg.clone();
        let reason = reason.to_string();
        self.spawn_task(ctx, move || {
            let mut runner = SystemRunner;
            let outcome = run_switch(&cfg, target, &reason, &mut runner);
            let message = outcome.summary();
            let is_error = outcome.is_error();
            TaskMessage {
                message,
                is_error,
                clears_busy: true,
                apply: Some(Box::new(move |app: &mut App| {
                    app.mode.outcome = Some(outcome);
                    app.mode.confirm = None;
                    app.mode.refresh(&cfg_after);
                    app.hosts = actions::load_hosts_status(&cfg_after);
                })),
            }
        });
    }
}
#[cfg(test)]
#[path = "pages_mode_tests.rs"]
mod tests;
