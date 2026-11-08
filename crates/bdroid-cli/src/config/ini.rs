// SPDX-License-Identifier: GPL-3.0-or-later
//! A section/key editor that preserves comments and unrelated lines.

/// One `key = value` line in a section, preserving every other line.
pub(crate) fn get(text: &str, section: &str, key: &str) -> Option<String> {
    let mut current = "";
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            current = &trimmed[1..trimmed.len() - 1];
            continue;
        }
        if current != section {
            continue;
        }
        if let Some((name, value)) = trimmed.split_once('=')
            && name.trim() == key
        {
            return Some(value.trim().to_owned());
        }
    }
    None
}

pub(crate) fn set(text: &str, section: &str, key: &str, value: &str) -> String {
    let mut out = Vec::new();
    let mut current = "";
    let mut found_section = false;
    let mut wrote = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if current == section && !wrote {
                out.push(format!("{key} = {value}"));
                wrote = true;
            }
            current = &trimmed[1..trimmed.len() - 1];
            found_section |= current == section;
            out.push(line.to_owned());
            continue;
        }
        if current == section
            && !wrote
            && let Some((name, _)) = trimmed.split_once('=')
            && name.trim() == key
        {
            out.push(format!("{key} = {value}"));
            wrote = true;
            continue;
        }
        out.push(line.to_owned());
    }
    if current == section && !wrote {
        out.push(format!("{key} = {value}"));
    }
    if !found_section {
        out.push(format!("[{section}]"));
        out.push(format!("{key} = {value}"));
    }
    let mut text = out.join("\n");
    text.push('\n');
    text
}

pub(crate) fn unset(text: &str, section: &str, key: &str) -> String {
    let mut out = Vec::new();
    let mut current = "";
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            current = &trimmed[1..trimmed.len() - 1];
            out.push(line.to_owned());
            continue;
        }
        if current == section
            && let Some((name, _)) = trimmed.split_once('=')
            && name.trim() == key
        {
            continue;
        }
        out.push(line.to_owned());
    }
    let mut text = out.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_one_key_and_keeps_the_rest() {
        let text = "[waydroid]\nimages_path = /a\n# keep me\n\n[properties]\nro.x = 1\n";
        let edited = set(text, "waydroid", "io_budget", "100");
        assert!(edited.contains("images_path = /a"));
        assert!(edited.contains("# keep me"));
        assert!(edited.contains("io_budget = 100"));
        assert!(edited.contains("[properties]\nro.x = 1"));
        assert_eq!(
            get(&edited, "waydroid", "io_budget").as_deref(),
            Some("100")
        );
        let again = set(&edited, "waydroid", "io_budget", "200");
        assert_eq!(again.matches("io_budget =").count(), 1);
        let cleared = unset(&again, "waydroid", "io_budget");
        assert!(!cleared.contains("io_budget"));
        assert!(cleared.contains("images_path = /a"));
    }

    #[test]
    fn adds_a_missing_section() {
        let text = "[other]\nx = 1\n";
        let set = set(text, "access", "uids", "[1000]");
        assert!(set.contains("[other]\nx = 1"));
        assert!(set.contains("[access]\nuids = [1000]"));
    }
}
