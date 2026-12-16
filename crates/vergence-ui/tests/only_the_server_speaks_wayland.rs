//! Our programs never speak Wayland: only the display server, which serves
//! other desktops' programs, may depend on a Wayland crate, directly or
//! through another. Read from the workspace's Cargo.lock, so a dependency
//! that brings one in by any road is caught.

use std::collections::{HashMap, HashSet};

/// Crates that are Wayland, or carry it.
fn is_wayland(name: &str) -> bool {
    name.starts_with("wayland-") || name == "smithay" || name.starts_with("smithay-") || name == "winit"
}

/// Each package of the lock file: its name and the names it depends on
/// (versions dropped, so every version of a name counts as one).
fn packages(lock: &str) -> Vec<(String, bool, Vec<String>)> {
    let mut out = Vec::new();
    for block in lock.split("[[package]]").skip(1) {
        let name = block
            .lines()
            .find_map(|l| l.strip_prefix("name = \""))
            .map(|n| n.trim_end_matches('"').to_string())
            .unwrap_or_default();
        // A package of the workspace has no source (registry or git).
        let ours = !block.lines().any(|l| l.starts_with("source = "));
        let deps = block
            .split_once("dependencies = [")
            .map(|(_, rest)| rest.split(']').next().unwrap_or(""))
            .unwrap_or("")
            .lines()
            .filter_map(|l| l.trim().trim_end_matches(',').strip_prefix('"').map(|d| d.trim_end_matches('"')))
            .map(|d| d.split(' ').next().unwrap_or(d).to_string())
            .collect();
        out.push((name, ours, deps));
    }
    out
}

/// Whether `from` reaches a Wayland crate, and by which path.
fn reaches(graph: &HashMap<&str, Vec<&str>>, from: &str) -> Option<Vec<String>> {
    let mut seen = HashSet::new();
    let mut stack = vec![vec![from.to_string()]];
    while let Some(path) = stack.pop() {
        let last = path.last().unwrap().clone();
        if is_wayland(&last) {
            return Some(path);
        }
        if !seen.insert(last.clone()) {
            continue;
        }
        for d in graph.get(last.as_str()).into_iter().flatten() {
            let mut p = path.clone();
            p.push(d.to_string());
            stack.push(p);
        }
    }
    None
}

#[test]
fn no_crate_of_ours_but_the_server_depends_on_wayland() {
    let lock = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock")).unwrap();
    let all = packages(&lock);
    let graph: HashMap<&str, Vec<&str>> =
        all.iter().map(|(n, _, d)| (n.as_str(), d.iter().map(String::as_str).collect())).collect();
    let ours: Vec<&str> = all.iter().filter(|(_, o, _)| *o).map(|(n, ..)| n.as_str()).collect();
    assert!(ours.contains(&"vergence-ui") && ours.contains(&"vergence-server"), "the lock file's workspace: {ours:?}");
    // The server does: it is what other desktops' programs speak Wayland to.
    assert!(reaches(&graph, "vergence-server").is_some(), "the check finds the server's own Wayland");
    let wrong: Vec<String> = ours
        .iter()
        .filter(|n| **n != "vergence-server")
        .filter_map(|n| reaches(&graph, n).map(|p| p.join(" -> ")))
        .collect();
    assert!(wrong.is_empty(), "only the server may depend on Wayland: {wrong:#?}");
}
