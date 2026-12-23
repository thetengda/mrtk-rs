//! TOML configuration load/save — fidelity: src/core/mrtk_toml.c loader logic and
//! src/pos/mrtk_options.c saveopts/conf machinery. the embedded parser covers the
//! TOML subset the config files use (tables, dotted keys, scalars, arrays).

use crate::legacy::{find_entry, get_target, set_target, SysOpts};
use crate::toml_tables::{TOML_ALIAS, TOML_APP_SECTIONS, TOML_MAPPING};

/// one parsed value — the scalar/array subset of TOML the config format uses
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Str(String),
    Int(i64),
    Dbl(f64),
    Bool(bool),
    Arr(Vec<Val>),
}

impl Val {
    /// fidelity: toml_val_to_str — string verbatim, bool as on/off, int/double
    /// numeric, arrays joined comma-separated with %.0f for numeric elements
    pub fn to_opt_string(&self) -> String {
        match self {
            Val::Str(s) => s.clone(),
            Val::Bool(b) => if *b { "on" } else { "off" }.to_string(),
            Val::Int(i) => i.to_string(),
            Val::Dbl(d) => format!("{:.15}", d)
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string(),
            Val::Arr(items) => items
                .iter()
                .map(|v| match v {
                    Val::Str(s) => s.clone(),
                    Val::Int(i) => i.to_string(),
                    Val::Dbl(d) => format!("{:.0}", d),
                    Val::Bool(b) => {
                        if *b {
                            "on".to_string()
                        } else {
                            "off".to_string()
                        }
                    }
                    Val::Arr(_) => String::new(),
                })
                .collect::<Vec<_>>()
                .join(","),
        }
    }
}

/// parsed document: nested sections — fidelity: tomlc99 table tree
#[derive(Default, Debug)]
pub struct Doc {
    pub root: std::collections::BTreeMap<String, Node>,
}

#[derive(Debug)]
pub enum Node {
    Key(Val),
    Table(std::collections::BTreeMap<String, Node>),
}

impl Doc {
    pub fn table<'a>(&'a self, path: &str) -> Option<&'a std::collections::BTreeMap<String, Node>> {
        let mut cur = &self.root;
        for part in path.split('.') {
            match cur.get(part) {
                Some(Node::Table(t)) => cur = t,
                _ => return None,
            }
        }
        Some(cur)
    }
    pub fn val(&self, section: &str, key: &str) -> Option<&Val> {
        let t = self.table(section)?;
        match t.get(key) {
            Some(Node::Key(v)) => Some(v),
            _ => None,
        }
    }
    pub fn key_exists(&self, section: &str, key: &str) -> bool {
        self.table(section).is_some_and(|t| t.contains_key(key))
    }
}

/// minimal TOML subset parser — sections [a.b], key = value, arrays, comments.
/// fidelity: not the full spec; covers the grammar mrtklib config files use.
pub fn parse(text: &str) -> Result<Doc, String> {
    let mut doc = Doc::default();
    let mut cur_path: Vec<String> = Vec::new();
    for raw in text.lines() {
        let line = strip_comment(raw).trim().to_string();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            let inner = line.trim_start_matches('[').trim_end_matches(']').trim();
            cur_path = inner.split('.').map(|s| s.trim().to_string()).collect();
            // create nested tables
            let mut cur = &mut doc.root;
            for part in &cur_path {
                cur = match cur
                    .entry(part.clone())
                    .or_insert_with(|| Node::Table(Default::default()))
                {
                    Node::Table(t) => t,
                    other => {
                        *other = Node::Table(Default::default());
                        match other {
                            Node::Table(t) => t,
                            _ => unreachable!(),
                        }
                    }
                };
            }
            continue;
        }
        let Some(eq) = line.find('=') else {
            return Err(format!("no '=' in line: {}", line));
        };
        let key = line[..eq].trim().to_string();
        let vstr = line[eq + 1..].trim();
        let val = parse_value(vstr).map_err(|e| format!("{}: {}", key, e))?;
        // insert into current table path
        let mut cur = &mut doc.root;
        for part in &cur_path {
            cur = match cur
                .entry(part.clone())
                .or_insert_with(|| Node::Table(Default::default()))
            {
                Node::Table(t) => t,
                _ => return Err("path conflict".into()),
            };
        }
        cur.insert(key, Node::Key(val));
    }
    Ok(doc)
}

fn strip_comment(line: &str) -> String {
    // '#' starts a comment unless inside a string
    let mut out = String::new();
    let mut in_str = false;
    for c in line.chars() {
        if c == '"' {
            in_str = !in_str;
        }
        if c == '#' && !in_str {
            break;
        }
        out.push(c);
    }
    out
}

fn parse_value(s: &str) -> Result<Val, String> {
    let s = s.trim();
    if s.starts_with('"') {
        return Ok(Val::Str(s.trim_matches('"').to_string()));
    }
    if s == "true" {
        return Ok(Val::Bool(true));
    }
    if s == "false" {
        return Ok(Val::Bool(false));
    }
    if s.starts_with('[') {
        let inner = s.trim_start_matches('[').trim_end_matches(']');
        let mut items = Vec::new();
        for part in split_array(inner) {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            items.push(parse_value(p)?);
        }
        return Ok(Val::Arr(items));
    }
    if let Ok(i) = s.parse::<i64>() {
        return Ok(Val::Int(i));
    }
    if let Ok(d) = s.parse::<f64>() {
        return Ok(Val::Dbl(d));
    }
    Err(format!("unparseable value: {}", s))
}

fn split_array(inner: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_str = false;
    for c in inner.chars() {
        if c == '"' {
            in_str = !in_str;
        }
        if c == ',' && !in_str {
            out.push(cur.clone());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

/// constellation name → system bit — fidelity: navsys_str2mask
pub fn navsys_str2mask(name: &str) -> i32 {
    const TBL: &[(&str, i32)] = &[
        ("gps", 0x01),
        ("g", 0x01),
        ("sbas", 0x02),
        ("s", 0x02),
        ("glonass", 0x04),
        ("glo", 0x04),
        ("r", 0x04),
        ("galileo", 0x08),
        ("gal", 0x08),
        ("e", 0x08),
        ("qzss", 0x10),
        ("qzs", 0x10),
        ("j", 0x10),
        ("beidou", 0x20),
        ("bds", 0x20),
        ("cmp", 0x20),
        ("c", 0x20),
        ("navic", 0x40),
        ("irnss", 0x40),
        ("irn", 0x40),
        ("i", 0x40),
    ];
    let lname = name.to_lowercase();
    for (s, m) in TBL {
        if *s == lname {
            return *m;
        }
    }
    0
}

/// outcome of a load — warnings the C side prints to stderr are collected here so
/// callers choose the channel; the test asserts their exact wording
#[derive(Default)]
pub struct LoadOutcome {
    pub count: usize,
    pub warnings: Vec<String>,
    pub ok: bool,
}

/// fidelity: loadopts_toml — mapping walk, alias walk with deprecation semantics,
/// special string-list keys, fingerprint-deduplicated unknown-key sweep
pub fn loadopts_toml_str(
    text: &str,
    sys: &mut SysOpts,
    sweep_state: &mut Option<String>,
) -> LoadOutcome {
    let mut out = LoadOutcome::default();
    let doc = match parse(text) {
        Ok(d) => d,
        Err(e) => {
            out.warnings.push(format!("TOML parse error: {}", e));
            return out;
        }
    };
    out.ok = true;
    // mapping walk
    for (section, key, legacy) in TOML_MAPPING {
        let Some(v) = doc.val(section, key) else {
            continue;
        };
        let Some(e) = find_entry(legacy) else {
            continue;
        };
        let vs = v.to_opt_string();
        if !set_target(sys, e.target, &vs) {
            out.warnings.push(format!(
                "TOML: invalid value for {}.{} = {} (legacy: {})",
                section, key, vs, legacy
            ));
            continue;
        }
        out.count += 1;
    }
    // alias walk — new location takes precedence
    for (old_sec, old_key, new_sec, new_key, legacy) in TOML_ALIAS {
        let Some(v) = doc.val(old_sec, old_key) else {
            continue;
        };
        let Some(e) = find_entry(legacy) else {
            continue;
        };
        let vs = v.to_opt_string();
        if doc.key_exists(new_sec, new_key) {
            out.warnings.push(format!(
                "TOML: [{}].{} is deprecated and ignored; [{}].{} takes precedence",
                old_sec, old_key, new_sec, new_key
            ));
            continue;
        }
        out.warnings.push(format!(
            "TOML: [{}].{} is deprecated; move it to [{}].{}",
            old_sec, old_key, new_sec, new_key
        ));
        if !set_target(sys, e.target, &vs) {
            out.warnings.push(format!(
                "TOML: invalid value for {}.{} = {} (legacy: {})",
                old_sec, old_key, vs, legacy
            ));
            continue;
        }
        out.count += 1;
    }
    // positioning.systems string list overrides constellations
    if let Some(Val::Arr(items)) = doc.val("positioning", "systems") {
        let mut mask = 0;
        for it in items {
            if let Val::Str(s) = it {
                let m = navsys_str2mask(s);
                if m != 0 {
                    mask |= m;
                } else {
                    out.warnings.push(format!(
                        "TOML: unknown constellation '{}' in positioning.systems",
                        s
                    ));
                }
            }
        }
        sys.prcopt.navsys = mask;
    }
    // positioning.excluded_sats joins space-separated
    if let Some(Val::Arr(items)) = doc.val("positioning", "excluded_sats") {
        let strs: Vec<String> = items
            .iter()
            .filter_map(|v| {
                if let Val::Str(s) = v {
                    Some(s.clone())
                } else {
                    None
                }
            })
            .collect();
        sys.aux.exsats_str = strs.join(" ");
    }
    // unknown-key sweep — fidelity: once per file fingerprint; here keyed on text hash
    let fp = format!("{:x}", text.len()) + &format!("{:x}", fnv(text));
    if sweep_state.as_deref() != Some(&fp) {
        sweep_unknown(&doc, "", &mut out.warnings);
        *sweep_state = Some(fp);
    }
    out
}

fn fnv(s: &str) -> u64 {
    let mut h = 14695981039346656037u64;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

/// fidelity: check_unknown_keys — walk tables, flag keys not in mapping/alias/app-sections
fn sweep_unknown(doc: &Doc, _root: &str, warnings: &mut Vec<String>) {
    fn walk(
        tbl: &std::collections::BTreeMap<String, Node>,
        path: &str,
        warnings: &mut Vec<String>,
    ) {
        for (key, node) in tbl {
            match node {
                Node::Table(sub) => {
                    let subpath = if path.is_empty() {
                        key.clone()
                    } else {
                        format!("{}.{}", path, key)
                    };
                    walk(sub, &subpath, warnings);
                }
                Node::Key(_) => {
                    if !is_known_key(path, key) {
                        warnings.push(format!(
                            "TOML: unknown key [{}].{} (ignored)",
                            if path.is_empty() { "(root)" } else { path },
                            key
                        ));
                    }
                }
            }
        }
    }
    walk(&doc.root, "", warnings);
}

fn is_known_key(section: &str, key: &str) -> bool {
    if TOML_APP_SECTIONS.contains(&section) {
        return true;
    }
    if section == "positioning" && key == "systems" {
        return true;
    }
    for (s, k, _) in TOML_MAPPING {
        if *s == section && *k == key {
            return true;
        }
    }
    for (os, ok, _, _, _) in TOML_ALIAS {
        if *os == section && *ok == key {
            return true;
        }
    }
    false
}

/// fidelity: saveopts_toml — one header per section, keys under the first place of
/// their section, typed formatting (strings/enums quoted)
pub fn saveopts_toml_str(sys: &SysOpts, comment: Option<&str>) -> String {
    saveopts_toml_ext(sys, comment, &[])
}

/// combined-table variant — fidelity: rtkrcv "save x.toml" (#342): the caller's own
/// option table is merged over sysopts; extra entries are (legacy_name, fmt, value)
/// triples resolved through the same TOML path mapping, sections written once
pub fn saveopts_toml_ext(
    sys: &SysOpts,
    comment: Option<&str>,
    extra: &[(&str, i32, String)],
) -> String {
    let mut out = String::from("# MRTKLIB Configuration (TOML v1.0.0)\n");
    if let Some(c) = comment {
        out.push_str(&format!("# {}\n", c));
    }
    out.push('\n');
    let mut written_sections: Vec<&str> = Vec::new();
    let mut nsec = 0;
    for (i, (section, key, legacy)) in TOML_MAPPING.iter().enumerate() {
        if written_sections.contains(section) {
            continue;
        }
        // first occurrence of this section — write header then all keys of the section
        written_sections.push(section);
        let mut header = false;
        for (s2, k2, l2) in &TOML_MAPPING[i..] {
            if s2 != section {
                continue;
            }
            let (fmt, owned_val);
            let val: String;
            if let Some(e) = find_entry(l2) {
                fmt = e.fmt;
                val = get_target(sys, e.target);
            } else if let Some(x) = extra.iter().find(|x| x.0 == *l2) {
                fmt = x.1;
                val = x.2.clone();
            } else {
                continue;
            }
            owned_val = val;
            let val = owned_val.as_str();
            if !header {
                if nsec > 0 {
                    out.push('\n');
                }
                out.push_str(&format!("[{}]\n", section));
                nsec += 1;
                header = true;
            }
            match fmt {
                2 | 3 => out.push_str(&format!("{:<24} = \"{}\"\n", k2, val)),
                _ => out.push_str(&format!("{:<24} = {}\n", k2, val)),
            }
        }
        let _ = key;
        let _ = legacy;
    }
    out
}
