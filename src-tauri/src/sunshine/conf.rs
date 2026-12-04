use crate::error::{AppError, AppResult};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// 校验 sunshine.conf 的键名（仅允许字母/数字/下划线/短横线）
pub fn validate_conf_key(key: &str) -> AppResult<()> {
    if key.is_empty()
        || key.len() > 64
        || !key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(AppError::InvalidInput(format!(
            "非法的 sunshine.conf 配置键名: {key:?}"
        )));
    }
    Ok(())
}

/// 校验 sunshine.conf 的键值（严禁换行、回车、控制字符、行内注释 `#` 及未闭合多行列表 `[` 注入）
pub fn validate_conf_value(val: &str) -> AppResult<()> {
    if val.len() > 512 {
        return Err(AppError::InvalidInput(
            "sunshine.conf 配置值长度超出 512 字符上限".to_string(),
        ));
    }
    if val
        .chars()
        .any(|c| c == '\n' || c == '\r' || c == '\0' || c.is_control() || c == '#' || c == '[' || c == ']')
    {
        return Err(AppError::InvalidInput(
            "sunshine.conf 配置值包含非法换行、注释符、括号或控制字符，已拒绝写入".to_string(),
        ));
    }
    Ok(())
}

/// 解析 sunshine.conf 为 key -> value 映射（忽略空行与 `#` 注释）
pub fn parse_sunshine_conf(content: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    map
}

/// 保留原文件注释和未知配置项，安全校验所有更新键值后合并输出
pub fn merge_sunshine_conf(
    existing: &str,
    updates: &BTreeMap<String, String>,
) -> AppResult<String> {
    for (k, v) in updates {
        validate_conf_key(k)?;
        validate_conf_value(v)?;
    }

    let mut seen = std::collections::HashSet::new();
    let mut out_lines: Vec<String> = Vec::new();

    for line in existing.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() && !trimmed.starts_with('#') {
            if let Some((k, _)) = trimmed.split_once('=') {
                let key = k.trim();
                if let Some(new_val) = updates.get(key) {
                    out_lines.push(format!("{key} = {new_val}"));
                    seen.insert(key.to_string());
                    continue;
                }
            }
        }
        out_lines.push(line.to_string());
    }

    for (k, v) in updates {
        if !seen.contains(k) {
            out_lines.push(format!("{k} = {v}"));
        }
    }

    let mut result = out_lines.join("\n");
    if !result.ends_with('\n') {
        result.push('\n');
    }
    Ok(result)
}

pub fn read_sunshine_conf(conf_path: &Path) -> AppResult<BTreeMap<String, String>> {
    if !conf_path.exists() {
        return Ok(BTreeMap::new());
    }
    let content = fs::read_to_string(conf_path)?;
    Ok(parse_sunshine_conf(&content))
}

pub fn write_sunshine_conf_direct(
    conf_path: &Path,
    updates: &BTreeMap<String, String>,
) -> AppResult<()> {
    let existing = if conf_path.exists() {
        fs::read_to_string(conf_path)?
    } else {
        "# Managed by RhineLink\n".to_string()
    };
    let merged = merge_sunshine_conf(&existing, updates)?;
    if let Some(parent) = conf_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(conf_path, merged)?;
    Ok(())
}

/// 生成符合本机硬件与安全约束的推荐 Sunshine 配置
pub fn build_recommended_conf(
    adapter_name: &str,
    output_name: &str,
) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    map.insert("origin_web_ui_allowed".to_string(), "pc".to_string());
    map.insert("upnp".to_string(), "disabled".to_string());
    map.insert("min_log_level".to_string(), "info".to_string());
    map.insert("hevc_mode".to_string(), "0".to_string());

    let lower = adapter_name.to_lowercase();
    if lower.contains("nvidia") || lower.contains("geforce") || lower.contains("rtx") {
        map.insert("encoder".to_string(), "nvenc".to_string());
        map.insert("nvenc_preset".to_string(), "1".to_string());
        map.insert("av1_mode".to_string(), "0".to_string());
    } else if lower.contains("amd") || lower.contains("radeon") {
        map.insert("encoder".to_string(), "amdvce".to_string());
    } else if lower.contains("intel") {
        map.insert("encoder".to_string(), "quicksync".to_string());
    }

    if !adapter_name.trim().is_empty() {
        map.insert("adapter_name".to_string(), adapter_name.trim().to_string());
    }
    // 始终显式写入 output_name（空字符串表示清空历史绑定并恢复自动主显示器）
    map.insert("output_name".to_string(), output_name.trim().to_string());
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_preserves_comments_and_updates_keys() {
        let orig = "# Sunshine config\nencoder = software\nfoo = bar\n";
        let mut updates = BTreeMap::new();
        updates.insert("encoder".to_string(), "nvenc".to_string());
        updates.insert(
            "adapter_name".to_string(),
            "NVIDIA GeForce RTX 3070".to_string(),
        );

        let merged = merge_sunshine_conf(orig, &updates).unwrap();
        assert!(merged.contains("# Sunshine config"));
        assert!(merged.contains("encoder = nvenc"));
        assert!(merged.contains("foo = bar"));
        assert!(merged.contains("adapter_name = NVIDIA GeForce RTX 3070"));
        assert!(!merged.contains("encoder = software"));
    }

    #[test]
    fn merge_blocks_newline_and_control_char_injection() {
        let mut updates = BTreeMap::new();
        updates.insert(
            "output_name".to_string(),
            "\\\\.\\DISPLAY1\norigin_web_ui_allowed = wan\nupnp = enabled".to_string(),
        );
        assert!(merge_sunshine_conf("encoder = nvenc\n", &updates).is_err());

        let mut cr_updates = BTreeMap::new();
        cr_updates.insert("output_name".to_string(), "DISPLAY1\rfoo=bar".to_string());
        assert!(merge_sunshine_conf("", &cr_updates).is_err());

        let mut bad_key = BTreeMap::new();
        bad_key.insert("bad key=1".to_string(), "val".to_string());
        assert!(merge_sunshine_conf("", &bad_key).is_err());

        // 拒绝 `#` 行内注释和未闭合 `[` 多行吞噬注入
        assert!(validate_conf_value("foo # comment").is_err());
        assert!(validate_conf_value("[unclosed").is_err());
    }
}
