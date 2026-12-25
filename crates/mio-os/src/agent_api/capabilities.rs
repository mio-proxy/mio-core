use serde_json::{Value, json};

use super::AgentApiBrandConfig;

pub(super) struct CapDef {
    pub(super) name: &'static str,
    pub(super) category: &'static str,
    pub(super) summary: &'static str,
    pub(super) mutating: bool,
    pub(super) dangerous: bool,
    pub(super) tags: &'static [&'static str],
    pub(super) keywords: &'static str,
    pub(super) include_dsl: bool,
    pub(super) parameters: fn() -> Value,
    pub(super) examples: fn() -> Value,
}

pub(super) fn capabilities() -> &'static [CapDef] {
    static CAPS: &[CapDef] = &[
        // ------------------------------------------------------------------
        // System & UI
        // ------------------------------------------------------------------
        CapDef {
            name: "get_status",
            category: "system",
            summary: "读取服务运行状态、出站模式、系统代理/TUN、内核信息、流量速率与各模块摘要计数。",
            mutating: false,
            dangerous: false,
            tags: &["status", "service", "traffic"],
            keywords: "状态 概览 运行 流量 速率 代理 tun status overview",
            include_dsl: false,
            parameters: || json!({}),
            examples: || json!([{}]),
        },
        CapDef {
            name: "control_service",
            category: "system",
            summary: "启动、停止、重启或热重载代理内核服务。",
            mutating: true,
            dangerous: true,
            tags: &["service", "start", "stop", "restart", "reload"],
            keywords: "启动 停止 重启 热重载 内核 服务 start stop restart reload service",
            include_dsl: false,
            parameters: || json!({
                "action": "start | stop | restart | reload | toggle"
            }),
            examples: || json!([{ "action": "restart" }]),
        },
        CapDef {
            name: "set_outbound_mode",
            category: "system",
            summary: "切换出站路由模式（规则 / 全局 / 直连），实时同步界面与运行中内核。",
            mutating: true,
            dangerous: false,
            tags: &["mode", "rule", "global", "direct"],
            keywords: "模式 规则 全局 直连 出站 mode rule global direct",
            include_dsl: false,
            parameters: || json!({
                "mode": "rule | global | direct"
            }),
            examples: || json!([{ "mode": "rule" }]),
        },
        CapDef {
            name: "set_system_proxy",
            category: "system",
            summary: "开启或关闭操作系统代理（系统代理开关实时同步）。",
            mutating: true,
            dangerous: false,
            tags: &["system-proxy", "proxy"],
            keywords: "系统代理 开关 system proxy enable disable",
            include_dsl: false,
            parameters: || json!({
                "enabled": "boolean"
            }),
            examples: || json!([{ "enabled": true }]),
        },
        CapDef {
            name: "set_tun",
            category: "system",
            summary: "开启或关闭 TUN 虚拟网卡模式（未提权时可能会弹出界面提权引导）。",
            mutating: true,
            dangerous: true,
            tags: &["tun", "vpn"],
            keywords: "tun 虚拟网卡 透明代理 开关 enable disable",
            include_dsl: false,
            parameters: || json!({
                "enabled": "boolean"
            }),
            examples: || json!([{ "enabled": false }]),
        },
        CapDef {
            name: "navigate_ui",
            category: "system",
            summary: "切换主界面导航页签、设置分区、窗口显隐或隐私模式，实时同步界面状态。",
            mutating: true,
            dangerous: false,
            tags: &["ui", "navigate", "tab"],
            keywords: "切换 页面 导航 设置 标签 隐私 窗口 navigate ui tab settings privacy",
            include_dsl: false,
            parameters: || json!({
                "tab": "dashboard | groups | profiles | connections | logs | settings (可选)",
                "settings_tab": "kernel | general | appearance | data | ai | about (可选)",
                "window_visible": "boolean (可选)",
                "privacy_mode": "boolean (可选)"
            }),
            examples: || json!([{ "tab": "settings", "settings_tab": "ai" }]),
        },
        CapDef {
            name: "probe_connectivity",
            category: "diagnostic",
            summary: "触发全部连通性测试目标（Google/GitHub/YouTube/百度等）并返回最新结果。",
            mutating: false,
            dangerous: false,
            tags: &["connectivity", "probe", "latency"],
            keywords: "连通性 测试 延迟 探测 connectivity probe ping test",
            include_dsl: false,
            parameters: || json!({}),
            examples: || json!([{}]),
        },
        // ------------------------------------------------------------------
        // Settings & Kernel
        // ------------------------------------------------------------------
        CapDef {
            name: "get_preferences",
            category: "settings",
            summary: "读取当前应用偏好设置（端口、下载镜像、GeoIP/GeoSite 数据源、内核、外观、语言、系统代理旁路等，不含云同步密钥）。",
            mutating: false,
            dangerous: false,
            tags: &["settings", "preferences"],
            keywords: "设置 偏好 端口 镜像 geoip geosite 主题 语言 preferences settings",
            include_dsl: false,
            parameters: || json!({}),
            examples: || json!([{}]),
        },
        CapDef {
            name: "update_preferences",
            category: "settings",
            summary: "修改应用偏好设置并持久化，必要时自动同步系统代理与运行中内核。",
            mutating: true,
            dangerous: false,
            tags: &["settings", "preferences", "port", "mirror", "geo", "theme"],
            keywords: "修改 设置 偏好 端口 局域网 镜像 geoip geosite 日志级别 主题 强调色 材质 语言 自启动 托盘 测速 旁路 update preferences settings",
            include_dsl: false,
            parameters: || json!({
                "accentColor": "blue | graphite | purple | orange | green",
                "language": "zh-CN | en",
                "theme": "system | light | dark",
                "windowBackdrop": "window | hud | none",
                "editorFontSize": "integer (10..24)",
                "launchAtStartup": "boolean",
                "silentStart": "boolean",
                "minimizeToTray": "boolean",
                "autoConnect": "boolean",
                "autoCheckAppUpdate": "boolean",
                "privacyMode": "boolean",
                "kernelCacheCleanupPolicy": "clearOnChange | never",
                "geoipDataSource": "0 | 1 | 2 | 3",
                "geositeDataSource": "0 | 1 | 2 | 3",
                "downloadMirror": "0 (mirrorFirst) | 1 (directFirst)",
                "coreLogLevel": "trace | debug | info | warn | error",
                "outboundMode": "rule | global | direct",
                "autoDisconnectOnSwitch": "boolean",
                "useProxyForRemoteUpdates": "boolean",
                "subscriptionUserAgent": "string",
                "systemProxyBypass": "string[]",
                "urlTestUrl": "string (https://...)",
                "urlTestTimeoutMs": "integer (500..30000)",
                "mixedPort": "integer (1024..65535)",
                "allowLan": "boolean"
            }),
            examples: || json!([{ "mixedPort": 7890, "allowLan": false, "downloadMirror": 0 }]),
        },
        CapDef {
            name: "get_kernel_status",
            category: "kernel",
            summary: "读取当前内核类型、安装状态、版本号、路径、支持性及最新检查结果。",
            mutating: false,
            dangerous: false,
            tags: &["kernel", "version"],
            keywords: "内核 状态 版本 路径 kernel version status",
            include_dsl: false,
            parameters: || json!({}),
            examples: || json!([{}]),
        },
        CapDef {
            name: "switch_kernel",
            category: "kernel",
            summary: "切换内核类型（MioCat 支持 concord / mihomo / clash-rs / meow；MioBox 为 sing-box）。",
            mutating: true,
            dangerous: false,
            tags: &["kernel", "switch"],
            keywords: "切换 内核 concord mihomo clash-rs meow sing-box switch kernel",
            include_dsl: false,
            parameters: || json!({
                "kernel_type": "string (如 concord | mihomo | clash-rs | meow | sing-box)"
            }),
            examples: || json!([{ "kernel_type": "mihomo" }]),
        },
        CapDef {
            name: "check_kernel_update",
            category: "kernel",
            summary: "检查当前内核是否有可更新的最新版本，并返回检查结果。",
            mutating: false,
            dangerous: false,
            tags: &["kernel", "update", "check"],
            keywords: "检查 内核 更新 最新 版本 check kernel update latest",
            include_dsl: false,
            parameters: || json!({}),
            examples: || json!([{}]),
        },
        CapDef {
            name: "install_latest_kernel",
            category: "kernel",
            summary: "下载并安装当前内核类型的最新版本（运行中会自动停止内核后更新）。",
            mutating: true,
            dangerous: false,
            tags: &["kernel", "update", "install", "download"],
            keywords: "安装 下载 更新 最新 内核 install download update latest kernel",
            include_dsl: false,
            parameters: || json!({}),
            examples: || json!([{}]),
        },
        CapDef {
            name: "update_geo_data",
            category: "kernel",
            summary: "手动触发更新 GeoIP / GeoSite 数据文件。",
            mutating: true,
            dangerous: false,
            tags: &["geo", "geoip", "geosite"],
            keywords: "更新 geo geoip geosite 数据库 update geo",
            include_dsl: false,
            parameters: || json!({}),
            examples: || json!([{}]),
        },
        CapDef {
            name: "clear_kernel_cache",
            category: "kernel",
            summary: "清理内核运行缓存（如 cache.db / Fake-IP / DNS 缓存）。",
            mutating: true,
            dangerous: true,
            tags: &["kernel", "cache", "clear"],
            keywords: "清理 清空 缓存 cache clear kernel",
            include_dsl: false,
            parameters: || json!({}),
            examples: || json!([{}]),
        },
        // ------------------------------------------------------------------
        // Profiles & Subscriptions
        // ------------------------------------------------------------------
        CapDef {
            name: "list_profiles",
            category: "profile",
            summary: "列出所有配置文件（Profile）摘要、选中状态、订阅元信息与流量用量。",
            mutating: false,
            dangerous: false,
            tags: &["profile", "list", "subscription"],
            keywords: "配置 订阅 列表 profile list subscription",
            include_dsl: false,
            parameters: || json!({}),
            examples: || json!([{}]),
        },
        CapDef {
            name: "get_profile",
            category: "profile",
            summary: "按 profile_id / profile_name（省略则取当前选中）读取配置元数据及完整配置原文。",
            mutating: false,
            dangerous: false,
            tags: &["profile", "read", "content"],
            keywords: "读取 查看 配置 原文 内容 get read profile content yaml json",
            include_dsl: false,
            parameters: || json!({
                "profile_id": "string (可选)",
                "profile_name": "string (可选)"
            }),
            examples: || json!([{}]),
        },
        CapDef {
            name: "create_profile",
            category: "profile",
            summary: "创建新的本地配置（若省略 content 则使用默认模板），可选立即选中并激活。",
            mutating: true,
            dangerous: false,
            tags: &["profile", "create"],
            keywords: "新建 创建 配置 本地 create profile local",
            include_dsl: true,
            parameters: || json!({
                "name": "string (必填)",
                "content": "string (可选，YAML 或 JSON 配置原文)",
                "select": "boolean (可选，默认 true)"
            }),
            examples: || json!([{ "name": "自定义配置", "select": true }]),
        },
        CapDef {
            name: "update_profile",
            category: "profile",
            summary: "修改已有配置的名称、原文内容、订阅 URL 或自动更新间隔；若为当前配置会自动刷新运行态。",
            mutating: true,
            dangerous: false,
            tags: &["profile", "update", "edit"],
            keywords: "修改 编辑 更新 配置 保存 update edit save profile",
            include_dsl: true,
            parameters: || json!({
                "profile_id": "string (与 profile_name 二选一，省略则当前配置)",
                "profile_name": "string (可选)",
                "name": "string (可选，新名称)",
                "content": "string (可选，完整新原文)",
                "url": "string (可选，订阅 URL)",
                "auto_update": "boolean (可选)",
                "auto_update_interval_minutes": "integer (可选)",
                "convert_config": "{ enabled, ruleMode: 'preserve' | 'overwrite', templateId?, autoRegionGroups?, filterInfoNodes? } (可选，仅远端订阅)"
            }),
            examples: || json!([{ "name": "重命名配置" }]),
        },
        CapDef {
            name: "import_profile",
            category: "profile",
            summary: "从订阅 URL、代理节点分享链接（ss:// / vmess:// / vless:// / trojan:// / hy2:// 等）或原始文本导入配置并自动转换。",
            mutating: true,
            dangerous: false,
            tags: &["profile", "import", "subscription", "convert"],
            keywords: "导入 订阅 链接 节点 转换 import subscription url vmess vless trojan ss hy2 convert",
            include_dsl: false,
            parameters: || json!({
                "input": "string (必填，订阅 URL、分享链接或多行文本/YAML/JSON)",
                "name": "string (可选)",
                "select": "boolean (可选，默认 true)",
                "use_proxy": "boolean (可选，下载订阅时是否走当前代理)",
                "convert": "boolean (可选，是否强制开启或关闭格式转换)",
                "rule_mode": "preserve | overwrite | none (可选；省略时本地分享链接或跨格式配置会自动转换)",
                "template_id": "string (可选，rule_mode=overwrite 时使用)",
                "auto_region_groups": "boolean (可选，默认 true)",
                "filter_info_nodes": "boolean (可选，默认 true)",
                "auto_update": "boolean (可选，仅远端订阅，默认 true)",
                "auto_update_interval_minutes": "integer (可选，仅远端订阅)"
            }),
            examples: || json!([{ "input": "https://example.com/sub", "name": "主力订阅" }]),
        },
        CapDef {
            name: "select_profile",
            category: "profile",
            summary: "切换当前激活的配置（运行中会自动重载或重启内核）。",
            mutating: true,
            dangerous: false,
            tags: &["profile", "select", "switch"],
            keywords: "切换 选中 激活 配置 select switch profile",
            include_dsl: false,
            parameters: || json!({
                "profile_id": "string (与 profile_name 二选一)",
                "profile_name": "string (与 profile_id 二选一)"
            }),
            examples: || json!([{ "profile_name": "主力订阅" }]),
        },
        CapDef {
            name: "sync_profile",
            category: "profile",
            summary: "立即同步远端订阅配置。",
            mutating: true,
            dangerous: false,
            tags: &["profile", "sync", "update"],
            keywords: "同步 更新 拉取 订阅 sync refresh update subscription profile",
            include_dsl: false,
            parameters: || json!({
                "profile_id": "string (可选，省略则当前配置)",
                "profile_name": "string (可选)"
            }),
            examples: || json!([{}]),
        },
        CapDef {
            name: "duplicate_profile",
            category: "profile",
            summary: "将指定配置（包括远端订阅）复制为新的本地可编辑副本。",
            mutating: true,
            dangerous: false,
            tags: &["profile", "copy", "duplicate"],
            keywords: "复制 副本 克隆 配置 copy duplicate clone profile",
            include_dsl: false,
            parameters: || json!({
                "profile_id": "string (可选，省略则当前配置)",
                "profile_name": "string (可选)"
            }),
            examples: || json!([{}]),
        },
        CapDef {
            name: "delete_profile",
            category: "profile",
            summary: "删除指定配置（危险操作）。",
            mutating: true,
            dangerous: true,
            tags: &["profile", "delete"],
            keywords: "删除 移除 配置 delete remove profile",
            include_dsl: false,
            parameters: || json!({
                "profile_id": "string (与 profile_name 二选一)",
                "profile_name": "string (与 profile_id 二选一)"
            }),
            examples: || json!([{ "profile_name": "废弃配置" }]),
        },
        CapDef {
            name: "validate_profile",
            category: "profile",
            summary: "校验指定配置或草稿原文是否符合当前内核格式要求。",
            mutating: false,
            dangerous: false,
            tags: &["profile", "validate", "check"],
            keywords: "校验 检查 语法 验证 配置 validate check profile",
            include_dsl: false,
            parameters: || json!({
                "content": "string (可选，校验草稿原文)",
                "profile_id": "string (可选)",
                "profile_name": "string (可选)"
            }),
            examples: || json!([{}]),
        },
        CapDef {
            name: "preview_runtime_config",
            category: "profile",
            summary: "预览叠加全部自定义规则、DNS 覆写、覆写脚本与偏好设置后的最终生效配置。",
            mutating: false,
            dangerous: false,
            tags: &["profile", "preview", "runtime"],
            keywords: "预览 最终 生效 配置 运行时 preview runtime effective config",
            include_dsl: false,
            parameters: || json!({
                "profile_id": "string (可选，省略则当前配置)",
                "profile_name": "string (可选)"
            }),
            examples: || json!([{}]),
        },
        // ------------------------------------------------------------------
        // DNS & Custom Rules
        // ------------------------------------------------------------------
        CapDef {
            name: "get_dns_override",
            category: "dns",
            summary: "读取当前 DNS 覆写设置（模式、防泄漏、主上游、国内上游、Fake-IP、DNS 劫持等）。",
            mutating: false,
            dangerous: false,
            tags: &["dns", "get"],
            keywords: "dns 读取 查看 覆写 防泄漏 get dns override",
            include_dsl: false,
            parameters: || json!({}),
            examples: || json!([{}]),
        },
        CapDef {
            name: "update_dns_override",
            category: "dns",
            summary: "修改 DNS 覆写设置（如切换 follow/antiLeak/custom、开关 Fake-IP 或自定义国内外 DNS 上游），实时同步并应用到内核。",
            mutating: true,
            dangerous: false,
            tags: &["dns", "override", "update"],
            keywords: "dns 修改 设置 覆写 防泄漏 上游 fakeip hijack update dns",
            include_dsl: true,
            parameters: || json!({
                "mode": "follow | anti-leak | custom (可选)",
                "fakeIp": "boolean (可选)",
                "ipv6": "boolean (可选)",
                "respectRules": "boolean (可选)",
                "domesticServers": "string[] (可选，如 [\"https://dns.alidns.com/dns-query\"])",
                "overseasServers": "string[] (可选，如 [\"https://1.1.1.1/dns-query\"])",
                "fakeIpFilter": "string[] (可选)"
            }),
            examples: || json!([{ "mode": "anti-leak", "fakeIp": true }]),
        },
        CapDef {
            name: "list_custom_rules",
            category: "rule",
            summary: "列出指定配置（或当前配置）的全部自定义规则及其目标策略组。",
            mutating: false,
            dangerous: false,
            tags: &["rule", "list"],
            keywords: "规则 列表 自定义 rule list custom",
            include_dsl: true,
            parameters: || json!({
                "profile_id": "string (可选)",
                "profile_name": "string (可选)"
            }),
            examples: || json!([{}]),
        },
        CapDef {
            name: "add_custom_rule",
            category: "rule",
            summary: "新增一条自定义路由规则（域名/后缀/关键词/IP-CIDR/进程/规则集），实时同步界面与运行态。",
            mutating: true,
            dangerous: false,
            tags: &["rule", "add", "create"],
            keywords: "增加 新增 添加 创建 规则 域名 ip 进程 直连 代理 拦截 add create rule domain cidr process",
            include_dsl: true,
            parameters: || json!({
                "matchType": "domain | domain-suffix | domain-keyword | ip-cidr | process-name | raw (必填)",
                "value": "string (必填，如 openai.com 或 192.168.0.0/16)",
                "target": "string (必填，目标策略组或 DIRECT / REJECT)",
                "position": "prepend | append (可选，默认 prepend)",
                "profile_id": "string (可选，省略则全局规则)"
            }),
            examples: || json!([
                { "matchType": "domain-suffix", "value": "openai.com", "target": "Proxy", "position": "prepend" }
            ]),
        },
        CapDef {
            name: "toggle_custom_rule",
            category: "rule",
            summary: "启用或禁用指定自定义规则。",
            mutating: true,
            dangerous: false,
            tags: &["rule", "toggle"],
            keywords: "开关 启用 禁用 规则 toggle enable disable rule",
            include_dsl: false,
            parameters: || json!({
                "rule_id": "string (必填)",
                "enabled": "boolean (必填)",
                "profile_id": "string (可选)"
            }),
            examples: || json!([{ "rule_id": "rule-xxx", "enabled": false }]),
        },
        CapDef {
            name: "delete_custom_rule",
            category: "rule",
            summary: "删除指定自定义规则（危险操作）。",
            mutating: true,
            dangerous: true,
            tags: &["rule", "delete"],
            keywords: "删除 移除 规则 delete remove rule",
            include_dsl: false,
            parameters: || json!({
                "rule_id": "string (必填)",
                "profile_id": "string (可选)"
            }),
            examples: || json!([{ "rule_id": "rule-xxx" }]),
        },
        CapDef {
            name: "reset_runtime_overrides",
            category: "rule",
            summary: "重置当前配置的所有运行时覆写（清空自定义规则并恢复默认 DNS 覆写，危险操作）。",
            mutating: true,
            dangerous: true,
            tags: &["override", "dns", "rule", "reset"],
            keywords: "重置 清空 覆写 规则 dns reset runtime overrides",
            include_dsl: false,
            parameters: || json!({}),
            examples: || json!([{}]),
        },
        // ------------------------------------------------------------------
        // Overrides (YAML / JSON / JS)
        // ------------------------------------------------------------------
        CapDef {
            name: "list_overrides",
            category: "override",
            summary: "列出全部全局/指定配置覆写脚本（YAML / JSON / JS）及启用状态与排序。",
            mutating: false,
            dangerous: false,
            tags: &["override", "script", "list"],
            keywords: "覆写 脚本 列表 override script yaml json js list",
            include_dsl: false,
            parameters: || json!({}),
            examples: || json!([{}]),
        },
        CapDef {
            name: "get_override",
            category: "override",
            summary: "读取指定覆写脚本的元数据与完整内容。",
            mutating: false,
            dangerous: false,
            tags: &["override", "script", "read"],
            keywords: "读取 查看 覆写 脚本 内容 get override script",
            include_dsl: false,
            parameters: || json!({
                "override_id": "string (与 override_name 二选一)",
                "override_name": "string (与 override_id 二选一)"
            }),
            examples: || json!([{ "override_name": "自定义覆写" }]),
        },
        CapDef {
            name: "save_override",
            category: "override",
            summary: "创建或更新 YAML/JSON/JS 覆写脚本（支持全局或指定 Profile 作用域及远端 URL）。",
            mutating: true,
            dangerous: false,
            tags: &["override", "script", "save", "create", "update"],
            keywords: "创建 新建 编辑 保存 覆写 脚本 yaml json js save create update override script",
            include_dsl: true,
            parameters: || json!({
                "id": "string (可选，传入则更新)",
                "name": "string (必填)",
                "kind": "merge | script (必填)",
                "scope": "global | profile (可选，默认 global)",
                "sourceType": "local | remote (可选，默认 local)",
                "url": "string (可选，sourceType=remote 时必填)",
                "content": "string (必填，YAML/JSON merge 片段或 JS 脚本)",
                "enabled": "boolean (可选，默认 true)"
            }),
            examples: || json!([{ "name": "添加分流规则", "kind": "merge", "scope": "global", "content": "rules:\n  - DOMAIN-SUFFIX,example.com,DIRECT\n" }]),
        },
        CapDef {
            name: "toggle_override",
            category: "override",
            summary: "启用或禁用指定覆写脚本。",
            mutating: true,
            dangerous: false,
            tags: &["override", "toggle"],
            keywords: "开关 启用 禁用 覆写 脚本 toggle override",
            include_dsl: false,
            parameters: || json!({
                "override_id": "string (与 override_name 二选一)",
                "override_name": "string (可选)",
                "enabled": "boolean (必填)"
            }),
            examples: || json!([{ "override_name": "自定义覆写", "enabled": false }]),
        },
        CapDef {
            name: "move_override",
            category: "override",
            summary: "调整覆写脚本执行顺序（上移 / 下移）。",
            mutating: true,
            dangerous: false,
            tags: &["override", "move", "order"],
            keywords: "排序 上移 下移 顺序 覆写 move order override",
            include_dsl: false,
            parameters: || json!({
                "override_id": "string (与 override_name 二选一)",
                "override_name": "string (可选)",
                "direction": "up | down (必填)"
            }),
            examples: || json!([{ "override_name": "自定义覆写", "direction": "up" }]),
        },
        CapDef {
            name: "delete_override",
            category: "override",
            summary: "删除指定覆写脚本（危险操作）。",
            mutating: true,
            dangerous: true,
            tags: &["override", "delete"],
            keywords: "删除 移除 覆写 脚本 delete override",
            include_dsl: false,
            parameters: || json!({
                "override_id": "string (与 override_name 二选一)",
                "override_name": "string (可选)"
            }),
            examples: || json!([{ "override_name": "旧覆写" }]),
        },
        CapDef {
            name: "sync_override",
            category: "override",
            summary: "立即从远端拉取并更新指定远端覆写脚本。",
            mutating: true,
            dangerous: false,
            tags: &["override", "sync"],
            keywords: "同步 拉取 更新 远端 覆写 sync override",
            include_dsl: false,
            parameters: || json!({
                "override_id": "string (与 override_name 二选一)",
                "override_name": "string (可选)"
            }),
            examples: || json!([{ "override_name": "远端覆写" }]),
        },
        CapDef {
            name: "set_profile_overrides",
            category: "override",
            summary: "为指定配置绑定局部覆写脚本 ID 列表。",
            mutating: true,
            dangerous: false,
            tags: &["override", "profile", "bind"],
            keywords: "绑定 配置 覆写 列表 bind set profile overrides",
            include_dsl: false,
            parameters: || json!({
                "profile_id": "string (可选，省略则当前配置)",
                "override_ids": "string[] (必填)"
            }),
            examples: || json!([{ "override_ids": [] }]),
        },
        // ------------------------------------------------------------------
        // Rule Templates
        // ------------------------------------------------------------------
        CapDef {
            name: "list_rule_templates",
            category: "rule_template",
            summary: "列出内置与自定义订阅转换规则模板。",
            mutating: false,
            dangerous: false,
            tags: &["rule-template", "list"],
            keywords: "规则 模板 列表 rule template list",
            include_dsl: false,
            parameters: || json!({}),
            examples: || json!([{}]),
        },
        CapDef {
            name: "save_rule_template",
            category: "rule_template",
            summary: "创建或编辑自定义规则模板。",
            mutating: true,
            dangerous: false,
            tags: &["rule-template", "save"],
            keywords: "创建 新建 编辑 保存 规则 模板 save rule template",
            include_dsl: false,
            parameters: || json!({
                "id": "string (可选，传入则更新)",
                "name": "string (必填)",
                "description": "string (可选)",
                "primaryGroupName": "string (可选)",
                "autoGroupName": "string (可选)",
                "extraGroups": "Array<{ name, preferDirect? }> (可选)",
                "ruleSets": "Array<{ id, tag, enabled, behavior, clashUrl, singboxUrl, target }> (可选)",
                "finalTarget": "string (可选，默认 PROXY)"
            }),
            examples: || json!([{ "name": "极简分流模板", "groups": [], "ruleSets": [], "finalTarget": "Proxy" }]),
        },
        CapDef {
            name: "duplicate_rule_template",
            category: "rule_template",
            summary: "复制现有规则模板（内置或自定义）生成新自定义模板。",
            mutating: true,
            dangerous: false,
            tags: &["rule-template", "duplicate"],
            keywords: "复制 规则 模板 duplicate copy rule template",
            include_dsl: false,
            parameters: || json!({
                "template_id": "string (必填)"
            }),
            examples: || json!([{ "template_id": "default" }]),
        },
        CapDef {
            name: "delete_rule_template",
            category: "rule_template",
            summary: "删除自定义规则模板（危险操作）。",
            mutating: true,
            dangerous: true,
            tags: &["rule-template", "delete"],
            keywords: "删除 规则 模板 delete rule template",
            include_dsl: false,
            parameters: || json!({
                "template_id": "string (必填)"
            }),
            examples: || json!([{ "template_id": "tpl-xxx" }]),
        },
        // ------------------------------------------------------------------
        // Proxy Groups & Delay
        // ------------------------------------------------------------------
        CapDef {
            name: "list_proxy_groups",
            category: "proxy",
            summary: "列出所有策略组、当前选中节点、候选节点及延迟信息。",
            mutating: false,
            dangerous: false,
            tags: &["proxy", "group", "node", "list"],
            keywords: "策略组 节点 列表 延迟 proxy group node list delay",
            include_dsl: false,
            parameters: || json!({}),
            examples: || json!([{}]),
        },
        CapDef {
            name: "select_proxy",
            category: "proxy",
            summary: "切换指定策略组的当前选中节点，实时同步界面与运行中内核。",
            mutating: true,
            dangerous: false,
            tags: &["proxy", "group", "select"],
            keywords: "切换 选择 节点 策略组 select proxy node group",
            include_dsl: false,
            parameters: || json!({
                "group": "string (必填，策略组名)",
                "node": "string (必填，节点名)"
            }),
            examples: || json!([{ "group": "Proxy", "node": "HK-01" }]),
        },
        CapDef {
            name: "unfix_proxy",
            category: "proxy",
            summary: "解除策略组的固定选择（若内核支持）。",
            mutating: true,
            dangerous: false,
            tags: &["proxy", "unfix"],
            keywords: "取消 固定 节点 策略组 unfix proxy group",
            include_dsl: false,
            parameters: || json!({
                "group": "string (必填，策略组名)"
            }),
            examples: || json!([{ "group": "Auto" }]),
        },
        CapDef {
            name: "test_proxy_delay",
            category: "proxy",
            summary: "触发单节点、单个策略组或全部策略组的延迟测速。",
            mutating: false,
            dangerous: false,
            tags: &["proxy", "delay", "speedtest"],
            keywords: "测速 延迟 测试 节点 策略组 test delay ping speed",
            include_dsl: false,
            parameters: || json!({
                "group": "string (可选；省略则测全部策略组)",
                "node": "string (可选；同时指定 group 与 node 则只测单节点)"
            }),
            examples: || json!([{}]),
        },
        // ------------------------------------------------------------------
        // Connections & Logs
        // ------------------------------------------------------------------
        CapDef {
            name: "list_connections",
            category: "diagnostic",
            summary: "查询当前活跃网络连接（支持按关键词过滤和返回上限）。",
            mutating: false,
            dangerous: false,
            tags: &["connections", "diagnostic"],
            keywords: "连接 列表 活跃 流量 进程 connections list diagnostic",
            include_dsl: false,
            parameters: || json!({
                "search": "string (可选，按域名/IP/进程/规则/链路过滤)",
                "limit": "integer (可选，默认 100，最大 500)"
            }),
            examples: || json!([{ "search": "openai", "limit": 50 }]),
        },
        CapDef {
            name: "close_connections",
            category: "diagnostic",
            summary: "关闭单条指定连接或全部活跃连接（全部关闭标为 dangerous）。",
            mutating: true,
            dangerous: true,
            tags: &["connections", "close"],
            keywords: "关闭 断开 连接 close disconnect connections",
            include_dsl: false,
            parameters: || json!({
                "connection_id": "string (可选；省略且 all=true 时关闭全部)",
                "all": "boolean (可选)"
            }),
            examples: || json!([{ "all": true }]),
        },
        CapDef {
            name: "get_logs",
            category: "diagnostic",
            summary: "检索运行日志（支持级别、来源、关键词过滤和条数上限）。",
            mutating: false,
            dangerous: false,
            tags: &["logs", "diagnostic"],
            keywords: "日志 查询 错误 警告 logs search error warn diagnostic",
            include_dsl: false,
            parameters: || json!({
                "level": "trace | debug | info | warn | error (可选)",
                "source": "app | core (可选)",
                "search": "string (可选)",
                "limit": "integer (可选，默认 100，最大 500)"
            }),
            examples: || json!([{ "level": "warn", "limit": 50 }]),
        },
        CapDef {
            name: "clear_logs",
            category: "diagnostic",
            summary: "清空内存与本地日志文件（危险操作）。",
            mutating: true,
            dangerous: true,
            tags: &["logs", "clear"],
            keywords: "清空 清理 日志 clear logs",
            include_dsl: false,
            parameters: || json!({}),
            examples: || json!([{}]),
        },
    ];
    CAPS
}

pub(super) fn find_capability(name: &str) -> Option<&'static CapDef> {
    capabilities().iter().find(|c| c.name == name)
}

pub(super) fn compact_capabilities_json(_brand: &AgentApiBrandConfig) -> Value {
    let items: Vec<Value> = capabilities()
        .iter()
        .map(|c| {
            json!({
                "name": c.name,
                "category": c.category,
                "summary": c.summary,
                "mutating": c.mutating,
                "dangerous": c.dangerous,
                "tags": c.tags
            })
        })
        .collect();
    Value::Array(items)
}

pub(super) fn recommend_capabilities_json(intent: &str, _brand: &AgentApiBrandConfig) -> Value {
    let trimmed = intent.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return compact_capabilities_json(_brand);
    }
    let tokens: Vec<&str> = trimmed
        .split(|ch: char| ch.is_whitespace() || ch == ',' || ch == '、' || ch == '/')
        .filter(|s| !s.is_empty())
        .collect();

    let mut scored: Vec<(i32, &CapDef)> = Vec::new();
    for cap in capabilities() {
        let mut score = 0;
        let name_l = cap.name.to_ascii_lowercase();
        let cat_l = cap.category.to_ascii_lowercase();
        let sum_l = cap.summary.to_ascii_lowercase();
        let kw_l = cap.keywords.to_ascii_lowercase();
        for tok in &tokens {
            if name_l == *tok {
                score += 20;
            } else if name_l.contains(tok) {
                score += 10;
            }
            if cat_l.contains(tok) {
                score += 6;
            }
            if kw_l.contains(tok) {
                score += 5;
            }
            if sum_l.contains(tok) {
                score += 3;
            }
        }
        if score > 0 {
            scored.push((score, cap));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(b.1.name)));
    let items: Vec<Value> = scored
        .into_iter()
        .take(10)
        .map(|(_, c)| {
            json!({
                "name": c.name,
                "category": c.category,
                "summary": c.summary,
                "mutating": c.mutating,
                "dangerous": c.dangerous,
                "tags": c.tags
            })
        })
        .collect();
    Value::Array(items)
}

pub(super) fn capability_detail_json(name: &str, brand: &AgentApiBrandConfig) -> Option<Value> {
    let cap = find_capability(name)?;
    let mut obj = json!({
        "name": cap.name,
        "category": cap.category,
        "summary": cap.summary,
        "mutating": cap.mutating,
        "dangerous": cap.dangerous,
        "tags": cap.tags,
        "parameters": (cap.parameters)(),
        "examples": (cap.examples)()
    });
    if cap.include_dsl {
        obj.as_object_mut()
            .unwrap()
            .insert("dsl_reference".to_owned(), build_dsl_reference_json(brand));
    }
    Some(obj)
}

pub(super) fn build_dsl_reference_json(brand: &AgentApiBrandConfig) -> Value {
    json!({
        "service": brand.service,
        "config_format": brand.config_format,
        "kernel_types": brand.kernel_types,
        "custom_rule": {
            "matchType": ["domain", "domain-suffix", "domain-keyword", "ip-cidr", "process-name", "raw"],
            "position": ["prepend", "append"],
            "example": {
                "matchType": "domain-suffix",
                "value": "openai.com",
                "target": "Proxy",
                "position": "prepend"
            }
        },
        "dns_override": {
            "mode": ["follow", "anti-leak", "custom"],
            "fields": ["mode", "fakeIp", "ipv6", "respectRules", "domesticServers", "overseasServers", "fakeIpFilter"]
        },
        "override_scripts": {
            "kinds": ["merge", "script"],
            "scopes": ["global", "profile"],
            "sourceTypes": ["local", "remote"],
            "js_contract": "function main(config) { /* modify config */ return config; }"
        },
        "enums": {
            "downloadMirror": { "0": "mirrorFirst", "1": "directFirst" },
            "geoipDataSource": { "0": "Hackl0us GeoIP2-CN", "1": "MetaCubeX Full", "2": "MetaCubeX Lite", "3": "Loyalsoldier CN" },
            "geositeDataSource": { "0": "v2fly Official dlc.dat", "1": "MetaCubeX Full", "2": "MetaCubeX Lite", "3": "Loyalsoldier" }
        }
    })
}
