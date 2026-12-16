use std::borrow::Cow;
use std::sync::OnceLock;

use aho_corasick::AhoCorasick;
use regex::{Captures, Regex};

use crate::event::{AgentEvent, EventPayload};

#[derive(Debug, Clone)]
pub struct RedactorConfig {
    pub redact_home_paths: bool,
    pub home_dir: Option<String>,
}

impl Default for RedactorConfig {
    fn default() -> Self {
        let home_dir = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .ok();
        Self {
            redact_home_paths: true,
            home_dir,
        }
    }
}

struct CompiledRules {
    prefilter: AhoCorasick,
    pem_private_key: Regex,
    jwt: Regex,
    provider_keys: Vec<(&'static str, Regex)>,
    bearer_token: Regex,
    generic_kv_secret: Regex,
    unix_home: Regex,
    win_home: Regex,
}

static RULES: OnceLock<CompiledRules> = OnceLock::new();

fn rules() -> &'static CompiledRules {
    RULES.get_or_init(|| {
        let prefilter = AhoCorasick::builder()
            .ascii_case_insensitive(true)
            .build([
                "PRIVATE KEY",
                "eyJ",
                "sk-",
                "sk_",
                "ghp_",
                "gho_",
                "ghu_",
                "ghs_",
                "github_pat_",
                "AKIA",
                "ASIA",
                "AIza",
                "xox",
                "Bearer ",
                "api_key",
                "apikey",
                "secret",
                "token",
                "password",
                "passwd",
            ])
            .expect("valid aho-corasick patterns");

        CompiledRules {
            prefilter,
            pem_private_key: Regex::new(
                r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?-----END [A-Z0-9 ]*PRIVATE KEY-----",
            )
            .unwrap(),
            jwt: Regex::new(r"\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b")
                .unwrap(),
            provider_keys: vec![
                ("ANTHROPIC_KEY", Regex::new(r"\bsk-ant-[A-Za-z0-9_-]{20,}\b").unwrap()),
                ("API_KEY", Regex::new(r"\bsk-(?:proj-|live-|test-)?[A-Za-z0-9_-]{20,}\b").unwrap()),
                ("STRIPE_KEY", Regex::new(r"\bsk_(?:live|test)_[A-Za-z0-9]{16,}\b").unwrap()),
                (
                    "GITHUB_TOKEN",
                    Regex::new(r"\b(?:gh[pous]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{22,})\b")
                        .unwrap(),
                ),
                ("AWS_ACCESS_KEY", Regex::new(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b").unwrap()),
                ("GOOGLE_API_KEY", Regex::new(r"\bAIza[0-9A-Za-z\-_]{35}\b").unwrap()),
                ("SLACK_TOKEN", Regex::new(r"\bxox[baprs]-[0-9A-Za-z-]{10,}\b").unwrap()),
            ],
            bearer_token: Regex::new(r"(?i)\b(Bearer\s+)([A-Za-z0-9._~+/=-]{16,})").unwrap(),
            generic_kv_secret: Regex::new(
                r#"(?i)\b([A-Z0-9_]*(?:api_?key|secret|token|password|passwd)[A-Z0-9_]*)(["']?\s*[:=]\s*["']?)([^\s"',;}{]{8,})(["']?)"#,
            )
            .unwrap(),
            unix_home: Regex::new(r#"(?:/Users/|/home/)[^/\s:;,"']+"#).unwrap(),
            win_home: Regex::new(r#"(?i)[A-Z]:\\Users\\[^\\\s:;,"']+"#).unwrap(),
        }
    })
}

#[derive(Debug, Clone)]
pub struct Redactor {
    config: RedactorConfig,
}

impl Default for Redactor {
    fn default() -> Self {
        Self::new(RedactorConfig::default())
    }
}

impl Redactor {
    pub fn new(config: RedactorConfig) -> Self {
        Self { config }
    }

    pub fn redact<'a>(&self, input: &'a str) -> Cow<'a, str> {
        if input.is_empty() {
            return Cow::Borrowed(input);
        }

        let r = rules();
        let mut out = Cow::Borrowed(input);

        if r.prefilter.is_match(out.as_ref()) {
            if let Cow::Owned(s) = r.pem_private_key.replace_all(&out, "[REDACTED:PRIVATE_KEY]") {
                out = Cow::Owned(s);
            }
            if let Cow::Owned(s) = r.jwt.replace_all(&out, "[REDACTED:JWT]") {
                out = Cow::Owned(s);
            }
            for (label, regex) in &r.provider_keys {
                let replacement = format!("[REDACTED:{label}]");
                if let Cow::Owned(s) = regex.replace_all(&out, replacement.as_str()) {
                    out = Cow::Owned(s);
                }
            }
            if let Cow::Owned(s) = r.bearer_token.replace_all(&out, "${1}[REDACTED:BEARER]") {
                out = Cow::Owned(s);
            }
            if let Cow::Owned(s) = r.generic_kv_secret.replace_all(&out, |caps: &Captures| {
                let val = &caps[3];
                if val.starts_with("[REDACTED:") {
                    caps[0].to_string()
                } else {
                    format!("{}{}[REDACTED:SECRET]{}", &caps[1], &caps[2], &caps[4])
                }
            }) {
                out = Cow::Owned(s);
            }
        }

        if self.config.redact_home_paths {
            out = self.redact_paths(out);
        }

        out
    }

    fn redact_paths<'a>(&self, mut text: Cow<'a, str>) -> Cow<'a, str> {
        if let Some(ref home) = self.config.home_dir {
            if !home.is_empty() && text.contains(home.as_str()) {
                text = Cow::Owned(text.replace(home.as_str(), "~"));
            }
        }
        let r = rules();
        if text.contains("/Users/") || text.contains("/home/") {
            if let Cow::Owned(s) = r.unix_home.replace_all(&text, "~") {
                text = Cow::Owned(s);
            }
        }
        if text.contains(":\\Users\\") || text.contains(":\\users\\") {
            if let Cow::Owned(s) = r.win_home.replace_all(&text, "~") {
                text = Cow::Owned(s);
            }
        }
        text
    }

    pub fn redact_event(&self, event: &mut AgentEvent) {
        self.redact_string(&mut event.summary);
        if let Some(ref mut p) = event.project_path {
            self.redact_string(p);
        }
        if let Some(ref mut hit) = event.rule_hit {
            if let Some(ref mut snippet) = hit.matched_snippet {
                self.redact_string(snippet);
            }
        }

        match &mut event.payload {
            EventPayload::UserPrompt { text, attachments } => {
                self.redact_string(text);
                for att in attachments {
                    self.redact_string(att);
                }
            }
            EventPayload::ModelCall { .. } => {}
            EventPayload::ToolCall {
                input_preview,
                output_preview,
                ..
            } => {
                self.redact_opt(input_preview);
                self.redact_opt(output_preview);
            }
            EventPayload::ShellExec {
                command,
                cwd,
                stdout_preview,
                stderr_preview,
                ..
            } => {
                self.redact_string(command);
                self.redact_opt(cwd);
                self.redact_opt(stdout_preview);
                self.redact_opt(stderr_preview);
            }
            EventPayload::FileChange {
                path, diff_preview, ..
            } => {
                self.redact_string(path);
                self.redact_opt(diff_preview);
            }
            EventPayload::NetworkRequest { url_redacted, .. } => {
                self.redact_string(url_redacted);
            }
        }
    }

    fn redact_string(&self, s: &mut String) {
        if let Cow::Owned(redacted) = self.redact(s.as_str()) {
            *s = redacted;
        }
    }

    fn redact_opt(&self, opt: &mut Option<String>) {
        if let Some(s) = opt {
            self.redact_string(s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_redact_secrets_and_paths() {
        let redactor = Redactor::new(RedactorConfig {
            redact_home_paths: true,
            home_dir: Some("/Users/alice".into()),
        });

        let raw = concat!(
            "ANTHROPIC_API_KEY=sk-ant-api03-1234567890abcdefghij123456 ",
            "curl -H 'Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abc123def456ghi' ",
            "cat /Users/alice/.ssh/id_rsa"
        );

        let cleaned = redactor.redact(raw);
        assert!(cleaned.contains("ANTHROPIC_API_KEY=[REDACTED:ANTHROPIC_KEY]"));
        assert!(cleaned.contains("[REDACTED:JWT]"));
        assert!(cleaned.contains("cat ~/.ssh/id_rsa"));
        assert!(!cleaned.contains("sk-ant-api03"));
        assert!(!cleaned.contains("alice"));
    }

    #[test]
    fn test_redact_pem_block() {
        let redactor = Redactor::default();
        let pem = "key:
-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjE=
-----END OPENSSH PRIVATE KEY-----
done";
        let cleaned = redactor.redact(pem);
        assert_eq!(cleaned, "key:
[REDACTED:PRIVATE_KEY]
done");
    }
}
