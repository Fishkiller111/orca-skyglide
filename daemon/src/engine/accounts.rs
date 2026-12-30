use crate::config::{PlannerConfig, PlannerProvider};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CliBackendStatus {
    pub provider: PlannerProvider,
    pub installed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary_path: Option<String>,
    pub authenticated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_label: Option<String>,
    pub available_models: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl CliBackendStatus {
    pub fn empty(provider: PlannerProvider) -> Self {
        Self {
            provider,
            installed: false,
            binary_path: None,
            authenticated: false,
            account_email: None,
            account_label: None,
            available_models: Vec::new(),
            default_model: Some(provider.default_model().to_string()),
            detail: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountsDiscoverySnapshot {
    pub discovered_at_ms: u64,
    pub orca_cli_available: bool,
    pub antigravity: CliBackendStatus,
    pub claude: CliBackendStatus,
    pub codex: CliBackendStatus,
    pub gemini: CliBackendStatus,
}

impl Default for AccountsDiscoverySnapshot {
    fn default() -> Self {
        Self {
            discovered_at_ms: 0,
            orca_cli_available: false,
            antigravity: CliBackendStatus::empty(PlannerProvider::AntigravityCli),
            claude: CliBackendStatus::empty(PlannerProvider::ClaudeCli),
            codex: CliBackendStatus::empty(PlannerProvider::CodexCli),
            gemini: CliBackendStatus::empty(PlannerProvider::GeminiCli),
        }
    }
}

impl AccountsDiscoverySnapshot {
    pub fn backend(&self, provider: PlannerProvider) -> Option<&CliBackendStatus> {
        match provider {
            PlannerProvider::AntigravityCli => Some(&self.antigravity),
            PlannerProvider::ClaudeCli => Some(&self.claude),
            PlannerProvider::CodexCli => Some(&self.codex),
            PlannerProvider::GeminiCli => Some(&self.gemini),
            PlannerProvider::Auto | PlannerProvider::OpenAiCompatible => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedPlannerBackend {
    pub provider: PlannerProvider,
    pub effective_model: String,
    pub account_label: Option<String>,
    pub available_models: Vec<String>,
    pub ready: bool,
    pub binary_path: Option<String>,
}

#[derive(Debug, Default)]
struct OrcaAccountsInfo {
    available: bool,
    antigravity_email: Option<String>,
    antigravity_signed_in: bool,
    claude_email: Option<String>,
    claude_signed_in: bool,
    codex_email: Option<String>,
    codex_signed_in: bool,
    gemini_signed_in: bool,
}

/// Inspects Orca managed accounts (`orca account list --json`) and documented CLI tools
/// (`agy`, `claude`, `codex`, `gemini`) without ever touching private credentials or Keychain.
pub async fn discover_accounts(cfg: &PlannerConfig) -> AccountsDiscoverySnapshot {
    discover_accounts_inner(cfg, true).await
}

/// Fast startup discovery that skips the slow network `agy models` call so background
/// pre-warming can begin within ~300ms while models load concurrently.
pub async fn discover_accounts_fast(cfg: &PlannerConfig) -> AccountsDiscoverySnapshot {
    discover_accounts_inner(cfg, false).await
}

pub async fn fetch_agy_models(bin_path: &str) -> Vec<String> {
    if let Some((ok, stdout, _)) =
        run_cmd_capture(bin_path, &["models"], Duration::from_secs(15)).await
        && ok
    {
        parse_agy_models_output(&stdout)
    } else {
        Vec::new()
    }
}

async fn discover_accounts_inner(
    cfg: &PlannerConfig,
    include_models: bool,
) -> AccountsDiscoverySnapshot {
    let orca_info = if crate::config::is_standalone() || crate::config::is_bundled_engine() {
        OrcaAccountsInfo::default()
    } else {
        query_orca_accounts(cfg.orca_bin.as_deref()).await
    };

    let (antigravity, claude, codex, gemini) = tokio::join!(
        discover_antigravity(cfg.agy_bin.as_deref(), &orca_info, include_models),
        discover_simple_cli(
            PlannerProvider::ClaudeCli,
            "claude",
            "Claude CLI",
            orca_info.claude_signed_in,
            orca_info.claude_email.clone(),
        ),
        discover_simple_cli(
            PlannerProvider::CodexCli,
            "codex",
            "Codex CLI",
            orca_info.codex_signed_in,
            orca_info.codex_email.clone(),
        ),
        discover_simple_cli(
            PlannerProvider::GeminiCli,
            "gemini",
            "Gemini CLI",
            orca_info.gemini_signed_in,
            None,
        ),
    );

    AccountsDiscoverySnapshot {
        discovered_at_ms: now_ms(),
        orca_cli_available: orca_info.available,
        antigravity,
        claude,
        codex,
        gemini,
    }
}

pub fn resolve_planner_backend(
    cfg: &PlannerConfig,
    accounts: &AccountsDiscoverySnapshot,
) -> ResolvedPlannerBackend {
    let resolved_provider = match cfg.provider {
        PlannerProvider::Auto => {
            if accounts.antigravity.installed && accounts.antigravity.authenticated {
                PlannerProvider::AntigravityCli
            } else if accounts.claude.installed && accounts.claude.authenticated {
                PlannerProvider::ClaudeCli
            } else if accounts.codex.installed && accounts.codex.authenticated {
                PlannerProvider::CodexCli
            } else if accounts.gemini.installed && accounts.gemini.authenticated {
                PlannerProvider::GeminiCli
            } else if cfg.has_openai_credentials() {
                PlannerProvider::OpenAiCompatible
            } else if accounts.antigravity.installed {
                PlannerProvider::AntigravityCli
            } else {
                PlannerProvider::OpenAiCompatible
            }
        }
        explicit => explicit,
    };

    match resolved_provider {
        PlannerProvider::OpenAiCompatible | PlannerProvider::Auto => {
            let effective_model = cfg.effective_model_for(PlannerProvider::OpenAiCompatible);
            let ready = cfg.has_openai_credentials();
            let label = if cfg.is_local_openai_url() {
                Some(format!("Local OpenAI-Compatible ({})", cfg.base_url))
            } else if ready {
                Some("OpenAI-Compatible API (BYOK)".to_string())
            } else {
                Some("OpenAI-Compatible API (key unset)".to_string())
            };
            ResolvedPlannerBackend {
                provider: PlannerProvider::OpenAiCompatible,
                effective_model,
                account_label: label,
                available_models: Vec::new(),
                ready,
                binary_path: None,
            }
        }
        cli_provider => {
            let backend = accounts
                .backend(cli_provider)
                .cloned()
                .unwrap_or_else(|| CliBackendStatus::empty(cli_provider));
            let effective_model = cfg.effective_model_for(cli_provider);
            let ready = if cli_provider == PlannerProvider::AntigravityCli {
                backend.installed && backend.authenticated
            } else {
                backend.installed
            };
            let account_label = backend.account_label.clone().or_else(|| {
                let name = cli_display_name(cli_provider);
                if let Some(email) = &backend.account_email {
                    Some(format!("{name} ({email})"))
                } else if backend.installed {
                    Some(name.to_string())
                } else {
                    Some(format!("{name} (not installed)"))
                }
            });
            ResolvedPlannerBackend {
                provider: cli_provider,
                effective_model,
                account_label,
                available_models: backend.available_models,
                ready,
                binary_path: backend.binary_path,
            }
        }
    }
}

fn cli_display_name(provider: PlannerProvider) -> &'static str {
    match provider {
        PlannerProvider::AntigravityCli => "Antigravity CLI",
        PlannerProvider::ClaudeCli => "Claude CLI",
        PlannerProvider::CodexCli => "Codex CLI",
        PlannerProvider::GeminiCli => "Gemini CLI",
        PlannerProvider::OpenAiCompatible => "OpenAI-Compatible API",
        PlannerProvider::Auto => "Auto",
    }
}

async fn discover_antigravity(
    override_bin: Option<&str>,
    orca_info: &OrcaAccountsInfo,
    include_models: bool,
) -> CliBackendStatus {
    let mut st = CliBackendStatus::empty(PlannerProvider::AntigravityCli);
    let bin = resolve_binary_path("agy", override_bin);
    let Some(bin_path) = bin else {
        st.detail = Some("agy CLI not found in PATH or ~/.local/bin/agy".to_string());
        return st;
    };

    let bin_str = bin_path.to_string_lossy().to_string();
    st.installed = true;
    st.binary_path = Some(bin_str.clone());

    let using_custom_bin = override_bin.is_some();

    // Always query `agy login --status` when custom binary is supplied or Orca didn't confirm login.
    let (status_res, models_res) = tokio::join!(
        async {
            if !using_custom_bin && orca_info.antigravity_signed_in {
                None
            } else {
                run_cmd_capture(&bin_str, &["login", "--status"], Duration::from_secs(5)).await
            }
        },
        async {
            if include_models {
                run_cmd_capture(&bin_str, &["models"], Duration::from_secs(15)).await
            } else {
                None
            }
        }
    );

    if !using_custom_bin && orca_info.antigravity_signed_in {
        st.authenticated = true;
        st.account_email = orca_info.antigravity_email.clone();
    } else if let Some((ok, stdout, stderr)) = status_res {
        if ok {
            st.authenticated = true;
            st.account_email = parse_agy_login_email(&stdout)
                .or_else(|| parse_agy_login_email(&stderr))
                .or_else(|| {
                    if !using_custom_bin {
                        orca_info.antigravity_email.clone()
                    } else {
                        None
                    }
                });
        } else {
            st.authenticated = false;
            let msg = if !stderr.trim().is_empty() {
                stderr.trim().to_string()
            } else {
                stdout.trim().to_string()
            };
            if !msg.is_empty() {
                st.detail = Some(msg);
            }
        }
    }

    if let Some((ok, stdout, _)) = models_res
        && ok
    {
        st.available_models = parse_agy_models_output(&stdout);
    }

    st.account_label = Some(match &st.account_email {
        Some(email) => format!("Antigravity CLI ({email})"),
        None if st.authenticated => "Antigravity CLI".to_string(),
        None => "Antigravity CLI (not signed in)".to_string(),
    });

    st
}

async fn discover_simple_cli(
    provider: PlannerProvider,
    bin_name: &str,
    display_name: &str,
    orca_signed_in: bool,
    orca_email: Option<String>,
) -> CliBackendStatus {
    let mut st = CliBackendStatus::empty(provider);
    if let Some(path) = resolve_binary_path(bin_name, None) {
        st.installed = true;
        st.binary_path = Some(path.to_string_lossy().to_string());
        st.authenticated = orca_signed_in;
        st.account_email = orca_email;
        st.account_label = Some(match &st.account_email {
            Some(email) => format!("{display_name} ({email})"),
            None if st.authenticated => display_name.to_string(),
            None => format!("{display_name} (CLI installed)"),
        });
    } else {
        st.detail = Some(format!("{bin_name} CLI not found"));
    }
    st
}

async fn query_orca_accounts(override_orca_bin: Option<&str>) -> OrcaAccountsInfo {
    let mut info = OrcaAccountsInfo::default();
    let Some(orca_path) = resolve_binary_path("orca", override_orca_bin) else {
        return info;
    };
    let bin_str = orca_path.to_string_lossy().to_string();
    let Some((ok, stdout, _)) = run_cmd_capture(
        &bin_str,
        &["account", "list", "--json"],
        Duration::from_secs(4),
    )
    .await
    else {
        return info;
    };
    if !ok {
        return info;
    }
    let Ok(val) = serde_json::from_str::<Value>(&stdout) else {
        return info;
    };
    if val.get("ok").and_then(Value::as_bool) != Some(true) {
        return info;
    }
    let Some(res) = val.get("result") else {
        return info;
    };
    info.available = true;

    // Antigravity account
    if let Some(ag) = res.get("antigravity") {
        let signed_out = ag
            .get("chatAgySignedOut")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let email = ag
            .get("currentAccount")
            .and_then(|c| c.get("email"))
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .or_else(|| find_active_account_email(ag));
        if !signed_out && email.is_some() {
            info.antigravity_signed_in = true;
            info.antigravity_email = email;
        }
    }

    // Claude account
    if let Some(claude) = res.get("claude") {
        let email = find_active_account_email(claude);
        let active_id = claude.get("activeAccountId").and_then(Value::as_str);
        if active_id.is_some() || email.is_some() {
            info.claude_signed_in = true;
            info.claude_email = email;
        }
    }

    // Codex account
    if let Some(codex) = res.get("codex") {
        let active_email = find_active_account_email(codex);
        let active_id = codex.get("activeAccountId").and_then(Value::as_str);
        let sys_auth = codex
            .get("systemDefault")
            .and_then(|s| s.get("hasAuth"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let sys_email = codex
            .get("systemDefault")
            .and_then(|s| s.get("email"))
            .and_then(Value::as_str)
            .map(ToString::to_string);
        if active_id.is_some() || sys_auth {
            info.codex_signed_in = true;
            info.codex_email = active_email.or(sys_email);
        }
    }

    // Gemini rate limit status
    if let Some(rl_gem) = res.get("rateLimits").and_then(|r| r.get("gemini"))
        && rl_gem.get("status").and_then(Value::as_str) == Some("ok")
    {
        info.gemini_signed_in = true;
    }

    info
}

fn find_active_account_email(section: &Value) -> Option<String> {
    let active_id = section.get("activeAccountId").and_then(Value::as_str)?;
    let accounts = section.get("accounts").and_then(Value::as_array)?;
    for acc in accounts {
        if acc.get("id").and_then(Value::as_str) == Some(active_id)
            && let Some(email) = acc.get("email").and_then(Value::as_str)
        {
            return Some(email.to_string());
        }
    }
    None
}

pub fn resolve_binary_path(bin_name: &str, override_path: Option<&str>) -> Option<PathBuf> {
    if let Some(ov) = override_path
        && !ov.trim().is_empty()
    {
        let p = expand_tilde(ov.trim());
        if p.is_file() {
            return Some(p);
        }
        return None;
    }

    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(bin_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    let mut fallbacks: Vec<PathBuf> = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        fallbacks.push(Path::new(&home).join(".local/bin").join(bin_name));
        fallbacks.push(Path::new(&home).join(".cargo/bin").join(bin_name));
    }
    fallbacks.push(PathBuf::from("/opt/homebrew/bin").join(bin_name));
    fallbacks.push(PathBuf::from("/usr/local/bin").join(bin_name));
    if bin_name == "orca" {
        fallbacks.push(PathBuf::from(
            "/Applications/Orca.app/Contents/Resources/bin/orca",
        ));
    }

    fallbacks.into_iter().find(|p| p.is_file())
}

fn expand_tilde(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/")
        && let Ok(home) = std::env::var("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(path)
}

async fn run_cmd_capture(
    bin: &str,
    args: &[&str],
    timeout: Duration,
) -> Option<(bool, String, String)> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = tokio::time::timeout(timeout, cmd.output())
        .await
        .ok()?
        .ok()?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    Some((output.status.success(), stdout, stderr))
}

pub fn parse_agy_login_email(output: &str) -> Option<String> {
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Signed in as ") {
            let token = rest
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_end_matches('.');
            if !token.is_empty() {
                return Some(token.to_string());
            }
        }
        // Fallback: any email-like token on the line
        for token in trimmed.split_whitespace() {
            let clean =
                token.trim_matches(|c: char| matches!(c, '(' | ')' | '.' | ',' | '"' | '\''));
            if clean.contains('@') && clean.contains('.') && !clean.starts_with('@') {
                return Some(clean.to_string());
            }
        }
    }
    None
}

pub fn parse_agy_models_output(output: &str) -> Vec<String> {
    let mut models = Vec::new();
    for raw_line in output.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("fetching")
            || lower.starts_with("available")
            || lower.starts_with("error")
            || lower.starts_with("warning")
        {
            continue;
        }
        let candidate = if let Some((first, _)) = line.split_once('\t') {
            first.trim()
        } else {
            let mut parts = line.split_whitespace();
            let first = parts.next().unwrap_or("");
            if parts.next().is_some() {
                // Multi-word line without tab (likely prose/banner)
                continue;
            }
            first
        };
        if !candidate.is_empty()
            && !candidate.contains(' ')
            && !candidate.ends_with("...")
            && candidate
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
            && !models.iter().any(|m| m == candidate)
        {
            models.push(candidate.to_string());
        }
    }
    models
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
