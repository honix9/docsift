//! Local Secret Firewall: prevents credential files and inline secrets from entering the
//! search index or leaking through search snippets and the offline MCP server.

use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;

/// Sensitive exact filenames (lowercase) skipped by default during scanning and MCP reads.
const SENSITIVE_EXACT_NAMES: &[&str] = &[
    ".env",
    "id_rsa",
    "id_ed25519",
    "id_ecdsa",
    "id_dsa",
    "id_xmss",
    ".npmrc",
    ".pypirc",
    ".netrc",
    "_netrc",
    ".git-credentials",
    ".htpasswd",
    "credentials.json",
    "kubeconfig",
    "secrets.yaml",
    "secrets.yml",
    "secrets.json",
    "secrets.toml",
    "master.key",
    "credentials.yml.enc",
];

/// Sensitive file extensions (lowercase, without leading dot) skipped by default.
const SENSITIVE_EXTS: &[&str] = &[
    "pem", "key", "p12", "pfx", "jks", "keystore", "kdbx", "ovpn",
];

/// Safe template suffixes allowed even when the filename starts with `.env.`.
const SAFE_ENV_TEMPLATE_SUFFIXES: &[&str] = &[".example", ".sample", ".template", ".dist"];

/// Returns a short reason tag if `path` looks like a sensitive credential or key file
/// that should be blocked by the Secret Firewall.
pub fn sensitive_path_reason(path: &Path) -> Option<&'static str> {
    let fname = path.file_name()?.to_str()?.to_ascii_lowercase();

    // Public SSH keys are safe and non-secret.
    if fname.ends_with(".pub") {
        return None;
    }

    if SENSITIVE_EXACT_NAMES.contains(&fname.as_str()) {
        return Some("secret_file");
    }

    if fname.starts_with(".env.") {
        if SAFE_ENV_TEMPLATE_SUFFIXES
            .iter()
            .any(|s| fname.ends_with(s))
        {
            return None;
        }
        return Some("secret_env_file");
    }

    if fname.starts_with("service-account") && fname.ends_with(".json") {
        return Some("secret_service_account");
    }

    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        let low = ext.to_ascii_lowercase();
        if SENSITIVE_EXTS.contains(&low.as_str()) {
            return Some("secret_key_ext");
        }
    }

    None
}

struct SecretRule {
    regex: Regex,
    replacement: &'static str,
}

fn compiled_rules() -> &'static [SecretRule] {
    static RULES: OnceLock<Vec<SecretRule>> = OnceLock::new();
    RULES.get_or_init(|| {
        let specs: &[(&str, &'static str)] = &[
            // PEM private key blocks (multiline)
            (
                r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?-----END [A-Z0-9 ]*PRIVATE KEY-----",
                "[REDACTED:PRIVATE_KEY]",
            ),
            // GitHub classic & fine-grained PATs
            (
                r"\b(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,})\b",
                "[REDACTED:GITHUB_TOKEN]",
            ),
            // AWS Access Key IDs
            (r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b", "[REDACTED:AWS_KEY]"),
            // OpenAI / Anthropic / Stripe secret keys
            (
                r"\bsk-(?:proj-|ant-api\d+-|live_|test_)?[A-Za-z0-9_-]{20,}\b",
                "[REDACTED:API_KEY]",
            ),
            // Slack tokens
            (
                r"\bxox[baprs]-[0-9A-Za-z-]{10,}\b",
                "[REDACTED:SLACK_TOKEN]",
            ),
            // Google API keys
            (r"\bAIza[0-9A-Za-z_-]{35}\b", "[REDACTED:GOOGLE_API_KEY]"),
            // Database connection URLs containing an inline password
            (
                r"\b(?:postgres(?:ql)?|mysql|mongodb(?:\+srv)?|redis)://[^:\s/]+:[^@\s/]+@",
                "[REDACTED:DB_CREDENTIALS]@",
            ),
        ];

        specs
            .iter()
            .filter_map(|(pat, repl)| {
                Regex::new(pat).ok().map(|regex| SecretRule {
                    regex,
                    replacement: repl,
                })
            })
            .collect()
    })
}

/// Redacts high-confidence inline secrets (private keys, cloud/API tokens, DB passwords)
/// from `text`, returning the sanitized string and the number of redacted occurrences.
pub fn redact_secrets(text: &str) -> (String, usize) {
    // Fast-path pre-check to avoid regex work on normal documents with zero secret markers.
    if !might_contain_secret(text) {
        return (text.to_string(), 0);
    }

    let mut current = text.to_string();
    let mut total_redactions = 0usize;

    for rule in compiled_rules() {
        let count = rule.regex.find_iter(&current).count();
        if count > 0 {
            total_redactions += count;
            current = rule
                .regex
                .replace_all(&current, rule.replacement)
                .into_owned();
        }
    }

    (current, total_redactions)
}

#[inline]
fn might_contain_secret(text: &str) -> bool {
    text.contains("PRIVATE KEY")
        || text.contains("ghp_")
        || text.contains("gho_")
        || text.contains("ghu_")
        || text.contains("ghs_")
        || text.contains("ghr_")
        || text.contains("github_pat_")
        || text.contains("AKIA")
        || text.contains("ASIA")
        || text.contains("sk-")
        || text.contains("xox")
        || text.contains("AIza")
        || text.contains("://")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn blocks_credential_files_and_allows_safe_templates() {
        assert!(sensitive_path_reason(Path::new("/proj/.env")).is_some());
        assert!(sensitive_path_reason(Path::new("/proj/.env.production")).is_some());
        assert!(sensitive_path_reason(Path::new("/home/user/.ssh/id_ed25519")).is_some());
        assert!(sensitive_path_reason(Path::new("/certs/server.key")).is_some());
        assert!(sensitive_path_reason(Path::new("/certs/private.pem")).is_some());
        assert!(sensitive_path_reason(Path::new("/cfg/service-account-prod.json")).is_some());

        assert!(sensitive_path_reason(Path::new("/proj/.env.example")).is_none());
        assert!(sensitive_path_reason(Path::new("/home/user/.ssh/id_ed25519.pub")).is_none());
        assert!(sensitive_path_reason(Path::new("/docs/report.docx")).is_none());
    }

    #[test]
    fn redacts_tokens_keys_and_db_passwords_cleanly() {
        let sample = concat!(
            "Normal text stays intact.\n",
            "gh=ghp_1234567890abcdefghij1234567890abcd\n",
            "aws=AKIAIOSFODNN7EXAMPLE\n",
            "db=postgres://admin:supersecret99@db.local:5432/app\n",
            "-----BEGIN RSA PRIVATE KEY-----\nMIIEpAIBAAKCAQEA...\n-----END RSA PRIVATE KEY-----\n"
        );
        let (clean, count) = redact_secrets(sample);
        assert_eq!(count, 4);
        assert!(clean.contains("Normal text stays intact."));
        assert!(clean.contains("[REDACTED:GITHUB_TOKEN]"));
        assert!(clean.contains("[REDACTED:AWS_KEY]"));
        assert!(clean.contains("[REDACTED:DB_CREDENTIALS]@db.local:5432/app"));
        assert!(clean.contains("[REDACTED:PRIVATE_KEY]"));
        assert!(!clean.contains("supersecret99"));
        assert!(!clean.contains("AKIAIOSFODNN7EXAMPLE"));
    }
}
