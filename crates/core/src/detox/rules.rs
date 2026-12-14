use crate::OooError;
use regex::{Regex, RegexBuilder};
use serde::Deserialize;
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const MAX_RULES_FILE_BYTES: u64 = 64 * 1024;
pub const MAX_CUSTOM_RULES: usize = 64;
pub const MAX_RULE_NAME_LEN: usize = 64;
pub const MAX_PREFIXES_PER_RULE: usize = 8;
pub const MIN_PREFIX_LEN: usize = 2;
pub const MAX_PREFIX_LEN: usize = 64;
pub const MAX_PATTERN_LEN: usize = 512;
pub const REGEX_SIZE_LIMIT: usize = 256 * 1024;
pub const DEFAULT_MIN_TOKEN_LEN: usize = 16;

const MIN_CONFIGURED_MIN_LEN: usize = 4;
const MAX_CONFIGURED_MIN_LEN: usize = 4096;

/// Returns the canonical path for custom secret detection rules in a workspace.
pub fn rules_path(workspace_dir: &Path) -> PathBuf {
    workspace_dir.join(".agent-ooo").join("rules.toml")
}

fn default_enabled() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRulesFile {
    version: Option<u32>,
    #[serde(default)]
    rules: Vec<RawSecretRule>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSecretRule {
    name: String,
    prefix: Option<String>,
    #[serde(default)]
    prefixes: Vec<String>,
    pattern: Option<String>,
    min_length: Option<usize>,
    #[serde(default = "default_enabled")]
    enabled: bool,
}

#[derive(Debug, Clone)]
enum RuleMatcher {
    PrefixOnly {
        effective_min_len: usize,
    },
    Regex {
        regex: Regex,
        min_len: Option<usize>,
    },
}

#[derive(Debug, Clone)]
struct CompiledSecretRule {
    name: String,
    prefixes: Vec<String>,
    matcher: RuleMatcher,
}

/// Validated, compiled set of custom secret detection rules loaded from `.agent-ooo/rules.toml`.
#[derive(Debug, Clone)]
pub struct CustomRuleSet {
    rules: Vec<CompiledSecretRule>,
    first_byte_mask: [bool; 256],
    min_prefix_len: usize,
    min_candidate_len: usize,
    has_unprefixed_rules: bool,
}

impl Default for CustomRuleSet {
    fn default() -> Self {
        Self::empty()
    }
}

#[inline]
fn is_valid_rule_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_RULE_NAME_LEN
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

#[inline]
fn is_valid_prefix(prefix: &str) -> bool {
    (MIN_PREFIX_LEN..=MAX_PREFIX_LEN).contains(&prefix.len())
        && prefix.bytes().all(|b| b.is_ascii_graphic())
}

#[inline]
fn is_token_body_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
}

fn contains_any_prefix(bytes: &[u8], prefixes: &[String]) -> bool {
    for prefix in prefixes {
        let pb = prefix.as_bytes();
        if pb.is_empty() || bytes.len() < pb.len() {
            continue;
        }
        if bytes.windows(pb.len()).any(|w| w == pb) {
            return true;
        }
    }
    false
}

fn merge_and_validate_prefixes(
    rule_name: &str,
    single: Option<String>,
    many: Vec<String>,
) -> crate::Result<Vec<String>> {
    let mut merged = Vec::new();
    let mut seen = HashSet::new();

    for candidate in single.into_iter().chain(many) {
        if !is_valid_prefix(&candidate) {
            return Err(OooError::General(format!(
                "Invalid prefix in custom rule '{rule_name}': prefixes must be {MIN_PREFIX_LEN}..={MAX_PREFIX_LEN} printable ASCII bytes without whitespace or control characters"
            )));
        }
        if seen.insert(candidate.clone()) {
            if merged.len() >= MAX_PREFIXES_PER_RULE {
                return Err(OooError::General(format!(
                    "Custom rule '{rule_name}' exceeds maximum of {MAX_PREFIXES_PER_RULE} unique prefixes"
                )));
            }
            merged.push(candidate);
        }
    }

    Ok(merged)
}

impl CompiledSecretRule {
    fn find_next_match(&self, text: &str, pos: usize) -> Option<(usize, usize)> {
        if pos >= text.len() {
            return None;
        }
        let bytes = text.as_bytes();
        match &self.matcher {
            RuleMatcher::PrefixOnly { effective_min_len } => {
                find_next_prefix_match(bytes, pos, &self.prefixes, *effective_min_len)
            }
            RuleMatcher::Regex { regex, min_len } => {
                if !self.prefixes.is_empty() && !contains_any_prefix(&bytes[pos..], &self.prefixes)
                {
                    return None;
                }
                let mut search_pos = pos;
                while search_pos < text.len() {
                    let mat = regex.find_at(text, search_pos)?;
                    let match_len = mat.end().saturating_sub(mat.start());
                    if let Some(min_required) = min_len {
                        if match_len < *min_required {
                            if let Some(ch) = text[mat.start()..].chars().next() {
                                search_pos = mat.start() + ch.len_utf8();
                                continue;
                            }
                            return None;
                        }
                    }
                    if match_len == 0 {
                        if let Some(ch) = text[mat.start()..].chars().next() {
                            search_pos = mat.start() + ch.len_utf8();
                            continue;
                        }
                        return None;
                    }
                    return Some((mat.start(), mat.end()));
                }
                None
            }
        }
    }
}

fn find_next_prefix_match(
    bytes: &[u8],
    pos: usize,
    prefixes: &[String],
    effective_min_len: usize,
) -> Option<(usize, usize)> {
    let min_prefix = prefixes.iter().map(|p| p.len()).min()?;
    if bytes.len().saturating_sub(pos) < min_prefix {
        return None;
    }

    let max_start = bytes.len() - min_prefix;
    for i in pos..=max_start {
        let tail = &bytes[i..];
        let mut best_end: Option<usize> = None;

        for prefix in prefixes {
            let pb = prefix.as_bytes();
            if !tail.starts_with(pb) {
                continue;
            }
            if pb[0].is_ascii_alphanumeric() && i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
                continue;
            }

            let mut end = i + pb.len();
            while end < bytes.len() && is_token_body_byte(bytes[end]) {
                end += 1;
            }

            if end - i >= effective_min_len && best_end.is_none_or(|prev| end > prev) {
                best_end = Some(end);
            }
        }

        if let Some(end) = best_end {
            return Some((i, end));
        }
    }

    None
}

impl CustomRuleSet {
    /// Creates an empty rule set with zero active rules.
    pub fn empty() -> Self {
        Self {
            rules: Vec::new(),
            first_byte_mask: [false; 256],
            min_prefix_len: 0,
            min_candidate_len: 0,
            has_unprefixed_rules: false,
        }
    }

    /// Returns `true` when there are no active custom rules.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// Returns the number of active (enabled) custom rules.
    #[inline]
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    /// Loads custom secret rules from `<workspace_dir>/.agent-ooo/rules.toml`.
    /// Returns `Ok(Self::empty())` when the file does not exist.
    pub fn load_from_workspace(workspace_dir: &Path) -> crate::Result<Self> {
        let path = rules_path(workspace_dir);
        match std::fs::symlink_metadata(&path) {
            Ok(_) => Self::load_from_path(&path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::empty()),
            Err(e) => Err(OooError::Io(e)),
        }
    }

    /// Loads and validates custom secret rules from an explicit TOML file path.
    pub fn load_from_path(path: &Path) -> crate::Result<Self> {
        let meta = std::fs::symlink_metadata(path)?;
        if !meta.is_file() {
            return Err(OooError::General(format!(
                "Refusing to load custom rules from non-regular file or symlink: {}",
                path.display()
            )));
        }
        if meta.len() > MAX_RULES_FILE_BYTES {
            return Err(OooError::General(format!(
                "Custom rules file {} exceeds maximum size of {} bytes",
                path.display(),
                MAX_RULES_FILE_BYTES
            )));
        }

        let file = File::open(path)?;
        let cap = (meta.len().min(MAX_RULES_FILE_BYTES) as usize).saturating_add(1);
        let mut raw_bytes = Vec::with_capacity(cap);
        file.take(MAX_RULES_FILE_BYTES + 1)
            .read_to_end(&mut raw_bytes)?;
        if raw_bytes.len() as u64 > MAX_RULES_FILE_BYTES {
            return Err(OooError::General(format!(
                "Custom rules file {} exceeds maximum size of {} bytes",
                path.display(),
                MAX_RULES_FILE_BYTES
            )));
        }

        let raw_toml = std::str::from_utf8(&raw_bytes).map_err(|e| {
            OooError::General(format!(
                "Custom rules file {} is not valid UTF-8: {e}",
                path.display()
            ))
        })?;

        Self::from_toml_str(raw_toml, path)
    }

    fn from_toml_str(raw_toml: &str, path: &Path) -> crate::Result<Self> {
        let parsed: RawRulesFile = toml::from_str(raw_toml).map_err(|e| {
            OooError::General(format!(
                "Failed to parse custom rules in {}: {e}",
                path.display()
            ))
        })?;

        if let Some(version) = parsed.version {
            if version != 1 {
                return Err(OooError::General(format!(
                    "Unsupported custom rules version {version} in {} (expected 1)",
                    path.display()
                )));
            }
        }

        if parsed.rules.len() > MAX_CUSTOM_RULES {
            return Err(OooError::General(format!(
                "Custom rules file {} defines {} rules (maximum is {MAX_CUSTOM_RULES})",
                path.display(),
                parsed.rules.len()
            )));
        }

        let mut seen_names = HashSet::with_capacity(parsed.rules.len());
        let mut active_rules = Vec::new();

        for raw_rule in parsed.rules {
            if !is_valid_rule_name(&raw_rule.name) {
                return Err(OooError::General(format!(
                    "Invalid custom rule name '{}': must be 1..={MAX_RULE_NAME_LEN} ASCII [a-zA-Z0-9_-] characters",
                    raw_rule.name
                )));
            }
            if !seen_names.insert(raw_rule.name.clone()) {
                return Err(OooError::General(format!(
                    "Duplicate custom rule name '{}' in {}",
                    raw_rule.name,
                    path.display()
                )));
            }

            if let Some(min_len) = raw_rule.min_length {
                if !(MIN_CONFIGURED_MIN_LEN..=MAX_CONFIGURED_MIN_LEN).contains(&min_len) {
                    return Err(OooError::General(format!(
                        "Invalid min_length {min_len} in custom rule '{}': must be {MIN_CONFIGURED_MIN_LEN}..={MAX_CONFIGURED_MIN_LEN}",
                        raw_rule.name
                    )));
                }
            }

            let prefixes =
                merge_and_validate_prefixes(&raw_rule.name, raw_rule.prefix, raw_rule.prefixes)?;

            if raw_rule.pattern.is_none() && prefixes.is_empty() {
                return Err(OooError::General(format!(
                    "Custom rule '{}' must define at least one of 'pattern' or 'prefix'/'prefixes'",
                    raw_rule.name
                )));
            }

            let matcher = if let Some(pattern) = raw_rule.pattern {
                if pattern.is_empty() || pattern.len() > MAX_PATTERN_LEN {
                    return Err(OooError::General(format!(
                        "Invalid pattern length in custom rule '{}': must be 1..={MAX_PATTERN_LEN} bytes",
                        raw_rule.name
                    )));
                }
                let regex = RegexBuilder::new(&pattern)
                    .size_limit(REGEX_SIZE_LIMIT)
                    .dfa_size_limit(REGEX_SIZE_LIMIT)
                    .build()
                    .map_err(|e| {
                        OooError::General(format!(
                            "Invalid regex in custom rule '{}': {e}",
                            raw_rule.name
                        ))
                    })?;
                if regex.is_match("") {
                    return Err(OooError::General(format!(
                        "Invalid regex in custom rule '{}': pattern must not match empty string",
                        raw_rule.name
                    )));
                }
                RuleMatcher::Regex {
                    regex,
                    min_len: raw_rule.min_length,
                }
            } else {
                let max_prefix_len = prefixes.iter().map(|p| p.len()).max().unwrap_or(0);
                let effective_min_len = raw_rule
                    .min_length
                    .unwrap_or_else(|| DEFAULT_MIN_TOKEN_LEN.max(max_prefix_len + 8));
                RuleMatcher::PrefixOnly { effective_min_len }
            };

            if raw_rule.enabled {
                active_rules.push(CompiledSecretRule {
                    name: raw_rule.name,
                    prefixes,
                    matcher,
                });
            }
        }

        Ok(Self::from_compiled_rules(active_rules))
    }

    fn from_compiled_rules(rules: Vec<CompiledSecretRule>) -> Self {
        if rules.is_empty() {
            return Self::empty();
        }

        let mut first_byte_mask = [false; 256];
        let mut min_prefix_len = usize::MAX;
        let mut min_candidate_len = usize::MAX;
        let mut has_unprefixed_rules = false;

        for rule in &rules {
            if rule.prefixes.is_empty() {
                has_unprefixed_rules = true;
                let min_len = match &rule.matcher {
                    RuleMatcher::PrefixOnly { effective_min_len } => *effective_min_len,
                    RuleMatcher::Regex { min_len, .. } => min_len.unwrap_or(1),
                };
                min_candidate_len = min_candidate_len.min(min_len.max(1));
                continue;
            }

            let mut rule_min_prefix = usize::MAX;
            for prefix in &rule.prefixes {
                let pb = prefix.as_bytes();
                first_byte_mask[pb[0] as usize] = true;
                rule_min_prefix = rule_min_prefix.min(pb.len());
                min_prefix_len = min_prefix_len.min(pb.len());
            }

            let rule_min_candidate = match &rule.matcher {
                RuleMatcher::PrefixOnly { effective_min_len } => {
                    rule_min_prefix.max(*effective_min_len)
                }
                RuleMatcher::Regex { min_len, .. } => rule_min_prefix.max(min_len.unwrap_or(1)),
            };
            min_candidate_len = min_candidate_len.min(rule_min_candidate);
        }

        if min_prefix_len == usize::MAX {
            min_prefix_len = 0;
        }
        if min_candidate_len == usize::MAX {
            min_candidate_len = 0;
        }

        Self {
            rules,
            first_byte_mask,
            min_prefix_len,
            min_candidate_len,
            has_unprefixed_rules,
        }
    }

    /// Zero-allocation fast-path pre-check indicating whether `bytes` might match any active rule.
    #[inline]
    pub fn has_candidate(&self, bytes: &[u8]) -> bool {
        if self.rules.is_empty() || bytes.len() < self.min_candidate_len {
            return false;
        }
        if self.has_unprefixed_rules {
            return true;
        }
        if bytes.len() < self.min_prefix_len {
            return false;
        }

        let max_start = bytes.len() - self.min_prefix_len;
        for i in 0..=max_start {
            let b = bytes[i];
            if !self.first_byte_mask[b as usize] {
                continue;
            }
            let tail = &bytes[i..];
            for rule in &self.rules {
                for prefix in &rule.prefixes {
                    if tail.starts_with(prefix.as_bytes()) {
                        return true;
                    }
                }
            }
        }

        false
    }

    /// Returns the earliest `(start, end, rule_name)` match at byte offset `>= pos`,
    /// tie-breaking by longest `end`, then rule definition order.
    pub fn find_next_match<'a>(
        &'a self,
        text: &str,
        pos: usize,
    ) -> Option<(usize, usize, &'a str)> {
        if self.rules.is_empty() || pos >= text.len() {
            return None;
        }

        let mut search_pos = pos;
        while search_pos < text.len() && !text.is_char_boundary(search_pos) {
            search_pos += 1;
        }
        if search_pos >= text.len() {
            return None;
        }

        let mut best: Option<(usize, usize, usize)> = None;
        for (idx, rule) in self.rules.iter().enumerate() {
            if let Some((start, end)) = rule.find_next_match(text, search_pos) {
                let is_better = match best {
                    None => true,
                    Some((best_start, best_end, _)) => {
                        start < best_start || (start == best_start && end > best_end)
                    }
                };
                if is_better {
                    best = Some((start, end, idx));
                }
            }
        }

        best.map(|(start, end, idx)| (start, end, self.rules[idx].name.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn write_rules(dir: &Path, body: &str) -> PathBuf {
        let ooo = dir.join(".agent-ooo");
        std::fs::create_dir_all(&ooo).unwrap();
        let path = ooo.join("rules.toml");
        std::fs::write(&path, body).unwrap();
        path
    }

    #[test]
    fn missing_rules_file_returns_empty_ruleset() {
        let dir = TempDir::new().unwrap();
        let set = CustomRuleSet::load_from_workspace(dir.path()).unwrap();
        assert!(set.is_empty());
        assert_eq!(set.len(), 0);
        assert!(!set.has_candidate(b"rk_live_1234567890abcdef"));
        assert_eq!(set.find_next_match("rk_live_1234567890abcdef", 0), None);
    }

    #[test]
    fn prefix_only_rules_match_tokens_and_ignore_prose() {
        let dir = TempDir::new().unwrap();
        write_rules(
            dir.path(),
            r#"
version = 1

[[rules]]
name = "stripe_restricted_key"
prefix = "rk_live_"

[[rules]]
name = "acme_internal_key"
prefixes = ["acme_key_", "acme_tok_"]
min_length = 18
"#,
        );

        let set = CustomRuleSet::load_from_workspace(dir.path()).unwrap();
        assert_eq!(set.len(), 2);
        assert!(!set.is_empty());

        // Short prefix mentions in prose are ignored
        let prose = "Rotate rk_live_ keys and acme_key_short tokens cleanly.";
        assert_eq!(set.find_next_match(prose, 0), None);

        // Preceding alphanumeric character prevents spurious mid-word match
        let mid_word = "xrk_live_1234567890abcdef";
        assert_eq!(set.find_next_match(mid_word, 0), None);

        // Valid prefix-only tokens match
        let line = "stripe=rk_live_1234567890abcdef internal=acme_tok_abcdefghij1234";
        assert!(set.has_candidate(line.as_bytes()));
        let first = set.find_next_match(line, 0).unwrap();
        assert_eq!(&line[first.0..first.1], "rk_live_1234567890abcdef");
        assert_eq!(first.2, "stripe_restricted_key");

        let second = set.find_next_match(line, first.1).unwrap();
        assert_eq!(&line[second.0..second.1], "acme_tok_abcdefghij1234");
        assert_eq!(second.2, "acme_internal_key");
    }

    #[test]
    fn regex_with_prefix_unprefixed_regex_disabled_and_tie_breaking() {
        let dir = TempDir::new().unwrap();
        write_rules(
            dir.path(),
            r#"
version = 1

[[rules]]
name = "slack_bot_token"
prefix = "xoxb-"
pattern = 'xoxb-[0-9A-Za-z-]{20,}'

[[rules]]
name = "disabled_rule"
prefix = "dis_tok_"
enabled = false

[[rules]]
name = "unprefixed_secret"
pattern = 'INTERNAL_SECRET_[A-Z0-9]{12}'

[[rules]]
name = "longer_slack_rule"
prefix = "xoxb-"
pattern = 'xoxb-[0-9A-Za-z-]{20,}(?:_extra)?'
"#,
        );

        let set = CustomRuleSet::load_from_workspace(dir.path()).unwrap();
        assert_eq!(set.len(), 3);

        // Disabled rule never matches
        assert_eq!(
            set.find_next_match("token=dis_tok_1234567890abcdef", 0),
            None
        );

        // Unprefixed rule sets has_candidate=true on non-empty lines and matches
        let unprefixed_line = "val=INTERNAL_SECRET_ABCD1234EFGH";
        assert!(set.has_candidate(unprefixed_line.as_bytes()));
        let m = set.find_next_match(unprefixed_line, 0).unwrap();
        assert_eq!(&unprefixed_line[m.0..m.1], "INTERNAL_SECRET_ABCD1234EFGH");
        assert_eq!(m.2, "unprefixed_secret");

        // Tie-breaking: longest end wins over rule order
        let slack_line = "slack=xoxb-1234567890-abcdefghij_extra";
        let sm = set.find_next_match(slack_line, 0).unwrap();
        assert_eq!(&slack_line[sm.0..sm.1], "xoxb-1234567890-abcdefghij_extra");
        assert_eq!(sm.2, "longer_slack_rule");
    }

    #[test]
    fn validation_rejects_malformed_and_oversized_configs() {
        let dir = TempDir::new().unwrap();

        // 1. Oversized file (> 64 KB)
        let big = format!("# {}\n", "a".repeat(MAX_RULES_FILE_BYTES as usize + 128));
        let path = write_rules(dir.path(), &big);
        let err = CustomRuleSet::load_from_path(&path).unwrap_err();
        assert!(err.to_string().contains("maximum size"));

        // 2. More than 64 rules
        let mut many_rules = String::from("version = 1\n");
        for i in 0..=MAX_CUSTOM_RULES {
            many_rules.push_str(&format!(
                "[[rules]]\nname = \"rule_{i}\"\nprefix = \"rk_{i}_\"\n"
            ));
        }
        write_rules(dir.path(), &many_rules);
        let err = CustomRuleSet::load_from_workspace(dir.path()).unwrap_err();
        assert!(err.to_string().contains("maximum"));

        // 3. Invalid regex
        write_rules(
            dir.path(),
            r#"
[[rules]]
name = "bad_re"
pattern = "[unclosed"
"#,
        );
        assert!(CustomRuleSet::load_from_workspace(dir.path()).is_err());

        // 4. Empty-matching regex
        write_rules(
            dir.path(),
            r#"
[[rules]]
name = "empty_re"
pattern = "a*"
"#,
        );
        let err = CustomRuleSet::load_from_workspace(dir.path()).unwrap_err();
        assert!(err.to_string().contains("empty string"));

        // 5. Unknown TOML fields
        write_rules(
            dir.path(),
            r#"
unknown_top = true
"#,
        );
        assert!(CustomRuleSet::load_from_workspace(dir.path()).is_err());

        write_rules(
            dir.path(),
            r#"
[[rules]]
name = "bad_field"
prefix = "rk_live_"
severity = "high"
"#,
        );
        assert!(CustomRuleSet::load_from_workspace(dir.path()).is_err());

        // 6. Duplicate rule names
        write_rules(
            dir.path(),
            r#"
[[rules]]
name = "dup_rule"
prefix = "aa_"

[[rules]]
name = "dup_rule"
prefix = "bb_"
"#,
        );
        let err = CustomRuleSet::load_from_workspace(dir.path()).unwrap_err();
        assert!(err.to_string().contains("Duplicate"));

        // 7. Short prefix (< 2 bytes)
        write_rules(
            dir.path(),
            r#"
[[rules]]
name = "short_prefix"
prefix = "x"
"#,
        );
        assert!(CustomRuleSet::load_from_workspace(dir.path()).is_err());

        // 8. Unsupported version
        write_rules(
            dir.path(),
            r#"
version = 2
"#,
        );
        assert!(CustomRuleSet::load_from_workspace(dir.path()).is_err());

        // 9. More than 8 prefixes per rule
        write_rules(
            dir.path(),
            r#"
[[rules]]
name = "too_many_prefixes"
prefixes = ["p1_", "p2_", "p3_", "p4_", "p5_", "p6_", "p7_", "p8_", "p9_"]
"#,
        );
        assert!(CustomRuleSet::load_from_workspace(dir.path()).is_err());

        // 10. Invalid rule name, min_length out of range, missing pattern & prefix, oversized pattern
        write_rules(
            dir.path(),
            r#"
[[rules]]
name = "bad name!"
prefix = "rk_live_"
"#,
        );
        assert!(CustomRuleSet::load_from_workspace(dir.path()).is_err());

        write_rules(
            dir.path(),
            r#"
[[rules]]
name = "short_min_len"
prefix = "rk_live_"
min_length = 3
"#,
        );
        assert!(CustomRuleSet::load_from_workspace(dir.path()).is_err());

        write_rules(
            dir.path(),
            r#"
[[rules]]
name = "no_matcher"
"#,
        );
        assert!(CustomRuleSet::load_from_workspace(dir.path()).is_err());

        let long_pat = "a".repeat(MAX_PATTERN_LEN + 1);
        write_rules(
            dir.path(),
            &format!("[[rules]]\nname = \"long_pat\"\npattern = \"{long_pat}\"\n"),
        );
        assert!(CustomRuleSet::load_from_workspace(dir.path()).is_err());

        // 11. Symlink rejected
        #[cfg(unix)]
        {
            let real_file = dir.path().join("real_rules.toml");
            std::fs::write(&real_file, "version = 1\n").unwrap();
            let rules_file = dir.path().join(".agent-ooo/rules.toml");
            std::fs::remove_file(&rules_file).unwrap();
            std::os::unix::fs::symlink(&real_file, &rules_file).unwrap();
            let err = CustomRuleSet::load_from_workspace(dir.path()).unwrap_err();
            assert!(err.to_string().contains("non-regular file or symlink"));
        }
    }
}
