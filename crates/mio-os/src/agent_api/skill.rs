use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{SkillTargetStatus, active_brand};

pub(super) fn random_hex(bytes_len: usize) -> String {
    let mut raw = vec![0u8; bytes_len];
    if getrandom::fill(&mut raw).is_err() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(1);
        let mut x = now as u64 ^ 0x9e37_79b9_7f4a_7c15;
        for b in &mut raw {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *b = (x & 0xff) as u8;
        }
    }
    let mut out = String::with_capacity(bytes_len * 2);
    for b in raw {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub(super) fn candidate_ports_from_override(env_val: Option<&str>) -> Vec<u16> {
    let brand = active_brand();
    if let Some(raw) = env_val {
        if let Ok(port) = raw.trim().parse::<u16>() {
            if port >= 1024 {
                return vec![port];
            }
        }
    }
    (brand.port_start..=brand.port_end).collect()
}

pub(super) fn candidate_ports() -> Vec<u16> {
    let env_val = std::env::var(active_brand().env_port_var).ok();
    candidate_ports_from_override(env_val.as_deref())
}

pub(super) fn active_port_range_label() -> String {
    let brand = active_brand();
    let ports = candidate_ports();
    if ports.len() == 1 {
        format!("固定端口 {}（{}）", ports[0], brand.env_port_var)
    } else {
        format!("{}–{}", brand.port_start, brand.port_end)
    }
}

pub(super) fn home_dir_path() -> Option<PathBuf> {
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        if !home.trim().is_empty() {
            return Some(PathBuf::from(home));
        }
    }
    None
}

pub(super) struct SkillTargetSpec {
    pub(super) id: &'static str,
    pub(super) label: &'static str,
    pub(super) recommended: bool,
    detect_rel: &'static [&'static str],
    parent_rel: &'static [&'static str],
    display_prefix: &'static str,
}

fn skill_target_specs() -> &'static [SkillTargetSpec] {
    &[
        SkillTargetSpec {
            id: "agents",
            label: "Universal Agents (~/.agents)",
            recommended: true,
            detect_rel: &[".agents"],
            parent_rel: &[".agents", "skills"],
            display_prefix: "~/.agents/skills",
        },
        SkillTargetSpec {
            id: "claude",
            label: "Claude Code",
            recommended: false,
            detect_rel: &[".claude"],
            parent_rel: &[".claude", "skills"],
            display_prefix: "~/.claude/skills",
        },
        SkillTargetSpec {
            id: "codex",
            label: "OpenAI Codex",
            recommended: false,
            detect_rel: &[".codex"],
            parent_rel: &[".codex", "skills"],
            display_prefix: "~/.codex/skills",
        },
        SkillTargetSpec {
            id: "cursor",
            label: "Cursor",
            recommended: false,
            detect_rel: &[".cursor"],
            parent_rel: &[".cursor", "skills"],
            display_prefix: "~/.cursor/skills",
        },
        SkillTargetSpec {
            id: "windsurf",
            label: "Windsurf",
            recommended: false,
            detect_rel: &[".codeium", "windsurf"],
            parent_rel: &[".codeium", "windsurf", "skills"],
            display_prefix: "~/.codeium/windsurf/skills",
        },
        SkillTargetSpec {
            id: "gemini",
            label: "Gemini CLI / Antigravity",
            recommended: false,
            detect_rel: &[".gemini"],
            parent_rel: &[".gemini", "skills"],
            display_prefix: "~/.gemini/skills",
        },
    ]
}

fn join_rel(base: &Path, parts: &[&str]) -> PathBuf {
    let mut p = base.to_path_buf();
    for seg in parts {
        p.push(seg);
    }
    p
}

pub(super) fn inspect_all_skill_targets(home_override: Option<&Path>) -> Vec<SkillTargetStatus> {
    let skill_name = active_brand().skill_name;
    let base = home_override
        .map(Path::to_path_buf)
        .or_else(home_dir_path);

    skill_target_specs()
        .iter()
        .map(|spec| {
            let root = base.as_deref().unwrap_or_else(|| Path::new("."));
            let detect_dir = join_rel(root, spec.detect_rel);
            let dir = join_rel(root, spec.parent_rel).join(skill_name);
            let detected = detect_dir.exists();
            let insp = inspect_skill_at(&dir);
            SkillTargetStatus {
                id: spec.id.to_owned(),
                label: spec.label.to_owned(),
                recommended: spec.recommended,
                detected,
                installed: insp.installed,
                current: insp.current,
                managed: insp.managed,
                state: insp.state.to_owned(),
                message: insp.message,
                display_path: format!("{}/{}", spec.display_prefix, skill_name),
                dir: insp.dir.to_string_lossy().into_owned(),
                file: insp.file.to_string_lossy().into_owned(),
            }
        })
        .collect()
}

pub(super) fn resolve_target_dir_by_id(
    target_id: &str,
    home_override: Option<&Path>,
) -> Result<(&'static SkillTargetSpec, PathBuf), String> {
    let skill_name = active_brand().skill_name;
    let spec = skill_target_specs()
        .iter()
        .find(|s| s.id == target_id)
        .ok_or_else(|| format!("未知 Skill 目标: {target_id}"))?;
    let base = home_override
        .map(Path::to_path_buf)
        .or_else(home_dir_path)
        .unwrap_or_else(|| PathBuf::from("."));
    Ok((spec, join_rel(&base, spec.parent_rel).join(skill_name)))
}

pub(super) fn resolve_custom_skill_dir(base_dir: &str) -> Result<PathBuf, String> {
    let skill_name = active_brand().skill_name;
    let trimmed = base_dir.trim();
    if trimmed.is_empty() {
        return Err("自定义安装目录不能为空".to_owned());
    }
    let raw = PathBuf::from(trimmed);
    let already_named = raw
        .file_name()
        .and_then(|s| s.to_str())
        .map(|name| name.eq_ignore_ascii_case(skill_name))
        .unwrap_or(false);
    Ok(if already_named {
        raw
    } else {
        raw.join(skill_name)
    })
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct SkillInspection {
    pub(super) installed: bool,
    pub(super) current: bool,
    pub(super) managed: bool,
    pub(super) state: &'static str,
    pub(super) message: String,
    pub(super) dir: PathBuf,
    pub(super) file: PathBuf,
}

fn is_reparse_point(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return true;
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
                return (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
            }
            #[cfg(not(windows))]
            false
        }
        Err(_) => false,
    }
}

pub(super) fn check_skill_target_safe(dir: &Path) -> Result<(), String> {
    let marker_file = active_brand().skill_marker_file;
    if dir.exists() && is_reparse_point(dir) {
        return Err("Skill 目录是符号链接或重解析点，出于安全未修改。".to_owned());
    }
    for name in ["SKILL.md", marker_file] {
        let p = dir.join(name);
        if p.exists() && is_reparse_point(&p) {
            return Err("Skill 文件是符号链接或重解析点，出于安全未修改。".to_owned());
        }
    }
    Ok(())
}

pub(super) fn inspect_skill_at(dir: &Path) -> SkillInspection {
    let brand = active_brand();
    let file = dir.join("SKILL.md");
    let marker = dir.join(brand.skill_marker_file);
    let expected_content = render_skill_markdown();

    let installed = file.exists();
    let current = installed
        && fs::read_to_string(&file)
            .map(|c| c == expected_content)
            .unwrap_or(false);
    let managed = marker.exists()
        && fs::read_to_string(&marker)
            .map(|m| m.trim() == brand.skill_marker)
            .unwrap_or(false);

    let (state, message) = if !installed {
        ("not_installed", "Skill 尚未安装".to_owned())
    } else if current {
        ("current", "Skill 已安装，版本与当前程序一致".to_owned())
    } else if managed {
        ("outdated", "Skill 已安装，可更新至当前版本".to_owned())
    } else {
        (
            "unmanaged",
            format!("检测到同名 Skill 但并非由 {} 管理（未覆盖）", brand.display_name),
        )
    };

    SkillInspection {
        installed,
        current,
        managed,
        state,
        message,
        dir: dir.to_path_buf(),
        file,
    }
}

pub(super) fn atomic_write_file(dest: &Path, content: &str) -> Result<(), String> {
    let suffix = random_hex(6);
    let file_name = dest
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("skill");
    let tmp = dest.with_file_name(format!(".{file_name}.{suffix}.tmp"));
    fs::write(&tmp, content).map_err(|e| format!("写入临时文件失败: {e}"))?;
    if let Err(e) = fs::rename(&tmp, dest) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("写入 {} 失败: {e}", dest.display()));
    }
    Ok(())
}

pub(super) fn install_skill_at(dir: &Path) -> Result<SkillInspection, String> {
    let brand = active_brand();
    check_skill_target_safe(dir)?;
    let state = inspect_skill_at(dir);
    if state.installed && !state.managed && !state.current {
        return Err(format!(
            "同名 Skill 已存在且内容不同、未由 {} 管理；请先备份或移走该目录。",
            brand.display_name
        ));
    }
    fs::create_dir_all(dir).map_err(|e| format!("创建 Skill 目录失败: {e}"))?;
    let content = render_skill_markdown();
    atomic_write_file(&dir.join("SKILL.md"), &content)?;
    atomic_write_file(&dir.join(brand.skill_marker_file), brand.skill_marker)?;
    Ok(inspect_skill_at(dir))
}

pub(super) fn uninstall_skill_at(dir: &Path) -> Result<SkillInspection, String> {
    let brand = active_brand();
    check_skill_target_safe(dir)?;
    let state = inspect_skill_at(dir);
    if state.installed && !state.managed && !state.current {
        return Err(format!(
            "同名 Skill 未由 {} 管理，已拒绝删除。",
            brand.display_name
        ));
    }
    let file = dir.join("SKILL.md");
    if file.exists() {
        fs::remove_file(&file).map_err(|e| format!("移除 SKILL.md 失败: {e}"))?;
    }
    let marker = dir.join(brand.skill_marker_file);
    if marker.exists() {
        fs::remove_file(&marker).map_err(|e| format!("移除 Skill 标记文件失败: {e}"))?;
    }
    if dir.exists() {
        let is_empty = fs::read_dir(dir)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false);
        if is_empty {
            let _ = fs::remove_dir(dir);
        }
    }
    Ok(inspect_skill_at(dir))
}

pub fn render_skill_markdown() -> String {
    let brand = active_brand();
    let format_desc = if brand.config_format == "singbox" {
        "sing-box JSON"
    } else {
        "Clash YAML"
    };
    let kernels = brand.kernel_types.join(" / ");

    format!(
        r#"---
name: {service}
description: 通过 {display} 本地 HTTP API 发现并操作代理客户端（配置 Profile 与订阅导入转换、自定义规则与规则模板、DNS 覆写、YAML/JSON/JS 覆写脚本、策略组选节点与测速、连接与日志诊断、内核与系统设置）。能力目录与参数规范由 API 动态发现，不在本 skill 中硬编码全量参数清单。
---

# {display} AI API

先确认 {display} 的本地 AI HTTP API 已在“设置 → AI”开启。默认在本机回环地址 `127.0.0.1` 的 `{port_start}–{port_end}` 端口范围内自动挑选可用端口（设置页显示实际端口），也可用环境变量 `{env_var}` 指定固定端口。**不要硬编码端口，必须先探测 `/api/ai/health`。**

## 能力范围概览

- **服务控制、模式与界面导航**：启停/重启/热重载内核、切换出站模式（规则/全局/直连）、开关系统代理与 TUN、探测连通性、切换界面标签与隐私模式。
- **配置（Profile）与订阅管理**：查询、读取完整配置（{format_desc}）、新建/编辑/校验/预览最终生效配置、导入订阅 URL 或代理分享链接（自动转换）、同步远端订阅、切换/复制/删除配置。
- **自定义规则与规则模板**：新增/开关/删除自定义规则（域名、关键词、IP、进程、规则集，前置/后置），管理自定义规则模板。
- **DNS 与覆写脚本（Overrides）**：查看和修改 DNS 覆写（防泄漏/自定义上游等），增删改/排序/开关/同步 YAML/JSON/JS 覆写脚本，重置覆写。
- **策略组与连接/日志诊断**：列出策略组与节点延迟、切换选中节点、触发测速、检索/关闭活跃连接、查询与清空运行日志。
- **内核与系统设置**：查询与修改偏好设置（端口、镜像、GeoIP/GeoSite 数据源、外观/语言/开机自启等）、切换内核（{kernels}）、更新 Geo 数据、清理内核缓存。

以上是能力范围概览，完整能力清单、参数 schema 与 DSL 参考均以 API 实时返回为准；调用前必须通过发现接口确认参数，不得猜测未提供的字段或接口。

## 服务发现（先确定地址与实例，再调用）

1. 若用户或设置页已给出当前地址，先校验该地址；若设置了 `{env_var}`，优先请求该端口。否则探测 `http://127.0.0.1:{port_start}/api/ai/health` 到 `http://127.0.0.1:{port_end}/api/ai/health`。每次请求超时不超过 1 秒。
2. 仅接受 HTTP 200 且响应满足 `ok == true`、`data.service == "{service}"`、`data.api_version == "1"` 并包含非空 `data.instance_id` 的端口；连接被拒绝、非 JSON 或其他程序占用直接跳过。
3. 整个范围扫描后仍无可用实例时，请提示用户在 {display}「设置 → AI」中开启本地 AI HTTP API。后续执行均须锁定同一个 `instance_id` 并复用该地址；若连接中断需重新发现，不盲目重放写操作。

## 固定调用流程

1. `GET /api/ai/health`：确认服务健康与 `instance_id`。
2. `GET /api/ai/scope`：读取当前界面、服务状态、内核信息、选中配置、策略组、规则与覆写摘要。
3. `GET /api/ai/capabilities/recommend?intent=<关键词>`（或 `GET /api/ai/capabilities`）：按意图发现候选能力名称。
4. `GET /api/ai/capabilities/{{name}}`：读取参数 schema 与示例；涉及规则/DNS/覆写脚本时查阅返回的 `dsl_reference` 或 `GET /api/ai/dsl`。
5. `POST /api/ai/invoke?mode=dryRun`：对写操作先做参数与前置条件预检（查看 `would_change`、`warnings` 与 `dangerous`）。
6. `POST /api/ai/invoke`：预检通过后再正式执行（传入同一个 `instance_id`）。所有操作都直接走应用 store 与内核控制链路，界面、本地文件与运行态实时同步。

## 请求与响应格式

```json
POST /api/ai/invoke
Content-Type: application/json

{{
  "instance_id": "从 /api/ai/health 获取的实例 ID",
  "capability": "从 API 发现的能力名",
  "arguments": {{}}
}}
```

所有响应统一包裹在 `{{ "ok": true|false, "request_id": "req_...", "data": ..., "error": {{ "code", "message", "details" }} | null }}` 中。

## 安全边界

- 修改或覆盖用户已有配置/规则前，先调用 `scope` 或对应列表能力核对现状。
- 当 `dryRun` 或能力目录标明 `dangerous: true`（如删除配置/覆写/规则模板、重置覆写、停止服务、关闭全部连接、清理内核缓存）时，执行前先向用户确认意图与目标。
- 管理员提权与辅助服务安装不会通过 API 静默完成；若开启 TUN 需要提权，请提示用户在界面确认。
- 若修改了影响运行态的配置/规则/DNS/偏好且服务正在运行，应用会自动按需热重载或重启内核，调用结束后可再次查询 `scope` 或 `get_status` 验证。
"#,
        service = brand.service,
        display = brand.display_name,
        port_start = brand.port_start,
        port_end = brand.port_end,
        env_var = brand.env_port_var,
        format_desc = format_desc,
        kernels = kernels,
    )
}
