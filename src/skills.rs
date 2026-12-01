//! Dynamic Markdown skill loader and workspace identity compiler.
//!
//! Supports:
//! - Workspace identity files (`SOUL.md`, `AGENT.md`, `USER.md`)
//! - Flat skills (`skills/<name>.md`, Maxi style)
//! - Folder skills (`skills/<name>/SKILL.md`, PicoClaw style)
//! - Trigger matching via `<!-- triggers: a, b -->`, `Triggers: ...`, or YAML frontmatter

use regex::Regex;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Parsed representation of one markdown skill.
#[derive(Debug, Clone, Serialize)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub instructions: String,
    pub file_path: String,
    pub triggers: Vec<String>,
    pub keywords: HashSet<String>,
    pub always: bool,
    pub enabled: bool,
}

/// Registry holding loaded identity docs and skills.
#[derive(Debug, Clone, Default)]
pub struct SkillRegistry {
    skills: HashMap<String, Skill>,
    identity_prompt: String,
}

impl SkillRegistry {
    /// Load identity docs from `workspace` and skills from `skill_dirs`.
    pub fn load(workspace: &Path, skill_dirs: &[PathBuf]) -> Self {
        let mut reg = Self::default();
        reg.identity_prompt = load_identity_docs(workspace);

        for dir in skill_dirs {
            reg.load_dir(dir);
        }
        reg
    }

    fn load_dir(&mut self, dir: &Path) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                    if ext.eq_ignore_ascii_case("md") {
                        let fname = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or_default()
                            .to_lowercase();
                        if fname.starts_with("readme") {
                            continue;
                        }
                        let name = path
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("skill")
                            .to_lowercase();
                        if !self.skills.contains_key(&name) {
                            if let Some(skill) = parse_skill_file(&name, &path) {
                                self.skills.insert(name, skill);
                            }
                        }
                    }
                }
            } else if path.is_dir() {
                let skill_md = path.join("SKILL.md");
                if skill_md.is_file() {
                    let name = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("skill")
                        .to_lowercase();
                    if !self.skills.contains_key(&name) {
                        if let Some(skill) = parse_skill_file(&name, &skill_md) {
                            self.skills.insert(name, skill);
                        }
                    }
                }
            }
        }
    }

    pub fn list(&self) -> Vec<&Skill> {
        let mut out: Vec<&Skill> = self.skills.values().collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// Match relevant skills without dumping unrelated skills into the context.
    pub fn match_skills(&self, prompt: &str, max_results: usize) -> Vec<&Skill> {
        let prompt_lower = prompt.to_lowercase();
        let prompt_words: HashSet<String> = tokenize(&prompt_lower);

        let mut scored: Vec<(usize, &Skill)> = Vec::new();
        for skill in self.skills.values() {
            if !skill.enabled {
                continue;
            }
            let mut score = 0usize;
            if skill.always {
                score += 100;
            }
            if prompt_lower.contains(&skill.name) {
                score += 20;
            }
            for trig in &skill.triggers {
                if !trig.is_empty() && prompt_lower.contains(trig) {
                    score += 10;
                }
            }
            let overlap = skill.keywords.intersection(&prompt_words).count();
            score += overlap * 3;

            if score > 0 {
                scored.push((score, skill));
            }
        }

        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        scored
            .into_iter()
            .take(max_results.max(1))
            .map(|(_, s)| s)
            .collect()
    }

    /// Compile compact index + matched full skill instructions for system prompt.
    pub fn compile_for_prompt(&self, prompt: &str, max_results: usize) -> String {
        let mut sections = Vec::new();
        if !self.identity_prompt.is_empty() {
            sections.push(self.identity_prompt.clone());
        }

        let all = self.list();
        if !all.is_empty() {
            let index_lines: Vec<String> = all
                .iter()
                .filter(|s| s.enabled)
                .map(|s| format!("- {}: {}", s.name, s.description))
                .collect();
            if !index_lines.is_empty() {
                sections.push(format!("## Available Skills\n{}", index_lines.join("\n")));
            }
        }

        let matched = self.match_skills(prompt, max_results);
        if !matched.is_empty() {
            let body: Vec<String> = matched
                .iter()
                .map(|s| format!("### Active Skill: {}\n{}", s.name, s.instructions))
                .collect();
            sections.push(format!("## Active Skills\n{}", body.join("\n\n")));
        }

        sections.join("\n\n")
    }
}

fn load_identity_docs(workspace: &Path) -> String {
    let mut parts = Vec::new();
    for file in ["AGENT.md", "SOUL.md", "USER.md"] {
        let p = workspace.join(file);
        if let Ok(text) = fs::read_to_string(&p) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                parts.push(format!("## {file}\n{trimmed}"));
            }
        }
    }
    parts.join("\n\n")
}

fn parse_skill_file(default_name: &str, path: &Path) -> Option<Skill> {
    let raw = fs::read_to_string(path).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let (frontmatter, body) = split_frontmatter(trimmed);
    let mut name = default_name.to_string();
    let mut description = format!("Skill {name}");
    let mut always = false;

    for line in frontmatter.lines() {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_lowercase();
            let val = v.trim().trim_matches('"').trim_matches('\'');
            match key.as_str() {
                "name" if !val.is_empty() => name = val.to_lowercase(),
                "description" if !val.is_empty() => description = val.to_string(),
                "always" => always = matches!(val.to_lowercase().as_str(), "true" | "yes" | "1"),
                _ => {}
            }
        }
    }

    if description == format!("Skill {name}") {
        for line in body.lines() {
            let l = line.trim();
            if l.starts_with('#') {
                description = l.trim_start_matches('#').trim().to_string();
                break;
            }
        }
    }

    let trig_re =
        Regex::new(r"(?i)(?:<!--\s*(?:triggers|keywords):|^(?:triggers|keywords):)\s*(.*?)(?:-->|$)")
            .ok()?;
    let mut triggers = Vec::new();
    for line in trimmed.lines() {
        if let Some(cap) = trig_re.captures(line.trim()) {
            let raw_list = cap.get(1).map(|m| m.as_str()).unwrap_or("");
            for item in raw_list.split(',') {
                let t = item.trim().to_lowercase();
                if !t.is_empty() {
                    triggers.push(t);
                }
            }
        }
    }

    let mut keywords = tokenize(&format!("{name} {description}"));
    for t in &triggers {
        keywords.extend(tokenize(t));
    }

    Some(Skill {
        name,
        description,
        instructions: body.trim().to_string(),
        file_path: path.display().to_string(),
        triggers,
        keywords,
        always,
        enabled: true,
    })
}

fn split_frontmatter(content: &str) -> (&str, &str) {
    if let Some(rest) = content.strip_prefix("---") {
        if let Some(end) = rest.find("\n---") {
            let fm = &rest[..end];
            let body = rest[end + 4..].trim_start_matches('\r').trim_start_matches('\n');
            return (fm, body);
        }
    }
    ("", content)
}

fn tokenize(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .map(|w| w.trim().to_lowercase())
        .filter(|w| w.len() > 2)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn matches_only_relevant_skills() {
        let dir = tempdir().unwrap();
        let skills_dir = dir.path().join("skills");
        fs::create_dir_all(&skills_dir).unwrap();

        fs::write(
            skills_dir.join("whatsapp.md"),
            "# WhatsApp Messaging\n<!-- triggers: whatsapp, send message, chat -->\nUse whatsapp_send_message.",
        )
        .unwrap();
        fs::write(
            skills_dir.join("weather.md"),
            "# Weather Lookup\n<!-- triggers: weather, forecast, rain -->\nUse web_fetch wttr.in.",
        )
        .unwrap();

        let reg = SkillRegistry::load(dir.path(), &[skills_dir]);
        let matched = reg.match_skills("send a whatsapp message to mom", 3);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].name, "whatsapp");
    }

    #[test]
    fn loads_picoclaw_style_skill_folder() {
        let dir = tempdir().unwrap();
        let skill_folder = dir.path().join("skills").join("lightmem");
        fs::create_dir_all(&skill_folder).unwrap();
        fs::write(
            skill_folder.join("SKILL.md"),
            "---\nname: lightmem\ndescription: Persistent memory via lmem\n---\n# LightMem\nUse lmem recall.",
        )
        .unwrap();

        let reg = SkillRegistry::load(dir.path(), &[dir.path().join("skills")]);
        let matched = reg.match_skills("check lightmem for my notes", 3);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].description, "Persistent memory via lmem");
    }
}
