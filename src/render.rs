use crate::model::Config;
use crate::tree::TreeNode;
use humansize::{DECIMAL, format_size};
use std::collections::HashMap;
use std::io::{self, BufWriter, IsTerminal, Write};

pub fn render_tree(root: &TreeNode, cfg: &Config) -> io::Result<()> {
    let stdout = io::stdout();
    let raw = cfg.raw || std::env::var_os("NO_COLOR").is_some() || !stdout.is_terminal();
    let mut writer = BufWriter::with_capacity(64 * 1024, stdout.lock());

    if cfg.json {
        let view = json_view(root, cfg);
        serde_json::to_writer_pretty(&mut writer, &view).map_err(io::Error::other)?;
        writeln!(writer)?;
        writer.flush()?;
        return Ok(());
    }

    let root_metas = collect_metas(root, cfg);

    if raw {
        write!(writer, "{}", root.name)?;
    } else if root.is_dir {
        write!(writer, "\x1b[1;34m{}\x1b[0m", root.name)?;
    } else {
        write!(writer, "\x1b[0m{}\x1b[0m", root.name)?;
    }
    write_metadata(&root_metas, raw, &mut writer)?;
    writeln!(writer)?;

    render_children(&root.children, "", cfg, raw, &mut writer)?;

    let summary = format!(
        "[✓] {} {}, {} {} | {}",
        root.file_count,
        if root.file_count == 1 {
            "file"
        } else {
            "files"
        },
        root.dir_count,
        if root.dir_count == 1 {
            "directory"
        } else {
            "directories"
        },
        format_size(root.total_size, DECIMAL)
    );
    if raw {
        writeln!(writer, "\n{}", summary)?;
    } else {
        writeln!(writer, "\n\x1b[90m{}\x1b[0m", summary)?;
    }
    writer.flush()
}

fn json_view(node: &TreeNode, cfg: &Config) -> TreeNode {
    let mut children = Vec::new();
    for child in &node.children {
        if cfg.dirs_only && !child.is_dir {
            continue;
        }
        if let Some(limit) = cfg.limit
            && children.len() >= limit
        {
            break;
        }
        children.push(json_view(child, cfg));
    }
    TreeNode {
        name: node.name.clone(),
        path: node.path.clone(),
        is_dir: node.is_dir,
        size: node.size,
        total_size: node.total_size,
        line_count: node.line_count,
        modified_ago: node.modified_ago.clone(),
        file_count: node.file_count,
        dir_count: node.dir_count,
        children,
        index: HashMap::new(),
    }
}

fn collect_metas(node: &TreeNode, cfg: &Config) -> Vec<(String, &'static str)> {
    let mut metas: Vec<(String, &'static str)> = Vec::new();

    if !node.is_dir && cfg.show_bytes {
        let color = if node.size > 10 * 1024 * 1024 {
            "\x1b[1;31m"
        } else if node.size > 100 * 1024 {
            "\x1b[33m"
        } else {
            "\x1b[90m"
        };
        metas.push((format_size(node.size, DECIMAL), color));
    }

    if node.is_dir && cfg.show_disk {
        metas.push((format_size(node.total_size, DECIMAL), "\x1b[1;33m"));
    }

    if let Some(loc) = node.line_count {
        let text = if loc == 1 {
            "1 line".to_string()
        } else {
            format!("{} lines", loc)
        };
        metas.push((text, "\x1b[35m"));
    }

    if let Some(ref date_str) = node.modified_ago {
        metas.push((date_str.clone(), "\x1b[32m"));
    }

    if node.is_dir && cfg.show_count {
        metas.push((
            format!("[{}f, {}d]", node.file_count, node.dir_count),
            "\x1b[90m",
        ));
    }

    metas
}

fn write_metadata<W: Write>(
    metas: &[(String, &'static str)],
    raw: bool,
    writer: &mut W,
) -> io::Result<()> {
    if metas.is_empty() {
        return Ok(());
    }
    if raw {
        write!(writer, " (")?;
        for (i, (text, _)) in metas.iter().enumerate() {
            if i > 0 {
                write!(writer, ", ")?;
            }
            write!(writer, "{}", text)?;
        }
        write!(writer, ")")?;
    } else {
        write!(writer, " \x1b[90m(")?;
        for (i, (text, color)) in metas.iter().enumerate() {
            if i > 0 {
                write!(writer, ", ")?;
            }
            write!(writer, "{}{}\x1b[0m", color, text)?;
        }
        write!(writer, "\x1b[90m)\x1b[0m")?;
    }
    Ok(())
}

fn render_children<W: Write>(
    children: &[TreeNode],
    prefix: &str,
    cfg: &Config,
    raw: bool,
    writer: &mut W,
) -> io::Result<()> {
    let visible: Vec<&TreeNode> = children
        .iter()
        .filter(|c| !cfg.dirs_only || c.is_dir)
        .collect();
    let count = visible.len();
    let limit = cfg.limit.unwrap_or(usize::MAX);
    let shown = count.min(limit);
    let has_more = count > limit;
    let total_items = shown + if has_more { 1 } else { 0 };

    for (i, child) in visible.iter().take(shown).enumerate() {
        let is_last = i == total_items - 1;
        let branch = if is_last { "└── " } else { "├── " };
        let next_prefix = if is_last {
            format!("{}    ", prefix)
        } else {
            format!("{}│   ", prefix)
        };

        format_node_to(child, cfg, prefix, branch, raw, writer)?;

        if child.is_dir && !child.children.is_empty() {
            render_children(&child.children, &next_prefix, cfg, raw, writer)?;
        }
    }

    if has_more {
        let remaining = count - shown;
        let plural = if remaining == 1 { "item" } else { "items" };
        if raw {
            writeln!(
                writer,
                "{}└── ... (and {} more {})",
                prefix, remaining, plural
            )?;
        } else {
            writeln!(
                writer,
                "{}\x1b[90m└── ... (and {} more {})\x1b[0m",
                prefix, remaining, plural
            )?;
        }
    }
    Ok(())
}

fn format_node_to<W: Write>(
    node: &TreeNode,
    cfg: &Config,
    prefix: &str,
    branch: &str,
    raw: bool,
    writer: &mut W,
) -> io::Result<()> {
    write!(writer, "{}{}", prefix, branch)?;

    if node.is_dir {
        if raw {
            write!(writer, "{}", node.name)?;
        } else {
            write!(writer, "\x1b[1;36m{}\x1b[0m", node.name)?;
        }
    } else if raw {
        write!(writer, "{}", node.name)?;
    } else {
        write!(writer, "\x1b[0m{}\x1b[0m", node.name)?;
    }

    let metas = collect_metas(node, cfg);
    write_metadata(&metas, raw, writer)?;

    writeln!(writer)?;
    Ok(())
}
