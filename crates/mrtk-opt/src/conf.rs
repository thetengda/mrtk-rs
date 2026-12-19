//! legacy .conf load/save — fidelity: mrtk_options.c loadopts/saveopts non-TOML path:
//! key=value lines, pos2-rejphase input-only aliasing, extension dispatch.

use crate::legacy::{find_entry, get_target, set_target, SysOpts};
use crate::toml::{loadopts_toml_str, saveopts_toml_str, LoadOutcome};

/// fidelity: loadopts — extension dispatch (.toml → TOML loader), else key=value
/// lines with the input-only pos2-rejphase → pos2-rejionno rename (#563)
pub fn loadopts_str(
    text: &str,
    is_toml: bool,
    sys: &mut SysOpts,
    sweep: &mut Option<String>,
) -> LoadOutcome {
    if is_toml {
        return loadopts_toml_str(text, sys, sweep);
    }
    let mut out = LoadOutcome {
        ok: true,
        ..Default::default()
    };
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(eq) = line.find('=') else {
            out.warnings
                .push(format!("invalid option {} (line {})", line, n + 1));
            continue;
        };
        let mut name = line[..eq].trim().to_string();
        let val = line[eq + 1..].trim_start().to_string();
        // input-only legacy names: read, never written back by saveopts (#563)
        if name == "pos2-rejphase" {
            name = "pos2-rejionno".to_string();
        }
        let Some(e) = find_entry(&name) else { continue };
        if !set_target(sys, e.target, &val) {
            out.warnings
                .push(format!("invalid option value {} (line {})", name, n + 1));
            continue;
        }
        out.count += 1;
    }
    out
}

/// fidelity: saveopts — TOML append rejected (#342); conf writes every entry as
/// name=value with the pos2-rejphase entry never emitted (input-only)
pub fn saveopts_str(
    sys: &SysOpts,
    is_toml: bool,
    append: bool,
    comment: Option<&str>,
) -> Option<String> {
    if is_toml {
        if append {
            return None; // TOML append unsupported — report error
        }
        return Some(saveopts_toml_str(sys, comment));
    }
    let mut out = String::new();
    if let Some(c) = comment {
        out.push_str(&format!("# {}\n\n", c));
    }
    for e in crate::legacy::SYSOPTS {
        // fidelity: pos2-rejphase is read-only — a saved conf must not carry a second
        // copy of the phase threshold that would override an edited pos2-rejionno
        if e.name == "pos2-rejphase" {
            continue;
        }
        let val = get_target(sys, e.target);
        // conf format: name left-justified to 24 chars + value (opt2buf)
        out.push_str(&format!("{:<24}={}\n", e.name, val));
    }
    Some(out)
}
