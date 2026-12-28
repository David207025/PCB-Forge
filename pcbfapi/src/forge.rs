//! Forge engine — file resolution, asset export, and PDF generation.
//!
//! This is the core module of the PCB Forge API. It provides:
//!
//! - **Directory helpers** — canonical paths for the `~/.pcb-forge/` directory
//!   tree (cache, schemas, template sources and generated schemas).
//! - **KiCad CLI discovery** — locates `kicad-cli` on the host system across
//!   macOS, Windows, and Linux.
//! - **Asset resolution** — converts project paths (`.kicad_sch`, `.kicad_pcb`,
//!   `.md`, images) into relative paths, running KiCad exports to SVG as needed
//!   and caching the results to avoid redundant re-exports.
//! - **SVG post-processing** — removes background rectangles and recomputes
//!   tight viewBox bounds for cleaner embedded images.
//! - **Typst compilation** — builds the script that drives the in-memory Typst
//!   engine and produces per-page and full-project PDFs.
//! - **Schema generation** — produces JSON Schema files used by IDEs for
//!   `meta.json` and project JSON validation.

use crate::definitions::{InMemoryWorld, PageConfig, ProjectConfig, Template};
use pulldown_cmark::{CowStr, Event, Parser, Tag};
use pulldown_cmark_to_cmark::cmark;
use schemars::schema_for;
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

// ─────────────────────────────────────────────────────────────────────────────
// Path & Typst string utilities
// ─────────────────────────────────────────────────────────────────────────────

/// Helper to convert a path to a relative path string with respect to `base_dir` if possible.
pub fn make_relative_path(path: &Path, base_dir: &Path) -> String {
    path.strip_prefix(base_dir)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| path.to_string_lossy().to_string())
}

/// Escapes a Rust string for safe embedding inside a Typst string literal.
fn escape_typst_string(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

/// Recursively converts a [`serde_json::Value`] into a Typst expression literal.
pub fn json_to_typst(val: &serde_json::Value) -> String {
    match val {
        serde_json::Value::Null => "none".to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => format!("\"{}\"", escape_typst_string(s)),
        serde_json::Value::Array(arr) => {
            if arr.is_empty() {
                "()".to_string()
            } else {
                let items: Vec<String> = arr.iter().map(json_to_typst).collect();
                if items.len() == 1 {
                    format!("({},)", items[0])
                } else {
                    format!("({})", items.join(", "))
                }
            }
        }
        serde_json::Value::Object(obj) => {
            if obj.is_empty() {
                "(:)".to_string()
            } else {
                let pairs: Vec<String> = obj
                    .iter()
                    .map(|(k, v)| {
                        let val_str = if k == "size" && v.is_string() {
                            format!(
                                "\"{}\"",
                                escape_typst_string(&v.as_str().unwrap().to_lowercase())
                            )
                        } else {
                            json_to_typst(v)
                        };
                        format!("\"{}\": {}", escape_typst_string(k), val_str)
                    })
                    .collect();
                format!("({})", pairs.join(", "))
            }
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Directory helpers
// ─────────────────────────────────────────────────────────────────────────────

/// Returns the root `~/.pcb-forge/` directory path.
pub fn get_home_dir() -> PathBuf {
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_string());

    Path::new(&home).join(".pcb-forge")
}

/// Returns `~/.pcb-forge/cache/`, creating it if it does not exist.
pub fn get_cache_dir() -> PathBuf {
    let path = get_home_dir().join("cache");
    if !path.exists() {
        let _ = fs::create_dir_all(&path);
    }
    path
}

/// Returns `~/.pcb-forge/schemas/`, creating it if it does not exist.
pub fn get_schemas_dir() -> PathBuf {
    let path = get_home_dir().join("schemas");
    if !path.exists() {
        let _ = fs::create_dir_all(&path);
    }
    path
}

/// Returns `~/.pcb-forge/templates/src/`, creating it if it does not exist.
pub fn get_templates_src_dir() -> PathBuf {
    let path = get_home_dir().join("templates").join("src");
    if !path.exists() {
        let _ = fs::create_dir_all(&path);
    }
    path
}

/// Returns `~/.pcb-forge/templates/generated/`, creating it if it does not exist.
pub fn get_templates_generated_dir() -> PathBuf {
    let path = get_home_dir().join("templates").join("generated");
    if !path.exists() {
        let _ = fs::create_dir_all(&path);
    }
    path
}

// ─────────────────────────────────────────────────────────────────────────────
// KiCad CLI discovery
// ─────────────────────────────────────────────────────────────────────────────

/// Discovers the absolute path to the `kicad-cli` executable.
pub fn get_kicad_cli_path() -> Result<PathBuf, String> {
    if let Some(path) = crate::access::detect_kicad_cli() {
        return Ok(path);
    }

    // Attempt to prompt and ask for access / locate application
    let report = crate::access::prompt_and_request_access();
    if let Some(ref path_str) = report.kicad_cli_path {
        let p = PathBuf::from(path_str);
        if p.exists() {
            return Ok(p);
        }
    }

    Err(
    "kicad-cli binary could not be found. Please install KiCad or use 'pcbfapi check-access' to grant permissions."
      .to_string(),
  )
}

// ─────────────────────────────────────────────────────────────────────────────
// SVG attribute parsing helpers
// ─────────────────────────────────────────────────────────────────────────────

fn extract_attr_str(tag: &str, attr_name: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let name_bytes = attr_name.as_bytes();
    let mut i = 0;

    while i + name_bytes.len() < bytes.len() {
        let pos = tag[i..].find(attr_name)?;
        let abs = i + pos;

        // Require start-of-string or whitespace before attribute name so e.g.
        // "d" never matches "id", "x" never matches "rx"/"cx", "y" never matches "ry"/"cy".
        let prev_ok = abs == 0 || bytes[abs - 1].is_ascii_whitespace();
        let after = abs + name_bytes.len();
        if prev_ok && after < bytes.len() && bytes[after] == b'=' {
            let val_part = &tag[after + 1..];
            if let Some(rest) = val_part.strip_prefix('"') {
                if let Some(end) = rest.find('"') {
                    return Some(rest[..end].to_string());
                }
            } else if let Some(rest) = val_part.strip_prefix('\'') {
                if let Some(end) = rest.find('\'') {
                    return Some(rest[..end].to_string());
                }
            }
            return None;
        }

        i = abs + 1;
    }

    None
}

fn extract_attr_num(tag: &str, attr_name: &str) -> Option<f64> {
    let s = extract_attr_str(tag, attr_name)?;
    let nums = extract_numbers(&s);
    nums.into_iter().next()
}

fn extract_numbers(s: &str) -> Vec<f64> {
    let mut nums = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        if !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+') {
            i += 1;
            continue;
        }

        let start = i;
        let mut has_dot = c == '.';
        i += 1;

        while i < chars.len() {
            let ch = chars[i];
            if ch.is_ascii_digit() {
                i += 1;
            } else if ch == '.' && !has_dot {
                has_dot = true;
                i += 1;
            } else if (ch == 'e' || ch == 'E') && i + 1 < chars.len() {
                let next = chars[i + 1];
                if next.is_ascii_digit() {
                    i += 2;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                } else if (next == '+' || next == '-')
                    && i + 2 < chars.len()
                    && chars[i + 2].is_ascii_digit()
                {
                    i += 3;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                break;
            } else {
                break;
            }
        }

        let token: String = chars[start..i].iter().collect();
        if let Ok(n) = token.parse::<f64>() {
            nums.push(n);
        }
    }

    nums
}

/// Tokenizes an SVG path `d` attribute into commands and numbers, visiting each
/// actual geometric point without misaligning X/Y on `A`, `H`, `V`, or relative commands.
fn visit_svg_path_points<F>(d: &str, mut visit: F)
where
    F: FnMut(f64, f64),
{
    let chars: Vec<char> = d.chars().collect();
    let mut i = 0;
    let mut cmd: Option<char> = None;
    let mut cur_x = 0.0_f64;
    let mut cur_y = 0.0_f64;
    let mut start_x = 0.0_f64;
    let mut start_y = 0.0_f64;

    let read_number = |chars: &[char], idx: &mut usize| -> Option<f64> {
        while *idx < chars.len() {
            let c = chars[*idx];
            if c.is_ascii_whitespace() || c == ',' {
                *idx += 1;
            } else {
                break;
            }
        }
        if *idx >= chars.len() {
            return None;
        }
        let c = chars[*idx];
        if !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+') {
            return None;
        }

        let start = *idx;
        let mut has_dot = c == '.';
        *idx += 1;

        while *idx < chars.len() {
            let ch = chars[*idx];
            if ch.is_ascii_digit() {
                *idx += 1;
            } else if ch == '.' && !has_dot {
                has_dot = true;
                *idx += 1;
            } else if (ch == 'e' || ch == 'E') && *idx + 1 < chars.len() {
                let next = chars[*idx + 1];
                if next.is_ascii_digit() {
                    *idx += 2;
                    while *idx < chars.len() && chars[*idx].is_ascii_digit() {
                        *idx += 1;
                    }
                } else if (next == '+' || next == '-')
                    && *idx + 2 < chars.len()
                    && chars[*idx + 2].is_ascii_digit()
                {
                    *idx += 3;
                    while *idx < chars.len() && chars[*idx].is_ascii_digit() {
                        *idx += 1;
                    }
                }
                break;
            } else {
                break;
            }
        }

        let token: String = chars[start..*idx].iter().collect();
        token.parse::<f64>().ok()
    };

    while i < chars.len() {
        while i < chars.len() && (chars[i].is_ascii_whitespace() || chars[i] == ',') {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }

        if chars[i].is_ascii_alphabetic() {
            cmd = Some(chars[i]);
            i += 1;
        }

        let active_cmd = match cmd {
            Some(c) => c,
            None => break,
        };

        match active_cmd {
            'M' | 'm' => {
                let (Some(x), Some(y)) = (read_number(&chars, &mut i), read_number(&chars, &mut i))
                else {
                    break;
                };
                if active_cmd == 'm' {
                    cur_x += x;
                    cur_y += y;
                } else {
                    cur_x = x;
                    cur_y = y;
                }
                start_x = cur_x;
                start_y = cur_y;
                visit(cur_x, cur_y);
                // Implicit subsequent coordinate pairs are treated as L / l
                cmd = Some(if active_cmd == 'm' { 'l' } else { 'L' });
            }
            'L' | 'l' | 'T' | 't' => {
                let (Some(x), Some(y)) = (read_number(&chars, &mut i), read_number(&chars, &mut i))
                else {
                    break;
                };
                if active_cmd.is_ascii_lowercase() {
                    cur_x += x;
                    cur_y += y;
                } else {
                    cur_x = x;
                    cur_y = y;
                }
                visit(cur_x, cur_y);
            }
            'H' | 'h' => {
                let Some(x) = read_number(&chars, &mut i) else {
                    break;
                };
                if active_cmd == 'h' {
                    cur_x += x;
                } else {
                    cur_x = x;
                }
                visit(cur_x, cur_y);
            }
            'V' | 'v' => {
                let Some(y) = read_number(&chars, &mut i) else {
                    break;
                };
                if active_cmd == 'v' {
                    cur_y += y;
                } else {
                    cur_y = y;
                }
                visit(cur_x, cur_y);
            }
            'C' | 'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    read_number(&chars, &mut i),
                    read_number(&chars, &mut i),
                    read_number(&chars, &mut i),
                    read_number(&chars, &mut i),
                    read_number(&chars, &mut i),
                    read_number(&chars, &mut i),
                ) else {
                    break;
                };
                if active_cmd == 'c' {
                    visit(cur_x + x1, cur_y + y1);
                    visit(cur_x + x2, cur_y + y2);
                    cur_x += x;
                    cur_y += y;
                } else {
                    visit(x1, y1);
                    visit(x2, y2);
                    cur_x = x;
                    cur_y = y;
                }
                visit(cur_x, cur_y);
            }
            'S' | 's' | 'Q' | 'q' => {
                let (Some(x1), Some(y1), Some(x), Some(y)) = (
                    read_number(&chars, &mut i),
                    read_number(&chars, &mut i),
                    read_number(&chars, &mut i),
                    read_number(&chars, &mut i),
                ) else {
                    break;
                };
                if active_cmd.is_ascii_lowercase() {
                    visit(cur_x + x1, cur_y + y1);
                    cur_x += x;
                    cur_y += y;
                } else {
                    visit(x1, y1);
                    cur_x = x;
                    cur_y = y;
                }
                visit(cur_x, cur_y);
            }
            'A' | 'a' => {
                // Arc has 7 parameters: rx ry x-axis-rotation large-arc-flag sweep-flag x y.
                // Only (x, y) is the endpoint coordinate; ignoring rx/ry/flags prevents
                // bogus (0, 0) bounds and avoids shifting X/Y on subsequent commands.
                let (
                    Some(_rx),
                    Some(_ry),
                    Some(_rot),
                    Some(_large_arc),
                    Some(_sweep),
                    Some(x),
                    Some(y),
                ) = (
                    read_number(&chars, &mut i),
                    read_number(&chars, &mut i),
                    read_number(&chars, &mut i),
                    read_number(&chars, &mut i),
                    read_number(&chars, &mut i),
                    read_number(&chars, &mut i),
                    read_number(&chars, &mut i),
                )
                else {
                    break;
                };
                if active_cmd == 'a' {
                    cur_x += x;
                    cur_y += y;
                } else {
                    cur_x = x;
                    cur_y = y;
                }
                visit(cur_x, cur_y);
            }
            'Z' | 'z' => {
                cur_x = start_x;
                cur_y = start_y;
                cmd = None;
            }
            _ => {
                break;
            }
        }
    }
}

fn parse_svg_viewbox(svg: &str) -> Option<(f64, f64, f64, f64)> {
    if let Some(svg_tag) = svg
        .split('<')
        .find(|t| t.starts_with("svg") || t.starts_with("SVG"))
    {
        if let Some(vb_str) = extract_attr_str(svg_tag, "viewBox") {
            let nums = extract_numbers(&vb_str);
            if nums.len() == 4 {
                return Some((nums[0], nums[1], nums[2], nums[3]));
            }
        }
    }
    None
}

// ─────────────────────────────────────────────────────────────────────────────
// SVG post-processing
// ─────────────────────────────────────────────────────────────────────────────

pub fn trim_svg_whitespace(svg_path: &Path) -> Result<(), String> {
    let raw_content = fs::read_to_string(svg_path)
        .map_err(|e| format!("Failed to read SVG {:?}: {}", svg_path, e))?;

    let orig_vb = parse_svg_viewbox(&raw_content);
    let (orig_w, orig_h) = orig_vb.map(|(_, _, w, h)| (w, h)).unwrap_or((0.0, 0.0));

    let mut content = String::with_capacity(raw_content.len());
    let mut pos = 0;
    while let Some(start) = raw_content[pos..].find("<rect") {
        let abs_start = pos + start;
        content.push_str(&raw_content[pos..abs_start]);

        if let Some(end) = raw_content[abs_start..].find('>') {
            let abs_end = abs_start + end + 1;
            let tag = &raw_content[abs_start..abs_end];

            let is_percent_bg = tag.contains("width=\"100%\"") || tag.contains("width='100%'");
            let w = extract_attr_num(tag, "width").unwrap_or(0.0);
            let h = extract_attr_num(tag, "height").unwrap_or(0.0);
            let is_canvas_bg =
                orig_w > 0.0 && (w - orig_w).abs() < 10.0 && (h - orig_h).abs() < 10.0;

            if is_percent_bg || is_canvas_bg {
                pos = abs_end;
                continue;
            }

            content.push_str(tag);
            pos = abs_end;
        } else {
            content.push_str(&raw_content[abs_start..]);
            pos = raw_content.len();
        }
    }
    content.push_str(&raw_content[pos..]);

    let mut min_x = f64::MAX;
    let mut min_y = f64::MAX;
    let mut max_x = f64::MIN;
    let mut max_y = f64::MIN;
    let mut count = 0;

    for tag in content.split('<') {
        let tag = tag.trim();
        if tag.is_empty() || tag.starts_with('?') || tag.starts_with('!') || tag.starts_with('/') {
            continue;
        }

        let tag_name = tag.split_whitespace().next().unwrap_or("").to_lowercase();
        if tag_name.starts_with("svg") {
            continue;
        }

        let mut update = |x: f64, y: f64| {
            if x.is_finite() && y.is_finite() {
                if x < min_x {
                    min_x = x;
                }
                if x > max_x {
                    max_x = x;
                }
                if y < min_y {
                    min_y = y;
                }
                if y > max_y {
                    max_y = y;
                }
                count += 1;
            }
        };

        if let Some(d_str) = extract_attr_str(tag, "d") {
            visit_svg_path_points(&d_str, &mut update);
        }

        if let Some(pts_str) = extract_attr_str(tag, "points") {
            let nums = extract_numbers(&pts_str);
            for chunk in nums.chunks(2) {
                if chunk.len() == 2 {
                    update(chunk[0], chunk[1]);
                }
            }
        }

        if let (Some(x), Some(y)) = (extract_attr_num(tag, "x"), extract_attr_num(tag, "y")) {
            let w = extract_attr_num(tag, "width").unwrap_or(0.0);
            let h = extract_attr_num(tag, "height").unwrap_or(0.0);
            update(x, y);
            if w > 0.0 || h > 0.0 {
                update(x + w, y + h);
            }
        }

        if let (Some(x1), Some(y1)) = (extract_attr_num(tag, "x1"), extract_attr_num(tag, "y1")) {
            update(x1, y1);
            if let (Some(x2), Some(y2)) = (extract_attr_num(tag, "x2"), extract_attr_num(tag, "y2"))
            {
                update(x2, y2);
            }
        }

        if let (Some(cx), Some(cy)) = (extract_attr_num(tag, "cx"), extract_attr_num(tag, "cy")) {
            let r = extract_attr_num(tag, "r").unwrap_or(0.0);
            update(cx - r, cy - r);
            update(cx + r, cy + r);
        }
    }

    if count > 0 && min_x < max_x && min_y < max_y {
        let width = max_x - min_x;
        let height = max_y - min_y;

        if width > 0.0 && height > 0.0 {
            let margin = 2.0;
            let new_min_x = min_x - margin;
            let new_min_y = min_y - margin;
            let new_width = width + (margin * 2.0);
            let new_height = height + (margin * 2.0);

            let new_vb = format!(
                "{:.2} {:.2} {:.2} {:.2}",
                new_min_x, new_min_y, new_width, new_height
            );

            if let Some(start) = content.find("viewBox=\"") {
                if let Some(end) = content[start + 9..].find('"') {
                    content.replace_range(start + 9..start + 9 + end, &new_vb);
                }
            } else if let Some(start) = content.find("viewBox='") {
                if let Some(end) = content[start + 9..].find('\'') {
                    content.replace_range(start + 9..start + 9 + end, &new_vb);
                }
            } else if let Some(pos) = content.find("<svg") {
                if let Some(rel_end) = content[pos..].find('>') {
                    content.insert_str(pos + rel_end, &format!(" viewBox=\"{}\"", new_vb));
                }
            }
        }
    }

    fs::write(svg_path, content)
        .map_err(|e| format!("Failed to write cleaned SVG {:?}: {}", svg_path, e))?;

    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// Path resolution helpers
// ─────────────────────────────────────────────────────────────────────────────

/// Resolves a raw path string into a relative path string relative to `base_dir`.
pub fn resolve_project_path(raw_path_str: &str, base_dir: &Path) -> String {
    if raw_path_str.trim().is_empty() {
        return "".to_string();
    }

    let (file_path_str, layers_option) = match raw_path_str.split_once(';') {
        Some((p, l)) => (p.trim(), Some(l.trim())),
        None => (raw_path_str.trim(), None),
    };

    let p = Path::new(file_path_str);
    let resolved_file_path = if p.is_absolute() {
        p.to_path_buf()
    } else {
        base_dir.join(p)
    };

    let canonical = resolved_file_path
        .canonicalize()
        .unwrap_or(resolved_file_path);
    let final_str = canonical.to_string_lossy().to_string();

    if let Some(layers) = layers_option {
        format!("{};{}", final_str, layers)
    } else {
        final_str
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Content asset resolution
// ─────────────────────────────────────────────────────────────────────────────

pub fn resolve_content_asset_with_dir(
    raw_path_str: &str,
    extra_args: &[String],
    custom_out_dir: Option<&Path>,
) -> Result<String, String> {
    if raw_path_str.trim().is_empty() {
        return Ok("".to_string());
    }

    let (file_path_str, layers_option) = match raw_path_str.split_once(';') {
        Some((p, l)) => (p.trim(), Some(l.trim())),
        None => (raw_path_str.trim(), None),
    };

    let input_path = Path::new(file_path_str);
    if !input_path.exists() {
        return Err(format!("Source file does not exist: {}", file_path_str));
    }

    let extension = input_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    let out_dir = custom_out_dir
        .map(PathBuf::from)
        .unwrap_or_else(get_cache_dir);
    let out_dir = out_dir.canonicalize().unwrap_or(out_dir);

    let file_stem = input_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("export");

    let metadata = fs::metadata(input_path)
        .map_err(|e| format!("Failed to read metadata for {}: {}", file_path_str, e))?;
    let modified_time = metadata
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();

    match extension.as_str() {
        "svg" | "png" | "jpg" | "jpeg" | "csv" | "json" => {
            let canonical = input_path.canonicalize().map_err(|e| e.to_string())?;
            Ok(make_relative_path(&canonical, &out_dir))
        }
        "md" => {
            let md_raw = fs::read_to_string(input_path).map_err(|e| e.to_string())?;
            let processed_md =
                preprocess_markdown_and_copy_dependencies(&md_raw, input_path, &out_dir);
            let cached_md_name = format!("{}_{}.md", file_stem, modified_time);
            let cached_md_path = out_dir.join(&cached_md_name);
            fs::write(&cached_md_path, processed_md).map_err(|e| e.to_string())?;
            let canonical = cached_md_path.canonicalize().unwrap_or(cached_md_path);
            Ok(make_relative_path(&canonical, &out_dir))
        }
        "kicad_pcb" => {
            let layers = layers_option.unwrap_or("Edge.Cuts");
            let layers_slug = layers.replace(['/', '\\', ' ', ':', ';', ','], "_");
            let cached_svg_name = format!("{}_{}_{}.svg", file_stem, modified_time, layers_slug);
            let cached_svg_path = out_dir.join(&cached_svg_name);

            if !cached_svg_path.exists() {
                let kicad_cli = get_kicad_cli_path()?;
                let mut cmd = Command::new(&kicad_cli);
                cmd.args([
                    "pcb",
                    "export",
                    "svg",
                    "--mode-single",
                    "--exclude-drawing-sheet",
                    "--page-size-mode",
                    "2",
                    "--layers",
                    layers,
                    "--output",
                    cached_svg_path.to_str().unwrap(),
                    input_path.to_str().unwrap(),
                ]);
                cmd.args(extra_args);
                crate::access::configure_kicad_command(&mut cmd);

                let mut output = cmd.output().map_err(|e| e.to_string())?;

                if !output.status.success() {
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    if stderr.contains("Operation not permitted")
                        || stderr.contains("Permission denied")
                    {
                        // Prompt user for access and retry once
                        let _ = crate::access::prompt_and_request_access();
                        let mut retry_cmd = Command::new(&kicad_cli);
                        retry_cmd.args([
                            "pcb",
                            "export",
                            "svg",
                            "--mode-single",
                            "--exclude-drawing-sheet",
                            "--page-size-mode",
                            "2",
                            "--layers",
                            layers,
                            "--output",
                            cached_svg_path.to_str().unwrap(),
                            input_path.to_str().unwrap(),
                        ]);
                        retry_cmd.args(extra_args);
                        crate::access::configure_kicad_command(&mut retry_cmd);
                        output = retry_cmd.output().map_err(|e| e.to_string())?;
                    }
                }

                if !output.status.success() {
                    return Err(format!(
                        "kicad-cli PCB export failed: {}",
                        String::from_utf8_lossy(&output.stderr)
                    ));
                }
                trim_svg_whitespace(&cached_svg_path)?;
            }
            let canonical = cached_svg_path.canonicalize().unwrap_or(cached_svg_path);
            Ok(make_relative_path(&canonical, &out_dir))
        }
        "kicad_sch" => {
            let cached_svg_name = format!("{}_{}.svg", file_stem, modified_time);
            let cached_svg_path = out_dir.join(&cached_svg_name);

            if !cached_svg_path.exists() {
                let kicad_cli = get_kicad_cli_path()?;
                let temp_sch_dir = out_dir.join(format!("sch_tmp_{}_{}", file_stem, modified_time));
                let _ = fs::remove_dir_all(&temp_sch_dir);
                fs::create_dir_all(&temp_sch_dir).map_err(|e| {
                    format!("Failed to create temporary schematic export dir: {}", e)
                })?;

                let run_sch_export = |prompt_on_err: bool| -> Result<(), String> {
                    let mut cmd = Command::new(&kicad_cli);
                    cmd.args([
                        "sch",
                        "export",
                        "svg",
                        "--exclude-drawing-sheet",
                        "--no-background-color",
                        "--pages",
                        "1",
                        "--output",
                        temp_sch_dir.to_str().unwrap(),
                        input_path.to_str().unwrap(),
                    ]);
                    cmd.args(extra_args);
                    crate::access::configure_kicad_command(&mut cmd);

                    let mut output = cmd.output().map_err(|e| e.to_string())?;
                    if !output.status.success() && prompt_on_err {
                        let stderr = String::from_utf8_lossy(&output.stderr);
                        if stderr.contains("Operation not permitted")
                            || stderr.contains("Permission denied")
                        {
                            let _ = crate::access::prompt_and_request_access();
                            let mut retry_cmd = Command::new(&kicad_cli);
                            retry_cmd.args([
                                "sch",
                                "export",
                                "svg",
                                "--exclude-drawing-sheet",
                                "--no-background-color",
                                "--pages",
                                "1",
                                "--output",
                                temp_sch_dir.to_str().unwrap(),
                                input_path.to_str().unwrap(),
                            ]);
                            retry_cmd.args(extra_args);
                            crate::access::configure_kicad_command(&mut retry_cmd);
                            output = retry_cmd.output().map_err(|e| e.to_string())?;
                        }
                    }

                    if !output.status.success() {
                        return Err(format!(
                            "kicad-cli SCH export failed: {}",
                            String::from_utf8_lossy(&output.stderr)
                        ));
                    }
                    Ok(())
                };

                if let Err(e) = run_sch_export(true) {
                    let _ = fs::remove_dir_all(&temp_sch_dir);
                    return Err(e);
                }

                // kicad-cli names the file after the schematic/sheet (e.g. Venturi_MainPCB.svg)
                let expected_raw_svg = temp_sch_dir.join(format!("{}.svg", file_stem));
                let exported_svg = if expected_raw_svg.exists() {
                    Some(expected_raw_svg)
                } else {
                    fs::read_dir(&temp_sch_dir).ok().and_then(|entries| {
                        entries
                            .flatten()
                            .map(|e| e.path())
                            .find(|p| p.extension().and_then(|ext| ext.to_str()) == Some("svg"))
                    })
                };

                match exported_svg {
                    Some(src_svg) => {
                        fs::rename(&src_svg, &cached_svg_path)
                            .or_else(|_| fs::copy(&src_svg, &cached_svg_path).map(|_| ()))
                            .map_err(|e| format!("Failed to move exported schematic SVG: {}", e))?;
                        let _ = fs::remove_dir_all(&temp_sch_dir);
                    }
                    None => {
                        let _ = fs::remove_dir_all(&temp_sch_dir);
                        return Err(format!(
                            "kicad-cli SCH export succeeded but no SVG was produced for '{}'",
                            file_stem
                        ));
                    }
                }

                trim_svg_whitespace(&cached_svg_path)?;
            }
            let canonical = cached_svg_path.canonicalize().unwrap_or(cached_svg_path);
            Ok(make_relative_path(&canonical, &out_dir))
        }
        _ => Err(format!("Unsupported extension .{}", extension)),
    }
}

pub fn get_template_variants(template_name: &str) -> Vec<String> {
    let template_dir = get_templates_src_dir().join(template_name);
    let mut variants = Vec::new();

    if let Ok(entries) = fs::read_dir(&template_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && path.join("layout.typ").exists() {
                if let Some(name) = entry.file_name().to_str() {
                    if !name.starts_with('.') {
                        variants.push(name.to_string());
                    }
                }
            }
        }
    }

    if variants.is_empty() {
        variants.push("default".to_string());
    } else {
        variants.sort_by(|a, b| {
            if a == "default" {
                std::cmp::Ordering::Less
            } else if b == "default" {
                std::cmp::Ordering::Greater
            } else {
                a.cmp(b)
            }
        });
    }

    variants
}

pub fn find_page_layout_file(
    template_name: &str,
    page_schema: &str,
    project_dir: &Path,
) -> Result<PathBuf, String> {
    let template_dir = get_templates_src_dir().join(template_name);

    let subfolder_path = template_dir.join(page_schema).join("layout.typ");
    if subfolder_path.exists() {
        return Ok(subfolder_path);
    }

    let file_path = template_dir.join(format!("{}.typ", page_schema));
    if file_path.exists() {
        return Ok(file_path);
    }

    let custom_path = project_dir.join(page_schema);
    if custom_path.exists() && custom_path.is_file() {
        return Ok(custom_path);
    }

    let root_layout = template_dir.join("layout.typ");
    if root_layout.exists() {
        return Ok(root_layout);
    }

    Err(format!(
        "Could not locate layout.typ for template '{}' with schema '{}'. Checked:\n  - {}\n  - {}",
        template_name,
        page_schema,
        subfolder_path.display(),
        root_layout.display(),
    ))
}

#[allow(dead_code)]
pub fn find_layout_file(
    layout_option: Option<&str>,
    schema_option: Option<&str>,
    project_dir: &Path,
) -> Result<PathBuf, String> {
    if let Some(l) = layout_option {
        if !l.trim().is_empty() {
            let custom_path = project_dir.join(l.trim());
            if custom_path.exists() {
                return Ok(custom_path);
            }
            let template_path = get_templates_src_dir().join(l.trim()).join("layout.typ");
            if template_path.exists() {
                return Ok(template_path);
            }
        }
    }

    if let Some(s) = schema_option {
        if let Some(template_name) = extract_template_name_from_schema(s) {
            let default_subfolder = get_templates_src_dir()
                .join(&template_name)
                .join("default")
                .join("layout.typ");
            if default_subfolder.exists() {
                return Ok(default_subfolder);
            }
            let template_path = get_templates_src_dir()
                .join(&template_name)
                .join("layout.typ");
            if template_path.exists() {
                return Ok(template_path);
            }
        }
    }

    Err("Could not locate layout.typ from project layout field or $schema URI.".to_string())
}

pub fn extract_template_name_from_schema(schema_uri: &str) -> Option<String> {
    let file_name = schema_uri.split('/').last()?;
    if let Some(prefix) = file_name.strip_suffix(".schema.json") {
        Some(prefix.to_string())
    } else {
        let p = Path::new(file_name);
        p.file_stem().map(|s| s.to_string_lossy().to_string())
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Schema generation
// ─────────────────────────────────────────────────────────────────────────────

pub fn generate_template_schema() -> PathBuf {
    let schemas_dir = get_schemas_dir();
    let schema_path = schemas_dir.join("template.schema.json");
    let schema = schema_for!(Template);

    if let Ok(json_str) = serde_json::to_string_pretty(&schema) {
        let _ = fs::write(&schema_path, json_str);
    }

    schema_path
}

pub fn init_directories() {
    let _ = get_cache_dir();
    let _ = get_schemas_dir();
    let _ = get_templates_src_dir();
    let _ = get_templates_generated_dir();
    let _ = generate_template_schema();
}

pub fn generate_project_schema(meta: &Template, file_stem: &str) -> PathBuf {
    let generated_dir = get_templates_generated_dir();
    let schema_path = generated_dir.join(format!("{}.schema.json", file_stem));

    let mut global_props = serde_json::Map::new();
    for (key, desc) in &meta.global_fields {
        global_props.insert(
            key.clone(),
            json!({
              "type": "string",
              "description": desc,
              "default": ""
            }),
        );
    }

    let mut local_props = serde_json::Map::new();
    for (key, desc) in &meta.local_fields {
        local_props.insert(
            key.clone(),
            json!({
              "type": "string",
              "description": desc,
              "default": ""
            }),
        );
    }

    let variants = get_template_variants(file_stem);
    let default_variant = variants
        .first()
        .cloned()
        .unwrap_or_else(|| "default".to_string());
    let checksum = compute_template_checksum(meta, &variants);

    let schema = json!({
      "$schema": "http://json-schema.org/draft-07/schema#",
      "$comment": format!("pcbf-checksum:{}", checksum),
      "type": "object",
      "additionalProperties": false,
      "properties": {
        "$schema": {
          "type": "string",
          "description": "Path or URI to the JSON schema"
        },
        "global_fields": {
          "type": "object",
          "properties": global_props,
          "additionalProperties": false
        },
        "pages": {
          "type": "array",
          "items": {
            "type": "object",
            "properties": {
              "variant": {
                "type": "string",
                "enum": variants,
                "default": default_variant,
                "description": "Page layout variant from the template (e.g. 'default', 'bom')"
              },
              "layout": {
                "type": "object",
                "properties": {
                  "size": { "type": "string", "default": "a4" },
                  "orientation": { "type": "boolean", "description": "true for landscape, false for portrait", "default": false }
                },
                "required": ["size", "orientation"],
                "additionalProperties": false
              },
              "local_fields": {
                "type": "object",
                "properties": local_props,
                "additionalProperties": false
              },
              "content": {
                "type": "string",
                "description": "Source type: Custom value. The user chooses what to render in the template depending on its value"
              },
              "path": {
                "type": "string",
                "description": "Path to the reference file (.kicad_sch, .kicad_pcb, .md, or .csv)"
              },
              "extra_args": {
                "type": "array",
                "items": {
                  "type": "string"
                },
                "description": "Optional CLI arguments (e.g., ['--black-and-white', '--theme=dark'])"
              }
            },
            "required": ["variant", "layout", "local_fields", "path"],
            "additionalProperties": false
          }
        }
      },
      "required": ["global_fields", "pages"]
    });

    if let Ok(json_str) = serde_json::to_string_pretty(&schema) {
        let _ = fs::write(&schema_path, json_str);
    }

    schema_path
}

// ─────────────────────────────────────────────────────────────────────────────
// Typst compilation helpers
// ─────────────────────────────────────────────────────────────────────────────

#[allow(dead_code)]
pub fn build_typst_runner_script(layout_code: &str, project: &ProjectConfig) -> String {
    let project_val =
        serde_json::to_value(project).unwrap_or(serde_json::Value::Object(Default::default()));
    let project_typst = json_to_typst(&project_val);

    format!(
        r#"
#import "@preview/cmarker:0.1.10"

// --- INJECTED PROJECT DATA ---
#let project = {}
#let global_fields = project.global_fields
#let pages = project.pages

// --- USER LAYOUT DEFINITION ---
{}

// --- EXECUTION STENCIL LOOP ---
#for (i, p) in pages.enumerate() {{
  if i > 0 {{ pagebreak() }}
  render_page(p.layout, p.local_fields, global_fields, p.content, p.path)
}}
"#,
        project_typst, layout_code
    )
}

pub fn compile_typst_script_with_root(
    script: String,
    root_dir: Option<&Path>,
) -> Result<Vec<u8>, String> {
    InMemoryWorld::compile_pdf_with_root(script, root_dir)
}

/// Preprocesses Markdown content, resolves and copies all file dependencies (like images)
/// into the output directory, and updates link references for Typst compilation.
pub fn preprocess_markdown_and_copy_dependencies(
    md_content: &str,
    md_file_path: &Path,
    out_dir: &Path,
) -> String {
    let md_dir = md_file_path.parent().unwrap_or_else(|| Path::new(""));

    let parser = Parser::new(md_content);
    let events: Vec<Event> = parser
        .map(|event| match event {
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let url_str = dest_url.to_string();
                let resolved_url = if url_str.starts_with("http://")
                    || url_str.starts_with("https://")
                    || url_str.starts_with("data:")
                {
                    url_str
                } else {
                    let dep_path = Path::new(&url_str);
                    let abs_dep_path = if dep_path.is_absolute() {
                        dep_path.to_path_buf()
                    } else {
                        md_dir.join(dep_path)
                    };

                    if abs_dep_path.exists() {
                        let canonical_dep = abs_dep_path.canonicalize().unwrap_or(abs_dep_path);

                        // Compute the relative path from the markdown file's directory
                        let rel_path = make_relative_path(&canonical_dep, md_dir);
                        let target_dep_path = out_dir.join(&rel_path);

                        if let Some(parent) = target_dep_path.parent() {
                            let _ = fs::create_dir_all(parent);
                        }
                        let _ = fs::copy(&canonical_dep, &target_dep_path);

                        // Return the relative path so Typst can find it inside out_dir
                        rel_path
                    } else {
                        url_str
                    }
                };

                Event::Start(Tag::Image {
                    link_type,
                    dest_url: CowStr::Boxed(resolved_url.into_boxed_str()),
                    title,
                    id,
                })
            }
            _ => event,
        })
        .collect();

    let mut buf = String::with_capacity(md_content.len());
    cmark(events.into_iter(), &mut buf).unwrap_or_default();
    buf
}

/// Compiles a single page into a PDF.
///
/// Takes project-wide global fields, a single page configuration, the root project
/// directory, and the target output PDF path. It:
/// 1. Locates and copies all template assets into a temporary workspace.
/// 2. Resolves and compiles/recreates the required page source asset (SVGs, Markdown, BOMs).
/// 3. Generates and executes the Typst compilation script via in-memory world.
/// 4. Cleans up all intermediate files and generated assets (including exported SVGs).
pub fn generate_page_pdf(
    template_name: &str,
    global_fields: &std::collections::HashMap<String, String>,
    page: &PageConfig,
    project_dir: &Path,
    output_pdf_path: &Path,
) -> Result<(), String> {
    let temp_work_dir =
        std::env::temp_dir().join(format!("pcb-forge-build-{}", std::process::id()));
    let page_typ_path = stage_page_bundle(
        template_name,
        global_fields,
        page,
        project_dir,
        &temp_work_dir,
    )?;

    let typst_script = fs::read_to_string(&page_typ_path)
        .map_err(|e| format!("Failed to read staged page.typ: {}", e))?;

    let pdf_bytes = compile_typst_script_with_root(typst_script, Some(&temp_work_dir))?;

    if let Some(parent) = output_pdf_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(output_pdf_path, pdf_bytes).map_err(|e| {
        format!(
            "Failed to write destination PDF {:?}: {}",
            output_pdf_path, e
        )
    })?;

    let _ = fs::remove_dir_all(&temp_work_dir);
    Ok(())
}

/// Copies only shared template assets (images/fonts, skipping `meta.json` and `.typ` files)
/// and places the active variant's `layout.typ` at `target_dir/layout.typ`.
pub fn stage_layout_and_assets(
    template_name: &str,
    schema_name: &str,
    project_dir: &Path,
    target_dir: &Path,
) -> Result<(), String> {
    let template_dir = get_templates_src_dir().join(template_name);

    // Copy shared assets from template root and variant folder (excluding meta.json and .typ layouts)
    for dir in [&template_dir, &template_dir.join(schema_name)] {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let src = entry.path();
                let file_name = entry.file_name();
                let name_str = file_name.to_string_lossy();

                if src.is_file() && name_str != "meta.json" && !name_str.ends_with(".typ") {
                    let _ = fs::copy(&src, target_dir.join(&file_name));
                }
            }
        }
    }

    // Copy the resolved layout file cleanly as `layout.typ` in target_dir
    let layout_file = find_page_layout_file(template_name, schema_name, project_dir)?;
    fs::copy(&layout_file, target_dir.join("layout.typ"))
        .map_err(|e| format!("Failed to copy layout file {:?}: {}", layout_file, e))?;

    Ok(())
}

pub fn stage_page_bundle(
    template_name: &str,
    global_fields: &std::collections::HashMap<String, String>,
    page: &PageConfig,
    project_dir: &Path,
    target_dir: &Path,
) -> Result<PathBuf, String> {
    let template_dir = get_templates_src_dir().join(template_name);
    if !template_dir.exists() {
        return Err(format!("Template '{}' does not exist.", template_name));
    }

    let _ = fs::remove_dir_all(target_dir);
    fs::create_dir_all(target_dir)
        .map_err(|e| format!("Failed to create target directory {:?}: {}", target_dir, e))?;

    let target_dir = target_dir
        .canonicalize()
        .unwrap_or_else(|_| target_dir.to_path_buf());
    let schema_name = page.variant.as_deref().unwrap_or("default");

    // 1. Copy shared assets (e.g. logo.png) and active layout.typ
    stage_layout_and_assets(template_name, schema_name, project_dir, &target_dir)?;

    // 2. Resolve & export page asset directly into target_dir
    let mut page_working_copy = page.clone();
    if !page_working_copy.path.trim().is_empty() {
        let preprocessed_path = resolve_project_path(&page_working_copy.path, project_dir);
        let extra_args = page_working_copy.extra_args.as_deref().unwrap_or(&[]);

        let resolved_asset_path =
            resolve_content_asset_with_dir(&preprocessed_path, extra_args, Some(&target_dir))?;

        let relative_asset_path =
            if let Ok(stripped) = Path::new(&resolved_asset_path).strip_prefix(&target_dir) {
                stripped.to_path_buf()
            } else {
                Path::new(&resolved_asset_path).to_path_buf()
            };

        page_working_copy.path = relative_asset_path.to_string_lossy().replace('\\', "/");
    }

    // 3. Write clean page.typ
    let single_project = ProjectConfig {
        global_fields: global_fields.clone(),
        pages: vec![page_working_copy],
    };

    let typst_script = build_single_page_script(&single_project)?;
    let page_typ_path = target_dir.join("page.typ");
    fs::write(&page_typ_path, typst_script)
        .map_err(|e| format!("Failed to write {:?}: {}", page_typ_path, e))?;

    Ok(page_typ_path)
}

fn build_single_page_script(project: &ProjectConfig) -> Result<String, String> {
    let project_val =
        serde_json::to_value(project).unwrap_or(serde_json::Value::Object(Default::default()));
    let project_typst = json_to_typst(&project_val);

    Ok(format!(
        r#"#import "layout.typ": render_page

#let project = {}
#let global_fields = project.global_fields
#let page_data = project.pages.at(0)

#let render(
  layout: page_data.layout,
  local_fields: page_data.local_fields,
  global_fields: global_fields,
  content: page_data.content,
  path: page_data.path,
) = {{
  render_page(layout, local_fields, global_fields, content, path)
}}

#render()
"#,
        project_typst
    ))
}

pub fn merge_pdfs(pdf_paths: &[PathBuf], output_path: &Path) -> Result<(), String> {
    use lopdf::{Document, Object};

    if pdf_paths.is_empty() {
        return Err("No PDFs to merge".to_string());
    }

    let mut documents = Vec::new();
    for path in pdf_paths {
        let doc =
            Document::load(path).map_err(|e| format!("Failed to load PDF {:?}: {}", path, e))?;
        documents.push(doc);
    }

    let mut merged_doc = documents.remove(0);
    let mut max_id = merged_doc.max_id; // Field access, not method

    let pages_obj_id = merged_doc
        .trailer
        .get(b"Root")
        .and_then(|r| merged_doc.get_object(r.as_reference()?))
        .and_then(|o| o.as_dict())
        .and_then(|d| d.get(b"Pages"))
        .and_then(|o| o.as_reference())
        .map_err(|e| format!("Failed to get root pages object: {:?}", e))?;

    for mut doc in documents {
        doc.renumber_objects_with(max_id + 1);
        max_id = doc.max_id;

        let doc_pages_id = doc
            .trailer
            .get(b"Root")
            .and_then(|r| doc.get_object(r.as_reference()?))
            .and_then(|o| o.as_dict())
            .and_then(|d| d.get(b"Pages"))
            .and_then(|o| o.as_reference())
            .map_err(|e| format!("Failed to get doc pages object: {:?}", e))?;

        let kids = doc
            .get_object(doc_pages_id)
            .and_then(|o| o.as_dict())
            .and_then(|d| d.get(b"Kids"))
            .and_then(|o| o.as_array())
            .cloned()
            .map_err(|e| format!("Failed to get kids: {:?}", e))?;

        for kid in &kids {
            if let Ok(kid_id) = kid.as_reference() {
                if let Ok(obj) = doc.get_object_mut(kid_id) {
                    if let Ok(dict) = obj.as_dict_mut() {
                        dict.set("Parent", Object::Reference(pages_obj_id));
                    }
                }
            }
        }

        for (id, object) in doc.objects {
            merged_doc.objects.insert(id, object);
        }

        if let Ok(pages_obj) = merged_doc.get_object_mut(pages_obj_id) {
            if let Ok(dict) = pages_obj.as_dict_mut() {
                if let Ok(existing_kids) = dict.get_mut(b"Kids").and_then(|o| o.as_array_mut()) {
                    existing_kids.extend(kids);
                }
            }
        }
    }

    let total_pages = merged_doc
        .get_object(pages_obj_id)
        .and_then(|o| o.as_dict())
        .and_then(|d| d.get(b"Kids"))
        .and_then(|o| o.as_array())
        .map(|arr| arr.len() as i32)
        .unwrap_or(0);

    if let Ok(pages_obj) = merged_doc.get_object_mut(pages_obj_id) {
        if let Ok(dict) = pages_obj.as_dict_mut() {
            dict.set("Count", Object::Integer(total_pages as i64));
        }
    }

    merged_doc
        .save(output_path)
        .map_err(|e| format!("Failed to save merged PDF: {}", e))?;

    Ok(())
}

/// Computes a deterministic FNV-1a 128-bit hex digest over canonical template inputs
/// (sorted global_fields, sorted local_fields, and sorted variant directory names).
pub fn compute_template_checksum(meta: &Template, variants: &[String]) -> String {
    let sorted_global: BTreeMap<&String, &String> = meta.global_fields.iter().collect();
    let sorted_local: BTreeMap<&String, &String> = meta.local_fields.iter().collect();
    let mut sorted_variants = variants.to_vec();
    sorted_variants.sort();

    let canonical = serde_json::to_string(&json!({
      "global_fields": sorted_global,
      "local_fields": sorted_local,
      "variants": sorted_variants,
    }))
    .unwrap_or_default();

    // 128-bit FNV-1a (trivial to mirror identically in TypeScript with BigInt)
    let mut hash: u128 = 0x6c62272e07bb0142_62b821756295c58d;
    let prime: u128 = 0x0000000001000000_000000000000013b;
    for byte in canonical.as_bytes() {
        hash ^= *byte as u128;
        hash = hash.wrapping_mul(prime);
    }
    format!("{:032x}", hash)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_attr_str_matches_whole_attribute_names_only() {
        let tag = r#"path id="p1" rx="9" cx="10" cy="20" opacity="0.5" d="M 1 2""#;
        assert_eq!(extract_attr_str(tag, "d"), Some("M 1 2".to_string()));
        assert_eq!(extract_attr_str(tag, "x"), None);
        assert_eq!(extract_attr_str(tag, "y"), None);
        assert_eq!(extract_attr_num(tag, "cx"), Some(10.0));
        assert_eq!(extract_attr_num(tag, "cy"), Some(20.0));
    }

    #[test]
    fn extract_numbers_handles_scientific_and_glued_signs() {
        assert_eq!(
            extract_numbers("10-5 1.5e-2 .25.75"),
            vec![10.0, -5.0, 0.015, 0.25, 0.75]
        );
    }

    #[test]
    fn visit_svg_path_points_handles_arc_without_swapping_xy() {
        let mut pts = Vec::new();
        visit_svg_path_points(
            "M 26.4537 46.2776 A 0.2400 0.2400 0.0 0 0 26.6937 46.5176 L 30.0 50.0",
            |x, y| pts.push((x, y)),
        );
        assert_eq!(
            pts,
            vec![(26.4537, 46.2776), (26.6937, 46.5176), (30.0, 50.0)]
        );
    }

    #[test]
    fn visit_svg_path_points_handles_hv_and_relative_commands() {
        let mut pts = Vec::new();
        visit_svg_path_points("M 10 20 H 30 V 40 h -5 v 10 l 2 3 Z", |x, y| {
            pts.push((x, y))
        });
        assert_eq!(
            pts,
            vec![
                (10.0, 20.0),
                (30.0, 20.0),
                (30.0, 40.0),
                (25.0, 40.0),
                (25.0, 50.0),
                (27.0, 53.0),
            ]
        );
    }

    #[test]
    fn trim_svg_whitespace_does_not_expand_bounds_from_arcs() {
        let tmp = std::env::temp_dir().join("pcbf_trim_arc_test.svg");
        let svg = r#"<svg width="100mm" height="100mm" viewBox="0 0 100 100">
<path d="M 20 30 A 0.5 0.5 0 0 0 25 35 L 40 50 Z"/>
</svg>"#;
        fs::write(&tmp, svg).unwrap();
        trim_svg_whitespace(&tmp).unwrap();
        let out = fs::read_to_string(&tmp).unwrap();
        let _ = fs::remove_file(&tmp);
        assert!(
            out.contains(r#"viewBox="18.00 28.00 24.00 24.00""#),
            "unexpected viewBox output: {}",
            out
        );
    }
}
