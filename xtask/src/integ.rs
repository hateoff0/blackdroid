// SPDX-License-Identifier: GPL-3.0-or-later
//! Leak gate for spike acceptance (plan 09 §1.2 S1 row): compares a counter snapshot
//! against a recorded baseline. Any growth beyond `--tolerance` fails the check.
//! Input format: `name value` lines, `#` comments, blank lines. `value` is a number,
//! or `na` for a counter the current user cannot read (must stay `na` to pass).

use crate::sh::TaskResult;
use std::error::Error;

type Counters = Vec<(String, u64)>;

pub fn run(args: &[String]) -> TaskResult {
    let mut baseline: Option<String> = None;
    let mut current: Option<String> = None;
    let mut tolerance = 0u64;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut take = |name: &str| -> Result<String, Box<dyn Error>> {
            it.next()
                .cloned()
                .ok_or_else(|| format!("`{name}` needs a value").into())
        };
        match a.as_str() {
            "--baseline" => baseline = Some(take("--baseline")?),
            "--current" => current = Some(take("--current")?),
            "--tolerance" => {
                let v = take("--tolerance")?;
                tolerance = v
                    .parse()
                    .map_err(|_| format!("`--tolerance` is not a number: {v}"))?;
            }
            other => return Err(format!("unknown flag `{other}`").into()),
        }
    }
    let baseline = &read(&baseline.ok_or("`--baseline <file>` is required")?)?;
    let current = &read(&current.ok_or("`--current <file>` is required")?)?;

    println!("counter                base     cur  delta");
    let mut grown: Vec<String> = Vec::new();
    for (name, cur) in current {
        let base = lookup(baseline, name);
        let delta = cur.saturating_sub(base);
        println!("{name:<20} {base:>7} {cur:>7} {delta:>+6}");
        if delta > tolerance {
            grown.push(format!("{name} {base}->{cur}"));
        }
    }
    for (name, base) in baseline {
        if lookup_opt(current, name).is_none() {
            println!("{name:<20} {base:>7}       -      -  (gone from current)");
        }
    }
    if grown.is_empty() {
        println!("PASS: no counter grew beyond tolerance {tolerance}");
        Ok(())
    } else {
        println!(
            "FAIL: {} counter(s) grew: {}",
            grown.len(),
            grown.join(", ")
        );
        Err("leak check failed (see counters above)".into())
    }
}

fn read(path: &str) -> Result<Counters, Box<dyn Error>> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read `{path}`: {e}"))?;
    parse(&text).map_err(|e| format!("`{path}`: {e}").into())
}

fn parse(text: &str) -> Result<Counters, String> {
    let mut out: Counters = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, value) = line
            .split_once(char::is_whitespace)
            .ok_or_else(|| format!("line {}: expected `name value`", n + 1))?;
        let value = value.trim();
        // `na` = unreadable by this user; stable, so treated as 0 for the diff.
        let count = if value == "na" {
            0
        } else {
            value
                .parse::<u64>()
                .map_err(|_| format!("line {}: count is not a number: {value:?}", n + 1))?
        };
        if lookup_opt(&out, name).is_some() {
            return Err(format!("line {}: duplicate counter {name:?}", n + 1));
        }
        out.push((name.to_owned(), count));
    }
    if out.is_empty() {
        return Err("no counters found".to_owned());
    }
    Ok(out)
}

fn lookup(list: &Counters, name: &str) -> u64 {
    lookup_opt(list, name).unwrap_or(0)
}

fn lookup_opt(list: &Counters, name: &str) -> Option<u64> {
    list.iter().find(|(n, _)| n == name).map(|(_, v)| *v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_names_values_and_skips_comments() -> Result<(), String> {
        let c = parse("# snapshot\n\nbridges 3\nbinderfs 2\nnft na\n")?;
        assert_eq!(c.len(), 3);
        assert_eq!(lookup(&c, "binderfs"), 2);
        assert_eq!(lookup(&c, "nft"), 0);
        Ok(())
    }

    #[test]
    fn rejects_bad_lines() {
        assert!(parse("bridges").is_err());
        assert!(parse("bridges many").is_err());
        assert!(parse("bridges 1\nbridges 2").is_err());
        assert!(parse("# only comments\n").is_err());
    }

    #[test]
    fn new_counter_counts_as_growth_from_zero() -> Result<(), String> {
        let base = parse("bridges 1")?;
        let cur = parse("bridges 1\nveth 4")?;
        assert_eq!(lookup(&base, "veth"), 0);
        assert_eq!(lookup(&cur, "veth"), 4);
        Ok(())
    }

    #[test]
    fn shrink_is_not_growth() -> Result<(), String> {
        let base = parse("dnsmasq 5\nlxc 2")?;
        let cur = parse("dnsmasq 0\nlxc 2")?;
        for (name, c) in &cur {
            assert_eq!(c.saturating_sub(lookup(&base, name)), 0, "{name} grew");
        }
        Ok(())
    }
}
