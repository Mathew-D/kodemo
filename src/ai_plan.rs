//! Safe, user-approved file edits proposed by the local Instruct model.
//!
//! The model never writes to disk. It returns a small JSON plan inside a
//! marked block; Kodemo validates every path against the active workspace and
//! shows the plan in the sidebar. Only pressing Apply performs the edits.

use serde::Deserialize;
use std::fs;
use std::path::{Component, Path, PathBuf};

pub const START: &str = "<<<KODEMO_ACTIONS";
pub const END: &str = "KODEMO_ACTIONS>>>";

#[derive(Clone, Debug, Deserialize)]
pub struct PlanAction {
    pub op: String,
    pub path: String,
    #[serde(default)]
    pub content: String,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct AiPlan {
    #[serde(default)]
    pub project_folder: Option<String>,
    #[serde(default)]
    pub actions: Vec<PlanAction>,
}

impl AiPlan {
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty() && self.project_folder.is_none()
    }

    pub fn summary(&self) -> Vec<String> {
        self.actions
            .iter()
            .map(|action| {
                let verb = match action.op.as_str() {
                    "create_file" => "Create file",
                    "create_folder" => "Create folder",
                    "modify_file" => "Modify file",
                    "delete_file" | "delete_folder" => "Delete",
                    _ => "Change",
                };
                format!("{verb}  {}", action.path)
            })
            .collect()
    }

    /// Create/modify/delete files under `root`. Returns a short report for the
    /// chat and a list of paths that should be refreshed.
    pub fn apply(&self, root: &Path) -> Result<String, String> {
        let mut report = Vec::new();
        for action in &self.actions {
            let relative = clean_relative(&action.path)
                .ok_or_else(|| format!("Unsafe path rejected: {}", action.path))?;
            let path = root.join(&relative);
            match action.op.as_str() {
                "create_folder" => {
                    fs::create_dir_all(&path)
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    report.push(format!("created folder {}", relative.display()));
                }
                "create_file" | "modify_file" => {
                    if let Some(parent) = path.parent() {
                        fs::create_dir_all(parent)
                            .map_err(|e| format!("{}: {e}", parent.display()))?;
                    }
                    let tmp = path.with_extension(format!(
                        "{}.kodemo-ai-tmp",
                        path.extension().and_then(|e| e.to_str()).unwrap_or("file")
                    ));
                    fs::write(&tmp, action.content.as_bytes())
                        .map_err(|e| format!("{}: {e}", tmp.display()))?;
                    fs::rename(&tmp, &path)
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    report.push(format!(
                        "{} {}",
                        if action.op == "create_file" { "created" } else { "modified" },
                        relative.display()
                    ));
                }
                "delete_file" => {
                    if path.is_dir() {
                        return Err(format!("{} is a folder; use delete_folder.", action.path));
                    }
                    fs::remove_file(&path)
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    report.push(format!("deleted {}", relative.display()));
                }
                "delete_folder" => {
                    if path == root {
                        return Err("Refusing to delete the workspace root.".to_owned());
                    }
                    fs::remove_dir_all(&path)
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    report.push(format!("deleted folder {}", relative.display()));
                }
                other => return Err(format!("Unknown action: {other}")),
            }
        }
        Ok(report.join("\n"))
    }
}

/// Split a chat answer into display text and an optional action plan.
///
/// The marked form is preferred. A fenced JSON object containing `actions` is
/// accepted as a fallback because small models often copy the example fence.
pub fn parse(raw: &str) -> (String, Option<AiPlan>) {
    let mut text = raw.replace("\r\n", "\n");
    if let Some(start) = text.find(START) {
        let after = start + START.len();
        if let Some(end_rel) = text[after..].find(END) {
            let payload = text[after..after + end_rel].trim();
            let plan = serde_json::from_str::<AiPlan>(payload).ok();
            text.replace_range(start..after + end_rel + END.len(), "");
            return (text.trim().to_owned(), plan.filter(|plan| !plan.is_empty()));
        }
    }
    if let (Some(open), Some(close)) = (text.find("```json"), text.find("```")) {
        let end = text[close + 3..]
            .find("```")
            .map(|extra| close + 3 + extra)
            .unwrap_or(close);
        if open < close && end > open {
            let payload = text[open + 7..close].trim();
            if let Ok(plan) = serde_json::from_str::<AiPlan>(payload) {
                if !plan.is_empty() {
                    text.replace_range(open..end + 3, "");
                    return (text.trim().to_owned(), Some(plan));
                }
            }
        }
    }
    (text.trim().to_owned(), None)
}

fn clean_relative(raw: &str) -> Option<PathBuf> {
    let raw = raw.trim().trim_start_matches("./");
    if raw.is_empty() || raw.starts_with('/') || raw.contains('\\') {
        return None;
    }
    let path = Path::new(raw);
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(value) => {
                let value = value.to_str()?;
                if value == "." || value == ".." || value.is_empty() {
                    return None;
                }
                out.push(value);
            }
            _ => return None,
        }
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Prompt fragment shared by chat and project generation.
pub fn prompt_rules() -> &'static str {
    "You are Kodemo's local coding assistant. Stay strictly on the user's request and the supplied code. \
Never repeat lines of code, invent APIs, or claim a file changed before approval. \
You may propose file operations by appending this block after your short answer:\n\
<<<KODEMO_ACTIONS\n\
{\"project_folder\":\"optional-new-folder-name\",\"actions\":[{\"op\":\"create_file\",\"path\":\"relative/path\",\"content\":\"exact file content\"}]}\n\
KODEMO_ACTIONS>>>\n\
Allowed ops: create_file, create_folder, modify_file, delete_file, delete_folder. \
Paths are relative to the workspace and must never contain '..' or start with '/'. \
For a full project, set project_folder to a short kebab-case name; Kodemo creates it as a sandbox. \
Only include the block when file changes are needed. Keep prose concise."
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_marked_plan_and_strips_it() {
        let raw = "Sure.\n<<<KODEMO_ACTIONS\n{\"actions\":[{\"op\":\"create_file\",\"path\":\"a.txt\",\"content\":\"hi\"}]}\nKODEMO_ACTIONS>>>";
        let (text, plan) = parse(raw);
        assert_eq!(text, "Sure.");
        assert_eq!(plan.unwrap().actions[0].path, "a.txt");
    }

    #[test]
    fn rejects_parent_paths() {
        assert!(clean_relative("../secret").is_none());
        assert!(clean_relative("/etc/passwd").is_none());
        assert!(clean_relative("src/main.rs").is_some());
    }
}
