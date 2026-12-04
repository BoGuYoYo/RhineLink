use crate::error::AppResult;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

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

/// 保留原文件注释和未知配置项，仅更新/追加指定键
pub fn merge_sunshine_conf(existing: &str, updates: &BTreeMap<String, String>) -> String {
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
    result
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
    let merged = merge_sunshine_conf(&existing, updates);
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
        // RTX 30 系列无 AV1 编码，av1_mode=0 让 Sunshine 自动按硬件能力协商
        map.insert("av1_mode".to_string(), "0".to_string());
    } else if lower.contains("amd") || lower.contains("radeon") {
        map.insert("encoder".to_string(), "amdvce".to_string());
    } else if lower.contains("intel") {
        map.insert("encoder".to_string(), "quicksync".to_string());
    }

    if !adapter_name.trim().is_empty() {
        map.insert("adapter_name".to_string(), adapter_name.trim().to_string());
    }
    if !output_name.trim().is_empty() {
        map.insert("output_name".to_string(), output_name.trim().to_string());
    }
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
        updates.insert("adapter_name".to_string(), "NVIDIA GeForce RTX 3070".to_string());

        let merged = merge_sunshine_conf(orig, &updates);
        assert!(merged.contains("# Sunshine config"));
        assert!(merged.contains("encoder = nvenc"));
        assert!(merged.contains("foo = bar"));
        assert!(merged.contains("adapter_name = NVIDIA GeForce RTX 3070"));
        assert!(!merged.contains("encoder = software"));
    }
}
