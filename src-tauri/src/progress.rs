use serde::Serialize;
use std::{error::Error as _, sync::Arc};
use tauri::ipc::Channel;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub completed: usize,
    pub total: usize,
    pub label: String,
}

pub type ProgressSink = Arc<dyn Fn(Progress) + Send + Sync>;

pub fn channel_sink(channel: Channel<Progress>) -> ProgressSink {
    Arc::new(move |progress| {
        let _ = channel.send(progress);
    })
}

#[cfg(test)]
pub fn noop_sink() -> ProgressSink {
    Arc::new(|_| {})
}

pub fn emit(sink: &ProgressSink, completed: usize, total: usize, label: impl Into<String>) {
    sink(Progress {
        completed,
        total,
        label: label.into(),
    });
}

fn sanitize_cause(raw: &str) -> String {
    let trimmed = raw.trim();
    let without_url = trimmed.split("https://").next().unwrap_or(trimmed);
    let compact: String = without_url.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = compact.trim_end_matches(':').trim();
    let max_chars = 90;
    if clean.chars().count() > max_chars {
        let truncated: String = clean.chars().take(max_chars).collect();
        format!("{truncated}…")
    } else {
        clean.to_owned()
    }
}

fn deepest_cause(error: &reqwest::Error) -> String {
    let mut chain = Vec::new();
    let mut current: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(err) = current {
        chain.push(err.to_string());
        current = err.source();
    }
    chain
        .into_iter()
        .rev()
        .find(|item| !item.trim().is_empty())
        .unwrap_or_default()
}

fn classify_transport_error(error: &reqwest::Error) -> String {
    let mut combined = error.to_string();
    let mut current = error.source();
    while let Some(err) = current {
        combined.push(' ');
        combined.push_str(&err.to_string());
        current = err.source();
    }
    let lower = combined.to_ascii_lowercase();
    if lower.contains("dns")
        || lower.contains("resolve")
        || lower.contains("failed to lookup")
        || lower.contains("no such host")
        || lower.contains("name or service not known")
    {
        return "DNS 解析失败".into();
    }
    if lower.contains("refused") {
        return "目标拒绝连接".into();
    }
    if lower.contains("proxy") {
        return "代理连接异常".into();
    }
    if lower.contains("tls")
        || lower.contains("ssl")
        || lower.contains("certificate")
        || lower.contains("handshake")
    {
        return "TLS/证书握手失败".into();
    }
    if lower.contains("reset")
        || lower.contains("eof")
        || lower.contains("aborted")
        || lower.contains("broken pipe")
    {
        return "连接被重置或中断".into();
    }
    let cause = sanitize_cause(&deepest_cause(error));
    if cause.is_empty() {
        "网络连接异常".into()
    } else {
        cause
    }
}

pub fn describe_reqwest_error(source: &str, timeout_secs: u64, error: &reqwest::Error) -> String {
    if error.is_timeout() {
        return format!("连接 {source} 超时（{timeout_secs}s），请检查网络或代理设置。");
    }
    let reason = classify_transport_error(error);
    format!("无法连接 {source}（{reason}）。")
}

pub fn describe_read_error(source: &str, error: &reqwest::Error) -> String {
    if error.is_timeout() {
        return format!("读取 {source} 响应超时。");
    }
    let reason = classify_transport_error(error);
    format!("读取 {source} 响应中断（{reason}）。")
}

pub fn describe_http_status(source: &str, status: reqwest::StatusCode) -> String {
    let code = status.as_u16();
    let reason = status.canonical_reason().unwrap_or("");
    if reason.is_empty() {
        format!("{source} 返回 HTTP {code}。")
    } else {
        format!("{source} 返回 HTTP {code} {reason}。")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_cause_truncates_and_strips_urls() {
        let input = "  connect tcp error https://secret.example.com/path?auth=xyz  ";
        assert_eq!(sanitize_cause(input), "connect tcp error");

        let long = "a".repeat(120);
        let sanitized = sanitize_cause(&long);
        assert_eq!(sanitized.chars().count(), 91);
        assert!(sanitized.ends_with('…'));
    }
}
