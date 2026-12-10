//! Parsers for known AI configuration files (LiteLLM, CrewAI, LangGraph, promptfoo, Continue,
//! Aider, AutoGen, Claude Code, Codex, Goose). Only documented keys are read, so a secret
//! (`api_key`, tokens, headers, env values) is never seen, let alone stored. Environment
//! variable references (`os.environ/X`, `${X}`) yield the NAME only.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize as _;
use serde_json::Value;

use crate::lock::Mcp;
use crate::scan::{join_command, mcp_entry, parse_jsonc};

/// A model id found in a config key.
pub(crate) struct ModelRef {
    /// The id as written; run through the model rules.
    pub raw: String,
    /// Provider the format states, used only when the rules do not know the id.
    pub provider: Option<String>,
    /// Id to record when the rules do not know it (the routing prefix removed).
    pub id: String,
}

/// What one config file says.
#[derive(Default)]
pub(crate) struct Facts {
    pub models: Vec<ModelRef>,
    /// (kind, name, value); endpoint values are sanitized by the scanner.
    pub settings: Vec<(&'static str, &'static str, String)>,
    pub env: BTreeSet<String>,
    pub mcp: Vec<Mcp>,
}

static ENV_REF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"os\.environ/([A-Za-z_][A-Za-z0-9_]*)|\$\{([A-Za-z_][A-Za-z0-9_]*)[^}]*\}")
        .expect("valid regex")
});

/// `os.environ/X` or `${X}` as the whole value: the variable name.
pub(crate) fn env_ref(s: &str) -> Option<&str> {
    let c = ENV_REF.captures(s)?;
    (c.get(0)?.as_str() == s.trim())
        .then(|| c.get(1).or_else(|| c.get(2)).map(|m| m.as_str()))
        .flatten()
}

fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Names of every `os.environ/X` and `${X}` reference anywhere in the document.
fn refs(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::String(s) => {
            for c in ENV_REF.captures_iter(s) {
                if let Some(m) = c.get(1).or_else(|| c.get(2)) {
                    out.insert(m.as_str().to_owned());
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| refs(x, out)),
        Value::Object(o) => o.values().for_each(|x| refs(x, out)),
        _ => {}
    }
}

fn at(rel: &str, suffix: &str) -> bool {
    rel == suffix || rel.ends_with(&format!("/{suffix}"))
}

/// File names worth reading to find out whether they are a LiteLLM config.
#[must_use]
pub(crate) fn litellm_candidate(name: &str) -> bool {
    matches!(name, "config.yaml" | "config.yml")
        || (name.starts_with("litellm") && (name.ends_with(".yaml") || name.ends_with(".yml")))
}

fn load(rel: &str, text: &str) -> Option<Value> {
    let doc = if rel.ends_with(".yaml") || rel.ends_with(".yml") {
        // First document only: templates often end with a stray `---`.
        serde_yaml_ng::Deserializer::from_str(text)
            .next()
            .and_then(|d| Value::deserialize(d).ok())
    } else if rel.ends_with(".toml") {
        toml::from_str(text).ok()
    } else {
        parse_jsonc(text)
    };
    if doc.is_none() {
        eprintln!("warning: skipped AI config {rel}: not valid");
    }
    doc
}

/// Facts of `rel` when it is a known AI config file, else `None`.
pub(crate) fn parse(rel: &str, text: &str) -> Option<Facts> {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let mut sniff = false;
    let kind: fn(&Value, &str, &mut Facts) = if name == "langgraph.json" {
        langgraph
    } else if name == "agents.yaml" && at(rel, "config/agents.yaml") {
        crewai
    } else if name == "promptfooconfig.yaml" || name == "promptfooconfig.yml" {
        promptfoo
    } else if at(rel, ".continue/config.yaml") || at(rel, ".continue/config.json") {
        continue_dev
    } else if name == ".aider.conf.yml" {
        aider
    } else if name == "OAI_CONFIG_LIST" || name == "OAI_CONFIG_LIST.json" {
        autogen
    } else if at(rel, ".claude/settings.json") {
        claude_code
    } else if at(rel, ".codex/config.toml") {
        codex
    } else if at(rel, "goose/config.yaml") {
        goose
    } else if litellm_candidate(name) {
        sniff = true;
        litellm
    } else {
        return None;
    };
    let doc = load(rel, text)?;
    // A generic `config.yaml` is LiteLLM only when it has the proxy's `model_list`.
    if sniff && !doc.get("model_list").is_some_and(Value::is_array) {
        return None;
    }
    let mut f = Facts::default();
    kind(&doc, rel, &mut f);
    let mut names = BTreeSet::new();
    refs(&doc, &mut names);
    f.env.extend(names);
    f.env.retain(|n| valid_name(n));
    Some(f)
}

fn str_of<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn model(f: &mut Facts, raw: &str, provider: Option<&str>, id: &str) {
    f.models.push(ModelRef {
        raw: raw.to_owned(),
        provider: provider.map(str::to_owned),
        id: id.to_owned(),
    });
}

/// `provider/model` routing prefix (LiteLLM, CrewAI).
fn slash_model(f: &mut Facts, raw: &str) {
    match raw.split_once('/') {
        Some((p, rest)) => model(f, raw, Some(p), rest),
        None => model(f, raw, None, raw),
    }
}

fn param(f: &mut Facts, name: &'static str, v: Option<&Value>) {
    if let Some(Value::Number(n)) = v {
        f.settings.push(("parameter", name, n.to_string()));
    }
}

/// A literal string setting; env references are not values.
fn text(f: &mut Facts, kind: &'static str, name: &'static str, v: Option<&str>) {
    if let Some(s) = v.filter(|s| !s.contains("os.environ/") && !s.contains("${")) {
        f.settings.push((kind, name, s.to_owned()));
    }
}

fn keys(v: Option<&Value>) -> impl Iterator<Item = String> + '_ {
    v.and_then(Value::as_object)
        .into_iter()
        .flat_map(|o| o.keys().cloned())
}

fn strings(v: Option<&Value>) -> Vec<&str> {
    v.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

/// LiteLLM proxy `config.yaml`: https://docs.litellm.ai/docs/proxy/configs
fn litellm(doc: &Value, _rel: &str, f: &mut Facts) {
    for entry in doc
        .get("model_list")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(p) = entry.get("litellm_params") else {
            continue;
        };
        if let Some(m) = str_of(p, "model") {
            slash_model(f, m);
        }
        text(f, "endpoint", "base_url", str_of(p, "api_base"));
        text(f, "api-version", "api_version", str_of(p, "api_version"));
        param(f, "temperature", p.get("temperature"));
        param(f, "max_tokens", p.get("max_tokens"));
    }
}

/// CrewAI `config/agents.yaml`, `llm:` per agent: https://docs.crewai.com/en/concepts/llms
fn crewai(doc: &Value, _rel: &str, f: &mut Facts) {
    for agent in doc.as_object().into_iter().flat_map(|o| o.values()) {
        if let Some(m) = str_of(agent, "llm") {
            slash_model(f, m);
        }
    }
}

/// LangGraph `langgraph.json`: only the inline `env` object (names). Graphs and dependencies
/// are covered by the file hash.
/// https://docs.langchain.com/langsmith/application-structure
fn langgraph(doc: &Value, _rel: &str, f: &mut Facts) {
    f.env.extend(keys(doc.get("env")));
}

/// promptfoo `providers:` ids such as `openai:gpt-4o`: https://www.promptfoo.dev/docs/configuration/guide/
fn promptfoo(doc: &Value, _rel: &str, f: &mut Facts) {
    // Ids that load code or a file, not a provider/model pair.
    const NOT_MODELS: [&str; 10] = [
        "file", "exec", "python", "golang", "http", "https", "ws", "wss", "webhook", "echo",
    ];
    let providers = match doc.get("providers") {
        Some(Value::Array(a)) => a.iter().collect(),
        Some(v @ (Value::String(_) | Value::Object(_))) => vec![v],
        _ => return,
    };
    for p in providers {
        let (id, config) = match p {
            Value::String(s) => (Some(s.as_str()), None),
            _ => (str_of(p, "id"), p.get("config")),
        };
        let Some(id) = id.map(str::trim) else {
            continue;
        };
        let Some((prov, _)) = id.split_once(':') else {
            continue;
        };
        if NOT_MODELS.contains(&prov) {
            continue;
        }
        let last = id.rsplit(':').next().unwrap_or(id);
        model(f, id, Some(prov), last);
        if let Some(c) = config {
            param(f, "temperature", c.get("temperature"));
        }
    }
}

/// Continue `config.yaml` / legacy `config.json`: https://docs.continue.dev/reference
/// and https://docs.continue.dev/reference/json-reference
fn continue_dev(doc: &Value, rel: &str, f: &mut Facts) {
    for m in doc
        .get("models")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(id) = str_of(m, "model").filter(|id| *id != "AUTODETECT") {
            model(f, id, str_of(m, "provider"), id);
        }
        text(f, "endpoint", "base_url", str_of(m, "apiBase"));
        for key in ["defaultCompletionOptions", "completionOptions"] {
            if let Some(o) = m.get(key) {
                param(f, "temperature", o.get("temperature"));
                param(f, "max_tokens", o.get("maxTokens"));
            }
        }
    }
    let servers = doc
        .get("mcpServers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|s| (s, s));
    let legacy = doc
        .pointer("/experimental/modelContextProtocolServers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|s| s.get("transport").map(|t| (s, t)));
    for (outer, s) in servers.chain(legacy) {
        let Some(cmd) = str_of(s, "command") else {
            continue;
        };
        let command = join_command(cmd, strings(s.get("args")));
        let name = str_of(outer, "name").unwrap_or(cmd);
        f.mcp.push(mcp_entry(
            rel,
            name,
            Some(command),
            None,
            None,
            keys(s.get("env")).collect(),
        ));
    }
}

/// Aider `.aider.conf.yml`: https://aider.chat/docs/config/aider_conf.html
fn aider(doc: &Value, _rel: &str, f: &mut Facts) {
    for key in ["model", "weak-model", "editor-model"] {
        if let Some(m) = str_of(doc, key) {
            model(f, m, None, m);
        }
    }
    text(f, "endpoint", "base_url", str_of(doc, "openai-api-base"));
    let set_env = match doc.get("set-env") {
        Some(Value::String(s)) => vec![s.as_str()],
        v => strings(v),
    };
    f.env.extend(
        set_env
            .iter()
            .filter_map(|e| e.split_once('='))
            .map(|(k, _)| k.trim().to_owned()),
    );
}

/// AutoGen `OAI_CONFIG_LIST`: https://microsoft.github.io/autogen/0.2/docs/topics/llm_configuration/
fn autogen(doc: &Value, _rel: &str, f: &mut Facts) {
    let items = match doc {
        Value::Array(a) => a.iter().collect(),
        v @ Value::Object(_) => vec![v],
        _ => return,
    };
    for c in items {
        if let Some(m) = str_of(c, "model") {
            model(f, m, str_of(c, "api_type"), m);
        }
        text(f, "endpoint", "base_url", str_of(c, "base_url"));
        text(f, "api-version", "api_version", str_of(c, "api_version"));
    }
}

/// Claude Code `.claude/settings.json`: `model` and the NAMES of `env`.
/// https://code.claude.com/docs/en/settings
fn claude_code(doc: &Value, _rel: &str, f: &mut Facts) {
    if let Some(m) = str_of(doc, "model") {
        model(f, m, Some("anthropic"), m);
    }
    f.env.extend(keys(doc.get("env")));
}

/// OpenAI Codex `.codex/config.toml`: https://developers.openai.com/codex/config-file/config-reference
fn codex(doc: &Value, rel: &str, f: &mut Facts) {
    let provider = str_of(doc, "model_provider").unwrap_or("openai");
    if let Some(m) = str_of(doc, "model") {
        model(f, m, Some(provider), m);
    }
    if let Some(e) = str_of(doc, "model_reasoning_effort") {
        f.settings
            .push(("parameter", "reasoning_effort", e.to_owned()));
    }
    for p in doc
        .get("model_providers")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|o| o.values())
    {
        text(f, "endpoint", "base_url", str_of(p, "base_url"));
        f.env.extend(str_of(p, "env_key").map(str::to_owned));
    }
    for (name, s) in doc
        .get("mcp_servers")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let command = str_of(s, "command").map(|c| join_command(c, strings(s.get("args"))));
        let mut env: Vec<String> = keys(s.get("env")).collect();
        env.extend(str_of(s, "bearer_token_env_var").map(str::to_owned));
        f.env
            .extend(str_of(s, "bearer_token_env_var").map(str::to_owned));
        f.mcp
            .push(mcp_entry(rel, name, command, str_of(s, "url"), None, env));
    }
}

/// Goose `config.yaml`: https://goose-docs.ai/docs/guides/config-files
fn goose(doc: &Value, rel: &str, f: &mut Facts) {
    let provider = str_of(doc, "GOOSE_PROVIDER").or_else(|| str_of(doc, "active_provider"));
    if let Some(m) = str_of(doc, "GOOSE_MODEL") {
        model(f, m, provider, m);
    }
    for (p, v) in doc
        .get("providers")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        if let Some(m) = str_of(v, "model") {
            model(f, m, Some(p), m);
        }
    }
    param(f, "temperature", doc.get("GOOSE_TEMPERATURE"));
    for (name, e) in doc
        .get("extensions")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let mut env: Vec<String> = strings(e.get("env_keys"))
            .into_iter()
            .map(str::to_owned)
            .collect();
        env.extend(keys(e.get("envs")));
        match str_of(e, "type") {
            Some("stdio") => {
                let command = str_of(e, "cmd").map(|c| join_command(c, strings(e.get("args"))));
                f.mcp.push(mcp_entry(rel, name, command, None, None, env));
            }
            Some("streamable_http") => {
                f.mcp
                    .push(mcp_entry(rel, name, None, str_of(e, "uri"), None, env));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(rel: &str, text: &str) -> Facts {
        parse(rel, text).expect("known format")
    }

    fn ids(f: &Facts) -> Vec<(String, Option<String>, String)> {
        f.models
            .iter()
            .map(|m| (m.raw.clone(), m.provider.clone(), m.id.clone()))
            .collect()
    }

    fn has_setting(f: &Facts, kind: &str, name: &str, value: &str) -> bool {
        f.settings
            .iter()
            .any(|s| *s == (kind, name, value.to_owned()))
    }

    #[test]
    fn litellm_reads_params_and_env_names_never_keys() {
        let f = facts(
            "litellm_config.yaml",
            "model_list:\n  - model_name: gpt-4-team1\n    litellm_params:\n      model: azure/chatgpt-v-2\n      api_base: https://example.openai.azure.com/\n      api_version: \"2023-05-15\"\n      api_key: sk-live-SECRET123\n      temperature: 0.2\n      max_tokens: 20\n  - model_name: x\n    litellm_params:\n      model: openai/gpt-4o\n      api_key: os.environ/OPENAI_API_KEY\ngeneral_settings:\n  master_key: os.environ/LITELLM_MASTER_KEY\n",
        );
        assert_eq!(
            ids(&f)[0],
            (
                "azure/chatgpt-v-2".into(),
                Some("azure".into()),
                "chatgpt-v-2".into()
            )
        );
        assert!(has_setting(&f, "api-version", "api_version", "2023-05-15"));
        assert!(has_setting(
            &f,
            "endpoint",
            "base_url",
            "https://example.openai.azure.com/"
        ));
        assert!(has_setting(&f, "parameter", "temperature", "0.2"));
        assert!(has_setting(&f, "parameter", "max_tokens", "20"));
        assert!(f.env.contains("OPENAI_API_KEY") && f.env.contains("LITELLM_MASTER_KEY"));
        assert!(f.settings.iter().all(|s| !s.2.contains("SECRET")));
    }

    #[test]
    fn a_generic_config_yaml_needs_model_list() {
        assert!(parse("config.yaml", "model: gpt-4o\n").is_none());
        assert!(parse("app/config.yaml", "model_list: []\n").is_some());
    }

    #[test]
    fn crewai_reads_llm_per_agent_and_tolerates_trailing_separator() {
        let f = facts(
            "src/x/config/agents.yaml",
            "---\nresearcher:\n  role: >\n    r\n  llm: anthropic/claude-sonnet-4-6\nanalyst:\n  role: a\n---\n",
        );
        assert_eq!(f.models.len(), 1);
        assert_eq!(f.models[0].provider.as_deref(), Some("anthropic"));
        assert!(parse("src/x/config/tasks.yaml", "t:\n  llm: x\n").is_none());
    }

    #[test]
    fn langgraph_keeps_env_names_only() {
        let f = facts(
            "langgraph.json",
            r#"{"dependencies":["."],"graphs":{"a":"./a.py:g"},"env":{"OPENAI_API_KEY":"sk-SECRET"}}"#,
        );
        assert_eq!(f.env.iter().collect::<Vec<_>>(), ["OPENAI_API_KEY"]);
        assert!(
            facts("langgraph.json", r#"{"env":"./.env"}"#)
                .env
                .is_empty()
        );
    }

    #[test]
    fn promptfoo_provider_ids_and_temperature() {
        let f = facts(
            "promptfooconfig.yaml",
            "providers:\n  - openai:gpt-4o\n  - id: anthropic:messages:claude-sonnet-4-5\n    config:\n      temperature: 0.9\n      apiKey: sk-SECRET\n  - file://p.yaml\n  - exec:run.sh\n",
        );
        assert_eq!(f.models.len(), 2);
        assert_eq!(f.models[1].id, "claude-sonnet-4-5");
        assert!(has_setting(&f, "parameter", "temperature", "0.9"));
        assert!(f.settings.iter().all(|s| !s.2.contains("SECRET")));
    }

    #[test]
    fn continue_models_and_mcp_in_yaml_and_json() {
        let f = facts(
            ".continue/config.yaml",
            "models:\n  - name: GPT-4\n    provider: openai\n    model: gpt-4\n    apiBase: https://u:p@proxy.example.com/v1?k=1\n    apiKey: sk-SECRET\n    defaultCompletionOptions:\n      temperature: 0.5\n      maxTokens: 2000\n    requestOptions:\n      headers:\n        Authorization: Bearer SECRETHDR\nmcpServers:\n  - name: DevServer\n    command: npm\n    args: [run, dev]\n    env:\n      PORT: \"3000\"\n",
        );
        assert!(has_setting(&f, "parameter", "max_tokens", "2000"));
        assert_eq!(f.mcp[0].name, "DevServer");
        assert_eq!(f.mcp[0].env, ["PORT"]);
        let j = facts(
            ".continue/config.json",
            r#"{"models":[{"title":"G","provider":"ollama","model":"llama3.1:8b","completionOptions":{"temperature":0.1}}],"experimental":{"modelContextProtocolServers":[{"transport":{"type":"stdio","command":"uvx","args":["mcp-server-sqlite","--db-path","/x.db"]}}]}}"#,
        );
        assert_eq!(j.models[0].provider.as_deref(), Some("ollama"));
        assert_eq!(j.mcp[0].package.as_deref(), Some("mcp-server-sqlite"));
    }

    #[test]
    fn aider_models_and_set_env_names() {
        let f = facts(
            ".aider.conf.yml",
            "model: sonnet\nweak-model: gpt-4o-mini\neditor-model: gpt-4o\nopenai-api-key: sk-SECRET\nanthropic-api-key: sk-ant-SECRET\nset-env:\n  - AZURE_API_VERSION=2024-02-01\n  - FOO_TOKEN=SECRET\n",
        );
        assert_eq!(f.models.len(), 3);
        assert!(f.env.contains("FOO_TOKEN") && f.env.contains("AZURE_API_VERSION"));
        assert_eq!(f.settings.len(), 0);
    }

    #[test]
    fn autogen_oai_config_list() {
        let f = facts(
            "OAI_CONFIG_LIST",
            r#"[{"model":"my-gpt-4-deployment","api_key":"SECRETKEY","api_type":"azure","base_url":"https://E.openai.azure.com/","api_version":"2024-02-01","tags":["gpt4"]},{"model":"llama-7B","base_url":"http://127.0.0.1:8080"}]"#,
        );
        assert_eq!(f.models[0].provider.as_deref(), Some("azure"));
        assert!(has_setting(&f, "api-version", "api_version", "2024-02-01"));
        assert!(f.settings.iter().all(|s| !s.2.contains("SECRET")));
    }

    #[test]
    fn claude_code_model_and_env_names() {
        let f = facts(
            "p/.claude/settings.json",
            r#"{"model":"claude-opus-5-5","env":{"ANTHROPIC_API_KEY":"sk-ant-SECRET"},"permissions":{"allow":[]}}"#,
        );
        assert_eq!(f.models[0].raw, "claude-opus-5-5");
        assert!(f.env.contains("ANTHROPIC_API_KEY"));
    }

    #[test]
    fn codex_model_provider_and_mcp() {
        let f = facts(
            ".codex/config.toml",
            "model = \"gpt-6.1-sol\"\nmodel_provider = \"proxy\"\nmodel_reasoning_effort = \"medium\"\n[model_providers.proxy]\nbase_url = \"https://llm.example.com/v1\"\nenv_key = \"PROXY_KEY\"\n[mcp_servers.docs]\ncommand = \"npx\"\nargs = [\"-y\", \"docs-mcp@1.2.3\"]\nenv = { TOKEN = \"SECRET\" }\n[mcp_servers.web]\nurl = \"https://mcp.example.com/mcp\"\nbearer_token_env_var = \"WEB_TOKEN\"\n",
        );
        assert_eq!(f.models[0].provider.as_deref(), Some("proxy"));
        assert!(has_setting(&f, "parameter", "reasoning_effort", "medium"));
        assert!(f.env.contains("PROXY_KEY") && f.env.contains("WEB_TOKEN"));
        let docs = f.mcp.iter().find(|m| m.name == "docs").unwrap();
        assert_eq!(
            (docs.package.as_deref(), docs.version.as_deref()),
            (Some("docs-mcp"), Some("1.2.3"))
        );
        assert_eq!(docs.env, ["TOKEN"]);
    }

    #[test]
    fn goose_model_temperature_and_extensions() {
        let f = facts(
            "home/goose/config.yaml",
            "active_provider: anthropic\nproviders:\n  anthropic:\n    model: claude-sonnet-4-5-20250929\nGOOSE_TEMPERATURE: 0.7\nextensions:\n  fs:\n    type: stdio\n    cmd: npx\n    args: [\"-y\", \"@modelcontextprotocol/server-filesystem\", \"/tmp\"]\n    envs: {API_TOKEN: SECRET}\n  remote:\n    type: streamable_http\n    uri: \"https://example.com/mcp\"\n  builtin:\n    type: builtin\n    name: developer\n",
        );
        assert_eq!(f.mcp.len(), 2);
        assert!(has_setting(&f, "parameter", "temperature", "0.7"));
        assert_eq!(f.models[0].provider.as_deref(), Some("anthropic"));
    }

    #[test]
    fn refs_in_any_value_give_names_only() {
        let f = facts(
            ".aider.conf.yml",
            "openai-api-base: ${PROXY_URL:-https://secret.example}\nmodel: ${MODEL_ID}\n",
        );
        assert!(f.env.contains("PROXY_URL") && f.env.contains("MODEL_ID"));
        assert_eq!(f.settings.len(), 0);
        assert_eq!(env_ref("os.environ/X"), Some("X"));
        assert_eq!(env_ref("gpt-4o"), None);
    }
}
