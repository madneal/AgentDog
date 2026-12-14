use regex::Regex;
use serde::Deserialize;

use crate::event::{AgentEvent, RiskLevel, RuleHit};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleAction {
    AuditOnly,
    PromptUser,
    AutoBlock,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RuleConfig {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub risk_level: RiskLevel,
    pub action: RuleAction,
    pub target_kinds: Vec<String>,
    pub pattern: String,
}

#[derive(Debug, Deserialize)]
struct RulesFile {
    rules: Vec<RuleConfig>,
}

struct CompiledRule {
    config: RuleConfig,
    regex: Regex,
}

#[derive(Debug, Clone)]
pub struct PolicyMatch {
    pub risk_level: RiskLevel,
    pub action: RuleAction,
    pub hit: RuleHit,
}

pub struct PolicyEngine {
    rules: Vec<CompiledRule>,
}

impl PolicyEngine {
    pub fn from_yaml(yaml_str: &str) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let parsed: RulesFile = serde_yaml::from_str(yaml_str)?;
        let mut rules = Vec::new();
        for cfg in parsed.rules {
            if !cfg.enabled {
                continue;
            }
            let regex = Regex::new(&cfg.pattern)?;
            rules.push(CompiledRule { config: cfg, regex });
        }
        Ok(Self { rules })
    }

    /// 返回命中的最高风险规则
    pub fn evaluate(&self, event: &AgentEvent) -> Option<PolicyMatch> {
        let kind = event.payload.kind_str();
        let candidate_text = event.payload.to_search_text();
        let mut best: Option<PolicyMatch> = None;

        for rule in &self.rules {
            if !rule.config.target_kinds.iter().any(|k| k == kind) {
                continue;
            }
            if let Some(m) = rule.regex.find(&candidate_text) {
                let candidate = PolicyMatch {
                    risk_level: rule.config.risk_level,
                    action: rule.config.action,
                    hit: RuleHit {
                        rule_id: rule.config.id.clone(),
                        rule_name: rule.config.name.clone(),
                        matched_snippet: Some(m.as_str().to_string()),
                    },
                };
                if best.as_ref().map_or(true, |b| candidate.risk_level > b.risk_level) {
                    best = Some(candidate);
                }
            }
        }
        best
    }
}
