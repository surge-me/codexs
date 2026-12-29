//! 页面导航元数据（名称、副标题、图标、分组、别名）与侧栏搜索索引。

use crate::theme::Icon;

/// 侧栏底部服务状态文案与颜色（供 `app.rs` 侧栏使用）。
pub(crate) fn sidebar_status(
    health: &Option<crate::actions::Health>,
    last_poll: f64,
    theme: &crate::theme::Theme,
) -> (String, egui::Color32, egui::Color32) {
    match health {
        Some(h) => (
            format!("服务运行中 · {}", h.version),
            theme.success,
            theme.ink,
        ),
        None if last_poll == f64::NEG_INFINITY => (
            "正在检测服务…".to_string(),
            theme.accent,
            theme.text_secondary,
        ),
        None => (
            "服务已停止".to_string(),
            theme.text_weak,
            theme.text_secondary,
        ),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    Overview,
    Account,
    Mode,
    Features,
    Lab,
    Personalization,
    Continuity,
    Settings,
    Codex,
    Models,
    Skydive,
    Diagnostics,
    Logs,
}

impl Page {
    /// 侧栏分组：空标题表示无标题分组。
    ///
    /// 按「是什么」归类：账号（账号与套餐、运行模式）/ 模型与助手（模型与接口、Skydive）/ 功能开关（官方功能开关、实验性功能）/
    /// 增强功能（个性化增强、压缩续接）/ 偏好与配置（账号偏好、客户端配置）/ 本地服务（服务与诊断、运行日志）。
    pub const NAV_GROUPS: [(&'static str, &'static [Page]); 7] = [
        ("", &[Page::Overview]),
        ("账号", &[Page::Account, Page::Mode]),
        ("模型与助手", &[Page::Models, Page::Skydive]),
        ("功能开关", &[Page::Features, Page::Lab]),
        ("增强功能", &[Page::Personalization, Page::Continuity]),
        ("偏好与配置", &[Page::Settings, Page::Codex]),
        ("本地服务", &[Page::Diagnostics, Page::Logs]),
    ];

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "overview" => Some(Self::Overview),
            "account" => Some(Self::Account),
            "mode" => Some(Self::Mode),
            "features" => Some(Self::Features),
            "lab" => Some(Self::Lab),
            "personalization" | "enhance" => Some(Self::Personalization),
            "continuity" => Some(Self::Continuity),
            "settings" => Some(Self::Settings),
            "codex" => Some(Self::Codex),
            "models" => Some(Self::Models),
            "skydive" => Some(Self::Skydive),
            "diagnostics" => Some(Self::Diagnostics),
            "logs" => Some(Self::Logs),
            _ => None,
        }
    }

    pub fn nav_label(self) -> &'static str {
        match self {
            Self::Overview => "概览",
            Self::Account => "账号与套餐",
            Self::Mode => "运行模式",
            Self::Features => "官方功能开关",
            Self::Lab => "实验性功能",
            Self::Personalization => "个性化增强",
            Self::Continuity => "压缩续接",
            Self::Settings => "账号偏好",
            Self::Codex => "客户端配置",
            Self::Models => "模型与接口",
            Self::Skydive => "Skydive",
            Self::Diagnostics => "服务与诊断",
            Self::Logs => "运行日志",
        }
    }

    pub fn title(self) -> &'static str {
        self.nav_label()
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::Overview => "本地服务的运行状态和当前账号一览",
            Self::Account => "修改 Codex 显示的账号信息；保存后重启 Codex 生效",
            Self::Mode => {
                "查看当前运行模式（local / official）与 marker 状态；切换前需确认：写 marker、结束 Codex 与 Skydive、清 DNS、带 CODEX_HOME 启动 Codex"
            }
            Self::Features => {
                "打开或关闭 Codex 客户端里的官方功能开关（Statsig）；改动写入本地功能开关快照（先自动备份），重启 Codex 生效"
            }
            Self::Lab => "Codexs 自带的实验性增强（非官方）；改动前自动备份，可随时关闭还原",
            Self::Personalization => {
                "把 Codex 的个性化设置（风格、语气、性格）翻译成真正进入模型的指令（写入全局 AGENTS.md 托管块）"
            }
            Self::Continuity => {
                "上下文压缩后从「接续状态」继续未完成动作：把压缩续接指令写入全局 AGENTS.md 托管块"
            }
            Self::Settings => {
                "ChatGPT 账号在服务端的偏好设置（语音、密码管理器等）；保存时写入本地设置文件（先自动备份）"
            }
            Self::Codex => "编辑 Codex 客户端自己的配置文件（config.toml）；保存后重启 Codex 生效",
            Self::Models => "管理 Codex 用的各种模型接口：对话、代码审查、语音转写、图像、搜索等",
            Self::Skydive => "电脑操控助手的后端与模型配置",
            Self::Diagnostics => "检查本地服务是否正常，发现问题可以一键修复",
            Self::Logs => "本地服务最近 200 条请求记录",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Overview => Icon::Home,
            Self::Account => Icon::User,
            Self::Mode => Icon::Shield,
            Self::Features
            | Self::Lab
            | Self::Personalization
            | Self::Continuity
            | Self::Settings => Icon::Sliders,
            Self::Codex => Icon::Gear,
            Self::Models => Icon::Plug,
            Self::Skydive => Icon::Shield,
            Self::Diagnostics => Icon::Shield,
            Self::Logs => Icon::List,
        }
    }

    /// 口语别名：供侧栏搜索命中页面本身（含旧名称与常见叫法）。
    pub fn search_aliases(self) -> &'static [&'static str] {
        match self {
            Self::Overview => &["首页", "主页", "总览", "服务状态", "home", "overview"],
            Self::Account => &[
                "账号",
                "套餐",
                "订阅",
                "登录",
                "登录文件",
                "account",
                "plan",
            ],
            Self::Mode => &[
                "运行模式",
                "模式",
                "双模式",
                "local",
                "official",
                "本地模式",
                "官方模式",
                "切换模式",
                "mode",
            ],
            Self::Settings => &[
                "偏好",
                "偏好设置",
                "用户设置",
                "设置",
                "服务端偏好",
                "preferences",
                "settings",
            ],
            Self::Features => &[
                "官方功能开关",
                "功能开关",
                "官方开关",
                "隐藏功能",
                "开关",
                "features",
                "flags",
            ],
            Self::Lab => &[
                "实验性功能",
                "实验室",
                "魔法",
                "持续模式",
                "全模型",
                "档位",
                "自动压缩",
                "lab",
            ],
            Self::Personalization => &[
                "增强",
                "增强设置",
                "个性化",
                "个性化增强",
                "个人化",
                "personality",
                "enhance",
                "enhanced settings",
            ],
            Self::Continuity => &[
                "压缩续接",
                "续接",
                "上下文压缩",
                "压缩",
                "continuity",
                "compaction",
            ],
            Self::Codex => &[
                "codex 配置",
                "客户端配置",
                "config",
                "config.toml",
                "配置文件",
                "codex",
            ],
            Self::Models => &["模型", "接口", "模型与接口", "providers", "models", "api"],
            Self::Skydive => &[
                "skydive",
                "电脑操控",
                "操控",
                "助手",
                "主控",
                "视觉",
                "语音识别",
                "asr",
                "guardian",
                "安全审查",
                "思考强度",
                "速度",
                "抽帧",
                "原生",
            ],
            Self::Diagnostics => &["诊断", "体检", "服务与诊断", "doctor", "diagnostics"],
            Self::Logs => &["日志", "运行日志", "请求记录", "logs", "log"],
        }
    }
}

/// 侧栏搜索索引的一条：`label` 是用户会搜的口语操作名，`keywords` 是补充同义词。
#[derive(Debug, Clone, Copy)]
pub struct SearchEntry {
    pub page: Page,
    pub label: &'static str,
    pub keywords: &'static str,
}

/// 侧栏搜索静态索引（覆盖 13 个页面的常用设置与操作）。
pub static SEARCH_INDEX: &[SearchEntry] = &[
    // 概览
    SearchEntry {
        page: Page::Overview,
        label: "启动本地服务",
        keywords: "启动 start server 本地服务 伪后端 假后端 服务",
    },
    SearchEntry {
        page: Page::Overview,
        label: "停止本地服务",
        keywords: "停止 stop server 关闭 本地服务 伪后端 假后端",
    },
    SearchEntry {
        page: Page::Overview,
        label: "重启本地服务",
        keywords: "重启 restart server 本地服务 伪后端 假后端",
    },
    SearchEntry {
        page: Page::Overview,
        label: "重载本地服务配置",
        keywords: "重载 reload 配置 config 本地服务",
    },
    SearchEntry {
        page: Page::Overview,
        label: "本地服务状态",
        keywords: "状态 status 健康 health 运行中 本地服务",
    },
    SearchEntry {
        page: Page::Overview,
        label: "当前账号一览",
        keywords: "账号 account 当前 一览 概览",
    },
    SearchEntry {
        page: Page::Overview,
        label: "配置文件位置",
        keywords: "配置文件 config 路径 path 位置 文件",
    },
    // 账号与套餐
    SearchEntry {
        page: Page::Account,
        label: "保存账号",
        keywords: "保存 save 账号 account 写入",
    },
    SearchEntry {
        page: Page::Account,
        label: "写入登录文件",
        keywords: "登录 login 文件 auth.json 写入 账号",
    },
    SearchEntry {
        page: Page::Account,
        label: "修改套餐",
        keywords: "套餐 plan 订阅 subscription 修改",
    },
    SearchEntry {
        page: Page::Account,
        label: "修改名字/邮箱",
        keywords: "名字 name 邮箱 email 昵称 修改 账号",
    },
    SearchEntry {
        page: Page::Account,
        label: "用户 ID",
        keywords: "用户 user_id id user 用户",
    },
    SearchEntry {
        page: Page::Account,
        label: "账号 ID",
        keywords: "账号 account_id account id 账户",
    },
    // 运行模式
    SearchEntry {
        page: Page::Mode,
        label: "切换到官方模式",
        keywords: "运行模式 模式 双模式 official 官方 切换 mode",
    },
    SearchEntry {
        page: Page::Mode,
        label: "切换到本地模式",
        keywords: "运行模式 模式 双模式 local 本地 切换 mode",
    },
    // 账号偏好
    SearchEntry {
        page: Page::Settings,
        label: "保存偏好设置",
        keywords: "保存 save 偏好 preferences 设置 用户设置",
    },
    SearchEntry {
        page: Page::Settings,
        label: "新增偏好项",
        keywords: "新增 add 添加 偏好 setting 项",
    },
    SearchEntry {
        page: Page::Settings,
        label: "移除偏好项",
        keywords: "移除 remove 删除 偏好 setting 项",
    },
    SearchEntry {
        page: Page::Settings,
        label: "语音功能",
        keywords: "语音 voice audio speech 功能",
    },
    SearchEntry {
        page: Page::Settings,
        label: "默认密码管理器",
        keywords: "密码管理器 password manager 默认",
    },
    SearchEntry {
        page: Page::Settings,
        label: "允许改进模型",
        keywords: "改进模型 improve model 训练 数据 允许",
    },
    SearchEntry {
        page: Page::Settings,
        label: "内部知识引用",
        keywords: "内部知识 knowledge 引用 internal",
    },
    SearchEntry {
        page: Page::Settings,
        label: "Flora 网络访问",
        keywords: "flora 网络 network 访问 联网",
    },
    // 模型与接口
    SearchEntry {
        page: Page::Models,
        label: "对话模型",
        keywords: "对话 chat model 模型 主模型",
    },
    SearchEntry {
        page: Page::Models,
        label: "Codex 原生模型",
        keywords: "原生 官方 默认模型 native openai chatgpt 模型 主模型 其他家 自定义",
    },
    SearchEntry {
        page: Page::Models,
        label: "代码审查模型",
        keywords: "代码审查 review model 审查",
    },
    SearchEntry {
        page: Page::Models,
        label: "默认提供方",
        keywords: "默认 default provider 提供方 model_provider",
    },
    SearchEntry {
        page: Page::Models,
        label: "模型目录",
        keywords: "模型目录 catalog model_catalog 目录 json",
    },
    SearchEntry {
        page: Page::Models,
        label: "ChatGPT 后端地址",
        keywords: "chatgpt 后端 base_url openai_base_url 地址 接口",
    },
    SearchEntry {
        page: Page::Models,
        label: "新增模型提供方",
        keywords: "新增 add 提供方 provider 模型 接口",
    },
    SearchEntry {
        page: Page::Models,
        label: "编辑模型提供方",
        keywords: "编辑 edit 修改 提供方 provider 模型 接口",
    },
    SearchEntry {
        page: Page::Models,
        label: "删除模型提供方",
        keywords: "删除 delete remove 提供方 provider 模型 接口",
    },
    SearchEntry {
        page: Page::Models,
        label: "语音转写接口",
        keywords: "语音转写 transcribe whisper 接口 模型 openai 兼容 openai兼容 将请求 gpt-4o-transcribe",
    },
    SearchEntry {
        page: Page::Models,
        label: "实时语音",
        keywords: "实时语音 voice realtime 语音 通话 接口 模型 openai 兼容 openai兼容 将请求 gpt-realtime",
    },
    SearchEntry {
        page: Page::Models,
        label: "电脑操控实时通道",
        keywords: "电脑操控 cua computer use 实时 通道 接口 模型 openai 兼容 openai兼容 将请求 gpt-realtime",
    },
    SearchEntry {
        page: Page::Models,
        label: "图像生成接口",
        keywords: "图像 image 生成 画图 imagegen 编辑 接口 模型 openai 兼容 openai兼容 将请求 gpt-image-1",
    },
    SearchEntry {
        page: Page::Models,
        label: "模型列表上游",
        keywords: "模型列表 目录 代理 upstream magpie 网关 gateway 接口 openai 兼容 openai兼容 将请求",
    },
    // Skydive
    SearchEntry {
        page: Page::Skydive,
        label: "Skydive",
        keywords: "skydive 电脑操控 操控 助手 主控 视觉 语音识别 asr guardian 安全审查 思考强度 速度 抽帧 原生 第三方 自己处理 模型接口 magpie",
    },
    SearchEntry {
        page: Page::Skydive,
        label: "保存 Skydive 配置",
        keywords: "保存 save skydive 运行模式 proxy native 第三方 自己处理 主控 模型 语音识别 asr guardian 思考强度 速度 抽帧",
    },
    SearchEntry {
        page: Page::Models,
        label: "输入框预测",
        keywords: "输入框预测 prediction predict 补全 预测 接口 模型 原生 其他家 openai 兼容 openai兼容 将请求 gpt-4o-mini",
    },
    SearchEntry {
        page: Page::Models,
        label: "听写流式",
        keywords: "听写 流式 听写流式 dictation 语音 转写 websocket 接口 模型 openai 兼容 openai兼容 将请求 gpt-4o-mini-transcribe",
    },
    SearchEntry {
        page: Page::Models,
        label: "保存模型与接口",
        keywords: "保存 save 模型 接口 services openai 兼容 openai兼容 将请求",
    },
    // 官方功能开关
    SearchEntry {
        page: Page::Features,
        label: "官方功能开关",
        keywords: "官方功能开关 功能开关 开关 feature flag 隐藏功能",
    },
    SearchEntry {
        page: Page::Features,
        label: "搜索官方功能开关",
        keywords: "搜索 search 筛选 filter 官方功能开关 开关",
    },
    SearchEntry {
        page: Page::Features,
        label: "其他开关",
        keywords: "其他 other 开关 杂项",
    },
    SearchEntry {
        page: Page::Features,
        label: "Codex 专属功能",
        keywords: "codex 专属 功能 开关",
    },
    SearchEntry {
        page: Page::Features,
        label: "具名配置开关",
        keywords: "dynamic_configs layer_configs 配置开关 记忆 实时语音",
    },
    SearchEntry {
        page: Page::Features,
        label: "服务端功能开关",
        keywords: "服务端 开关 输入框预测 prediction 自动充值 信任联系人",
    },
    SearchEntry {
        page: Page::Features,
        label: "桌面端设置开关",
        keywords: "桌面端 desktop 设置 composer-predictions-enabled 输入框预测",
    },
    // 实验性功能
    SearchEntry {
        page: Page::Lab,
        label: "实验性功能",
        keywords: "实验性功能 实验室 魔法 持续模式 全模型 档位 自动压缩 lab",
    },
    SearchEntry {
        page: Page::Lab,
        label: "持续模式守护",
        keywords: "持续模式 守护 guard 模型目录 覆盖 自动补回",
    },
    // 个性化增强
    SearchEntry {
        page: Page::Personalization,
        label: "个性化增强",
        keywords: "个性化 增强 个性化增强 增强设置 风格指令 AGENTS.md 托管块 personality enhance",
    },
    SearchEntry {
        page: Page::Personalization,
        label: "立即同步个性化增强",
        keywords: "同步 sync 立即同步 AGENTS.md 托管块 个性化 增强",
    },
    // 压缩续接
    SearchEntry {
        page: Page::Continuity,
        label: "压缩续接",
        keywords: "压缩续接 续接 上下文压缩 continuity compaction 接续状态 AGENTS.md 托管块",
    },
    SearchEntry {
        page: Page::Continuity,
        label: "开启压缩续接",
        keywords: "开启 打开 启用 压缩续接 续接 continuity on 托管块 接续状态",
    },
    SearchEntry {
        page: Page::Continuity,
        label: "关闭压缩续接",
        keywords: "关闭 关掉 停用 压缩续接 续接 continuity off 托管块 接续状态",
    },
    SearchEntry {
        page: Page::Continuity,
        label: "立即同步压缩续接",
        keywords: "同步 sync 立即同步 AGENTS.md 托管块 压缩续接 续接 continuity",
    },
    // 客户端配置
    SearchEntry {
        page: Page::Codex,
        label: "客户端功能开关",
        keywords: "客户端 功能开关 feature 开关 config.toml",
    },
    SearchEntry {
        page: Page::Codex,
        label: "插件开关",
        keywords: "插件 plugin 开关",
    },
    SearchEntry {
        page: Page::Codex,
        label: "重新加载配置",
        keywords: "重新加载 reload 刷新 配置 config",
    },
    SearchEntry {
        page: Page::Codex,
        label: "保存客户端配置",
        keywords: "保存 save 客户端 配置 config.toml",
    },
    SearchEntry {
        page: Page::Codex,
        label: "模型提供方",
        keywords: "模型 提供方 provider model_provider",
    },
    SearchEntry {
        page: Page::Codex,
        label: "接口地址",
        keywords: "接口 地址 base_url url 端点",
    },
    SearchEntry {
        page: Page::Codex,
        label: "模型目录文件",
        keywords: "模型目录 catalog model_catalog 文件 json",
    },
    // 服务与诊断
    SearchEntry {
        page: Page::Diagnostics,
        label: "重新体检",
        keywords: "重新 体检 doctor 检查 诊断",
    },
    SearchEntry {
        page: Page::Diagnostics,
        label: "自动补齐域名指向",
        keywords: "域名 hosts 自动补齐 指向 修复",
    },
    SearchEntry {
        page: Page::Diagnostics,
        label: "证书状态",
        keywords: "证书 cert 证书状态 状态",
    },
    SearchEntry {
        page: Page::Diagnostics,
        label: "未识别请求",
        keywords: "未识别 unmodeled 请求 未知",
    },
    SearchEntry {
        page: Page::Diagnostics,
        label: "刷新未识别请求",
        keywords: "刷新 refresh 未识别 unmodeled 请求",
    },
    // 运行日志
    SearchEntry {
        page: Page::Logs,
        label: "刷新日志",
        keywords: "刷新 refresh 日志 logs",
    },
    SearchEntry {
        page: Page::Logs,
        label: "只看未识别或出错的",
        keywords: "只看 过滤 filter 未识别 出错 错误 日志",
    },
    SearchEntry {
        page: Page::Logs,
        label: "日志文件位置",
        keywords: "日志 log 文件 路径 位置",
    },
];

/// 在侧栏搜索索引中按关键字查找：去首尾空白、转小写后按子串匹配条目、关键词、页面名与页面别名。
/// 空查询返回空；最多返回 `limit` 条。
pub fn search(query: &str, limit: usize) -> Vec<&'static SearchEntry> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    SEARCH_INDEX
        .iter()
        .filter(|entry| entry_matches(entry, &q))
        .take(limit)
        .collect()
}

fn entry_matches(entry: &SearchEntry, q: &str) -> bool {
    let contains = |text: &str| text.to_lowercase().contains(q);
    contains(entry.label)
        || contains(entry.keywords)
        || contains(entry.page.nav_label())
        || entry
            .page
            .search_aliases()
            .iter()
            .any(|alias| contains(alias))
}

#[cfg(test)]
#[path = "nav_tests.rs"]
mod tests;
