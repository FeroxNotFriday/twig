use crate::filter::Matcher;
use crate::model::*;
use crate::tree::TreeNode;
use ignore::WalkBuilder;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

fn effective_size(meta: &std::fs::Metadata) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.blocks() == 0 && meta.len() > 0 {
            return 0;
        }
    }
    meta.len()
}

fn root_name_of(root_path: &Path) -> String {
    if let Some(name) = root_path.file_name().and_then(|n| n.to_str()) {
        return name.to_string();
    }
    if let Ok(canon) = std::fs::canonicalize(root_path)
        && let Some(name) = canon.file_name().and_then(|n| n.to_str())
    {
        return name.to_string();
    }
    root_path.to_string_lossy().into_owned()
}

pub fn crawl(cfg: &Config, matcher: &Arc<Matcher>) -> Result<Option<TreeNode>, String> {
    let root_path = &cfg.path;
    let root_meta = std::fs::metadata(root_path)
        .map_err(|_| format!("path '{}' not found or inaccessible", root_path.display()))?;

    let root_name = root_name_of(root_path);
    let now = SystemTime::now();

    if !root_meta.is_dir() {
        let size = effective_size(&root_meta);
        if cfg.dirs_only || !matcher.matches(root_path, Path::new(""), false, size, &root_meta, now)
        {
            return Ok(None);
        }
        let mut f = TreeNode::new_file(root_name, root_path.clone(), size);
        if cfg.show_loc {
            f.line_count = crate::filter::count_file_lines(root_path, size);
        }
        if cfg.show_dates {
            f.modified_ago = format_ago(root_meta.modified().ok(), now);
        }
        return Ok(Some(f));
    }

    let mut root_node = TreeNode::new_dir(root_name, root_path.clone());
    if cfg.show_dates {
        root_node.modified_ago = format_ago(root_meta.modified().ok(), now);
    }

    let has_filter = !matcher.is_empty();

    let mut builder = WalkBuilder::new(root_path);
    builder.hidden(!cfg.show_all);
    // `.ignore` is controlled by the same opt-in switch as `.gitignore`.
    builder.ignore(cfg.respect_gitignore);
    builder.git_ignore(cfg.respect_gitignore);
    builder.git_global(cfg.respect_gitignore);
    builder.git_exclude(cfg.respect_gitignore);
    builder.parents(cfg.respect_gitignore);
    if cfg.respect_gitignore {
        // Apply .gitignore even when the directory is not inside a git repo.
        builder.require_git(false);
    }

    if cfg.same_fs {
        builder.same_file_system(true);
    }

    if has_filter {
        let filter_root = root_path.clone();
        let filter_matcher = Arc::clone(matcher);
        builder.filter_entry(move |entry| {
            let path = entry.path();
            if path == filter_root.as_path() {
                return true;
            }
            let meta = match entry.metadata() {
                Ok(m) => m,
                Err(_) => return false,
            };
            let rel = match path.strip_prefix(&filter_root) {
                Ok(r) => r,
                Err(_) => return false,
            };
            filter_matcher.matches(path, rel, meta.is_dir(), effective_size(&meta), &meta, now)
        });
    }

    for result in builder.build() {
        let entry = match result {
            Ok(e) => e,
            Err(_) => continue,
        };

        let path = entry.path();
        if path == root_path {
            continue;
        }

        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };

        let rel_path = match path.strip_prefix(root_path) {
            Ok(p) => p,
            Err(_) => continue,
        };

        let is_dir = meta.is_dir();
        let size = effective_size(&meta);
        let modified_ago = if cfg.show_dates {
            format_ago(meta.modified().ok(), now)
        } else {
            None
        };

        insert_into_tree(
            &mut root_node,
            rel_path,
            path.to_path_buf(),
            is_dir,
            size,
            modified_ago,
            cfg,
        );
    }

    Ok(Some(root_node))
}

fn insert_into_tree(
    root: &mut TreeNode,
    rel_path: &Path,
    full_path: PathBuf,
    is_dir: bool,
    size: u64,
    mut modified_ago: Option<String>,
    cfg: &Config,
) {
    let mut current = root;
    let mut components = rel_path.components().peekable();

    while let Some(comp) = components.next() {
        let is_last = components.peek().is_none();
        let comp_os = comp.as_os_str();
        let name = comp_os.to_string_lossy().into_owned();

        if is_last {
            if is_dir {
                if let Some(&idx) = current.index.get(&name) {
                    if modified_ago.is_some() {
                        current.children[idx].modified_ago = modified_ago.take();
                    }
                } else {
                    let idx = current.children.len();
                    let mut dir = TreeNode::new_dir(name.clone(), full_path.clone());
                    dir.modified_ago = modified_ago.take();
                    current.children.push(dir);
                    current.index.insert(name, idx);
                }
            } else {
                let mut f = TreeNode::new_file(name, full_path.clone(), size);
                if cfg.show_loc {
                    f.line_count = crate::filter::count_file_lines(&full_path, size);
                }
                f.modified_ago = modified_ago.take();
                current.children.push(f);
            }
        } else {
            let next_idx = match current.index.get(&name) {
                Some(&idx) => idx,
                None => {
                    let idx = current.children.len();
                    let sub_dir = TreeNode::new_dir(name.clone(), current.path.join(comp_os));
                    current.children.push(sub_dir);
                    current.index.insert(name, idx);
                    idx
                }
            };
            current = &mut current.children[next_idx];
        }
    }
}

fn format_ago(modified: Option<SystemTime>, now: SystemTime) -> Option<String> {
    let modified = modified?;
    match now.duration_since(modified) {
        Ok(d) => Some(format!("{} ago", format_span(d))),
        Err(e) => Some(format!("in {}", format_span(e.duration()))),
    }
}

fn format_span(d: Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        format!("{}s", s)
    } else if s < 3600 {
        format!("{}m", s / 60)
    } else if s < 86_400 {
        format!("{}h", s / 3600)
    } else if s < 86_400 * 30 {
        format!("{}d", s / 86_400)
    } else if s < 86_400 * 365 {
        format!("{}mo", s / (86_400 * 30))
    } else {
        format!("{}y", s / (86_400 * 365))
    }
}
