use crate::model::Config;
use crate::parse::Expr;
use crate::tree::TreeNode;

fn has_active_filter(cfg: &Config) -> bool {
    match &cfg.expr {
        None => false,
        Some(Expr::And(items)) => !items.is_empty(),
        Some(_) => true,
    }
}

fn cmp_ci(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ai = a.chars().flat_map(|c| c.to_lowercase());
    let mut bi = b.chars().flat_map(|c| c.to_lowercase());
    loop {
        match (ai.next(), bi.next()) {
            (Some(x), Some(y)) => match x.cmp(&y) {
                std::cmp::Ordering::Equal => {}
                ord => return ord,
            },
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            // Deterministic tie-break for names that differ only by case.
            (None, None) => return a.cmp(b),
        }
    }
}

/// Aggregates sizes and counters over the full tree (so `-D`, `-d` and `-n`
/// never corrupt totals), sorts children and trims the tree to `cfg.depth`.
pub fn prune_and_aggregate(node: &mut TreeNode, cfg: &Config) -> bool {
    prune_inner(node, cfg, 0)
}

fn prune_inner(node: &mut TreeNode, cfg: &Config, depth: usize) -> bool {
    if !node.is_dir {
        node.total_size = node.size;
        node.file_count = 1;
        node.dir_count = 0;
        return true;
    }

    let mut keep_children = Vec::new();
    let mut total_bytes = 0;
    let mut files = 0;
    let mut dirs = 0;

    for mut child in std::mem::take(&mut node.children) {
        if prune_inner(&mut child, cfg, depth + 1) {
            total_bytes += child.total_size;
            if child.is_dir {
                dirs += 1 + child.dir_count;
                files += child.file_count;
            } else {
                files += 1;
            }
            keep_children.push(child);
        }
    }

    node.children = keep_children;
    node.total_size = total_bytes;
    node.file_count = files;
    node.dir_count = dirs;
    node.index.clear();

    node.children.sort_by(|a, b| match (a.is_dir, b.is_dir) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => cmp_ci(&a.name, &b.name),
    });

    // Depth only limits what is displayed; aggregates above were computed on
    // the full subtree.
    if let Some(max_depth) = cfg.depth
        && depth >= max_depth
    {
        node.children.clear();
    }

    let should_prune = has_active_filter(cfg) && !cfg.dirs_only && cfg.depth.is_none();
    !(node.children.is_empty() && should_prune)
}
