//! Cargo package boundaries. See docs/decisions/0001-client-server-boundaries.md.
//! The desktop module rules live in architecture.rs.

#![cfg(target_os = "linux")]
#![expect(clippy::unwrap_used, reason = "missing fields in Cargo metadata format 1 must fail the test")]

use std::collections::{HashMap, HashSet};
use std::process::Command;

use serde_json::{Value, json};

type Packages = &'static [&'static str];

struct Role {
    name: &'static str,
    normal: Packages,
    build: Packages,
    dev: Packages,
}

const DESKTOP: Packages = &["rosier-core", "rosier-store", "rosier-media"];
const HOST: Packages = &["rosier-client", "rosier-ui"];
const INTERFACES: Packages = &["rosier-api", "rosier-core"];

// Adding an edge needs a reason in the decision record and a regression test.
const ROLES: &[Role] = &[
    Role { name: "rosier-core", normal: &[], build: &[], dev: &[] },
    Role { name: "rosier-api", normal: &[], build: &[], dev: &[] },
    Role { name: "rosier-media", normal: &[], build: &[], dev: &[] },
    Role { name: "rosier-store", normal: &["rosier-core", "rosier-media"], build: &[], dev: &[] },
    Role { name: "rosier-server-handlers", normal: INTERFACES, build: &[], dev: &[] },
    Role {
        name: "rosier-server",
        normal: &["rosier-server-handlers", "rosier-api", "rosier-core", "rosier-store", "rosier-media"],
        build: &[],
        dev: &[],
    },
    Role { name: "rosier-client", normal: INTERFACES, build: &[], dev: &[] },
    Role { name: "rosier-ui", normal: &["rosier-client"], build: &[], dev: &[] },
    Role { name: "rosier-web", normal: HOST, build: &[], dev: &[] },
    Role { name: "rosier-android", normal: HOST, build: &[], dev: &[] },
    Role { name: "rosier", normal: DESKTOP, build: &[], dev: &["rosier-media"] },
    Role { name: "rosier-desktop", normal: DESKTOP, build: &[], dev: &[] },
];

const NATIVE_MEDIA: Packages =
    &["libmpv", "libmpv-sys", "mpv", "mpv-sys", "ffmpeg-next", "ffmpeg-sys-next", "turbojpeg-sys", "libwebp-sys"];
const HTTP_SERVERS: Packages = &[
    "actix-http",
    "actix-server",
    "actix-web",
    "axum",
    "axum-core",
    "axum-server",
    "http-server",
    "poem",
    "rocket",
    "rouille",
    "salvo",
    "tide",
    "tiny_http",
    "tower-http",
    "warp",
];

fn forbidden(root: &str, package: &Value, kind: &str) -> bool {
    let name = package["name"].as_str().unwrap();
    let categories = package["categories"].as_array().unwrap();
    let leaf = matches!(root, "rosier-core" | "rosier-api");
    let remote = matches!(root, "rosier-client" | "rosier-ui" | "rosier-web" | "rosier-android");
    let desktop = matches!(root, "rosier" | "rosier-desktop");
    if matches!(name, "rosier-server" | "rosier-server-handlers") && root != "rosier-server" {
        return true;
    }
    let local = matches!(name, "rosier" | "rosier-desktop" | "rosier-store" | "rosier-media");
    if (remote || leaf || root == "rosier-server-handlers") && (local || NATIVE_MEDIA.contains(&name)) {
        return true;
    }
    if matches!(name, "rusqlite" | "libsqlite3-sys" | "sqlite" | "sqlx" | "diesel") {
        // layered.rs reads the preview in a .clip file's embedded SQLite database, with rusqlite
        // and the SQLite it builds. What those depend on is checked as usual.
        if root == "rosier-media" && kind == "normal" && matches!(name, "rusqlite" | "libsqlite3-sys") {
            return false;
        }
        return !desktop && root != "rosier-store";
    }
    if name.starts_with("gpui") {
        return !desktop && !matches!(root, "rosier-ui" | "rosier-web" | "rosier-android");
    }
    // Also catch frameworks that declare their purpose under a new package name. One that says it
    // is a client too, as hyper does under reqwest, is what a remote host calls the API with.
    let says = |of: &str| {
        categories.iter().any(|c| c == &format!("web-programming::{of}"))
            || package["keywords"].as_array().is_some_and(|words| words.iter().any(|w| w == of))
    };
    let server = HTTP_SERVERS.contains(&name) || (says("http-server") && !says("http-client"));
    if (leaf || remote) && server {
        return true;
    }
    leaf && (matches!(
        name,
        "tokio" | "async-std" | "smol" | "reqwest" | "http" | "hyper" | "image" | "notify" | "jwalk"
    ) || categories.iter().any(|c| {
        matches!(
            c.as_str().unwrap().split("::").next().unwrap(),
            "gui" | "network-programming" | "web-programming" | "database" | "multimedia" | "filesystem"
        )
    }))
}

struct Edge<'a> {
    to: &'a str,
    kind: &'a str,
    target: Option<&'a str>,
}

// Keys are opaque package IDs. A dependency's local name can be an alias,
// and two versions of a package can have different outgoing edges.
struct Graph<'a> {
    members: Vec<&'a str>,
    packages: HashMap<&'a str, &'a Value>,
    edges: HashMap<&'a str, Vec<Edge<'a>>>,
}

impl<'a> Graph<'a> {
    fn read(metadata: &'a Value) -> Self {
        let members = metadata["workspace_members"].as_array().unwrap().iter().map(|id| id.as_str().unwrap()).collect();
        let mut packages = HashMap::new();
        for package in metadata["packages"].as_array().unwrap() {
            packages.insert(package["id"].as_str().unwrap(), package);
        }
        let mut edges = HashMap::new();
        for node in metadata["resolve"]["nodes"].as_array().unwrap() {
            let mut outgoing = Vec::new();
            for dep in node["deps"].as_array().unwrap() {
                for entry in dep["dep_kinds"].as_array().unwrap() {
                    outgoing.push(Edge {
                        to: dep["pkg"].as_str().unwrap(),
                        kind: entry["kind"].as_str().unwrap_or("normal"),
                        target: entry["target"].as_str(),
                    });
                }
            }
            edges.insert(node["id"].as_str().unwrap(), outgoing);
        }
        Self { members, packages, edges }
    }

    fn name(&self, id: &str) -> &str {
        self.packages[id]["name"].as_str().unwrap()
    }

    fn path(&self, ids: &[&str], to: &str) -> String {
        ids.iter().copied().chain([to]).map(|id| self.name(id)).collect::<Vec<_>>().join(" -> ")
    }

    fn violations(&self, per_target: bool) -> Vec<String> {
        let mut errors = Vec::new();
        // Combining targets can invent a path whose edges never coexist.
        let mut visited = HashSet::new();
        if per_target
            && let Some(cycle) = self.members.iter().find_map(|id| self.cycle(id, &mut Vec::new(), &mut visited))
        {
            errors.push(format!("dependency cycle: {cycle}"));
        }
        for &id in &self.members {
            let name = self.name(id);
            let Some(role) = ROLES.iter().find(|role| role.name == name) else {
                errors.push(format!("unclassified workspace package {name}"));
                continue;
            };
            let mut seen = HashSet::new();
            for edge in &self.edges[id] {
                let allowed = match edge.kind {
                    "normal" => role.normal,
                    "build" => role.build,
                    "dev" => role.dev,
                    kind => {
                        errors.push(format!("{name} has an unknown dependency kind {kind}"));
                        continue;
                    }
                };
                let to = self.name(edge.to);
                if (self.members.contains(&edge.to) && !allowed.contains(&to))
                    || forbidden(name, self.packages[edge.to], edge.kind)
                {
                    let target = edge.target.map_or(String::new(), |t| format!(" for {t}"));
                    errors.push(format!("forbidden {} dependency{target}: {name} -> {to}", edge.kind));
                    continue;
                }
                // These adapters own their SQLite dependencies. Check each under its own role.
                let adapter = matches!((name, to), ("rosier-server", "rosier-store" | "rosier-media"));
                if per_target && !adapter {
                    self.walk(&mut vec![id, edge.to], &mut seen, &mut errors);
                }
            }
        }
        errors
    }

    // Include dev edges between members. Cargo can accept cycles through tests.
    fn cycle(&self, id: &'a str, path: &mut Vec<&'a str>, seen: &mut HashSet<&'a str>) -> Option<String> {
        if let Some(start) = path.iter().position(|&p| p == id) {
            return Some(self.path(&path[start..], id));
        }
        if !seen.insert(id) {
            return None;
        }
        path.push(id);
        for edge in &self.edges[id] {
            if self.members.contains(&edge.to)
                && let Some(cycle) = self.cycle(edge.to, path, seen)
            {
                return Some(cycle);
            }
        }
        path.pop();
        None
    }

    fn walk(&self, path: &mut Vec<&'a str>, seen: &mut HashSet<&'a str>, errors: &mut Vec<String>) {
        let id = *path.last().unwrap();
        if !seen.insert(id) {
            return;
        }
        for edge in &self.edges[id] {
            // Cargo does not inherit a dependency's test dependencies.
            if edge.kind == "dev" {
                continue;
            }
            if forbidden(self.name(path[0]), self.packages[edge.to], edge.kind) {
                errors.push(format!("forbidden transitive dependency: {}", self.path(path, edge.to)));
                continue;
            }
            path.push(edge.to);
            self.walk(path, seen, errors);
            path.pop();
        }
    }
}

// The release targets, the FreeBSD branch in the desktop manifest and the two remote hosts.
const TARGETS: &[&str] = &[
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-unknown-linux-musl",
    "aarch64-unknown-linux-musl",
    "x86_64-pc-windows-msvc",
    "aarch64-pc-windows-msvc",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
    "x86_64-unknown-freebsd",
    "wasm32-unknown-unknown",
    "aarch64-linux-android",
    "x86_64-linux-android",
];

fn check_metadata(target: Option<&str>, features: &[&str]) -> HashSet<String> {
    let mut cargo = Command::new(env!("CARGO"));
    cargo.current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    cargo.args(["metadata", "--format-version", "1", "--offline", "--locked"]).args(features);
    if let Some(triple) = target {
        cargo.args(["--filter-platform", triple]);
    }
    let output = cargo.output().unwrap();
    assert!(output.status.success(), "{cargo:?} failed: {}", String::from_utf8_lossy(&output.stderr));
    let metadata = serde_json::from_slice(&output.stdout).unwrap();
    let graph = Graph::read(&metadata);
    let errors = graph.violations(target.is_some());
    assert!(errors.is_empty(), "{cargo:?}\n{}", errors.join("\n"));
    graph.members.iter().flat_map(|id| &graph.edges[id]).filter_map(|e| e.target.map(String::from)).collect()
}

#[test]
fn workspace_dependencies_follow_their_roles() {
    // Include optional edges even on targets outside our build matrix.
    let mut uncovered = check_metadata(None, &["--all-features"]);
    for target in TARGETS {
        for condition in check_metadata(Some(target), &["--all-features"]) {
            uncovered.remove(&condition);
        }
        check_metadata(Some(target), &["--features", "rosier/vendored-turbojpeg"]);
    }
    assert!(uncovered.is_empty(), "add a real target to TARGETS for {uncovered:?}");
}

// A small slice of metadata format 1. Use unrelated local names to exercise renames.
fn fixture(members: &[&str], edges: &[(&str, &str)]) -> Value {
    let mut packages = Vec::new();
    let mut nodes = Vec::new();
    let id = |name: &str| format!("pkg:{name}");
    let mut names = members.to_vec();
    for &(_, to) in edges {
        if !names.contains(&to) {
            names.push(to);
        }
    }
    for name in names {
        packages.push(json!({"id": id(name), "name": name, "categories": []}));
        let mut deps = Vec::new();
        for &(from, to) in edges {
            if from == name {
                let alias = format!("alias_{}", deps.len());
                deps.push(json!({"name": alias, "pkg": id(to), "dep_kinds": [{"kind": null, "target": null}]}));
            }
        }
        nodes.push(json!({"id": id(name), "deps": deps}));
    }
    let workspace: Vec<_> = members.iter().map(|name| id(name)).collect();
    json!({"workspace_members": workspace, "packages": packages, "resolve": {"nodes": nodes}})
}

#[test]
fn ui_cannot_import_sql_under_an_alias() {
    let data = fixture(&["rosier-ui"], &[("rosier-ui", "rusqlite")]);
    assert_eq!(Graph::read(&data).violations(true), ["forbidden normal dependency: rosier-ui -> rusqlite"]);
}

#[test]
fn only_server_startup_can_wire_storage() {
    let data = fixture(
        &["rosier-server", "rosier-server-handlers", "rosier-store"],
        &[("rosier-server", "rosier-store"), ("rosier-server-handlers", "rosier-store"), ("rosier-store", "rusqlite")],
    );
    assert_eq!(
        Graph::read(&data).violations(true),
        ["forbidden normal dependency: rosier-server-handlers -> rosier-store"]
    );
}

#[test]
fn a_cycle_names_the_whole_path() {
    let data =
        fixture(&["rosier-ui", "rosier-client"], &[("rosier-ui", "rosier-client"), ("rosier-client", "rosier-ui")]);
    let errors = Graph::read(&data).violations(true);
    assert!(errors.iter().any(|e| e == "dependency cycle: rosier-ui -> rosier-client -> rosier-ui"), "{errors:?}");
}

#[test]
fn every_member_needs_a_role_even_without_edges() {
    let data = fixture(&["rosier-new"], &[]);
    assert_eq!(Graph::read(&data).violations(true), ["unclassified workspace package rosier-new"]);
}

#[test]
fn each_kind_needs_permission_even_on_one_target() {
    let mut data = fixture(&["rosier-ui", "rosier-client"], &[("rosier-ui", "rosier-client")]);
    data["resolve"]["nodes"][0]["deps"][0]["dep_kinds"] = json!([
        {"kind": null, "target": null},
        {"kind": "build", "target": "wasm32-unknown-unknown"},
        {"kind": "dev", "target": null}
    ]);
    assert_eq!(
        Graph::read(&data).violations(true),
        [
            "forbidden build dependency for wasm32-unknown-unknown: rosier-ui -> rosier-client",
            "forbidden dev dependency: rosier-ui -> rosier-client"
        ]
    );
}

#[test]
fn a_remote_host_cannot_pull_native_code_through_an_external_crate() {
    for name in ["rusqlite", "rosier-store", "rosier-media", "rosier-server", "rosier", "libmpv-sys"] {
        let data = fixture(&["rosier-android"], &[("rosier-android", "adapter"), ("adapter", name)]);
        assert_eq!(
            Graph::read(&data).violations(true),
            [format!("forbidden transitive dependency: rosier-android -> adapter -> {name}")]
        );
    }
}

#[test]
fn transitive_checks_follow_cargos_dependency_kinds() {
    let mut data = fixture(&["rosier-web"], &[("rosier-web", "adapter"), ("adapter", "rusqlite")]);
    data["resolve"]["nodes"][1]["deps"][0]["dep_kinds"][0]["kind"] = json!("dev");
    assert!(Graph::read(&data).violations(true).is_empty());
    data["resolve"]["nodes"][1]["deps"][0]["dep_kinds"][0]["kind"] = json!("build");
    assert_eq!(
        Graph::read(&data).violations(true),
        ["forbidden transitive dependency: rosier-web -> adapter -> rusqlite"]
    );
}

#[test]
fn gpui_and_http_stay_in_their_adapters() {
    for (root, name) in [
        ("rosier-core", "gpui"),
        ("rosier-api", "gpui_platform"),
        ("rosier-api", "hyper"),
        ("rosier-api", "tokio"),
        ("rosier-api", "rusqlite"),
        ("rosier-store", "gpui"),
        ("rosier-server", "gpui"),
        ("rosier-core", "axum"),
        ("rosier-ui", "axum-server"),
        ("rosier-client", "actix-web"),
    ] {
        let data = fixture(&[root], &[(root, name)]);
        assert_eq!(Graph::read(&data).violations(true), [format!("forbidden normal dependency: {root} -> {name}")]);
    }
    let mut data = fixture(&["rosier-client"], &[("rosier-client", "adapter"), ("adapter", "other-server")]);
    data["packages"][2]["categories"] = json!(["web-programming::http-server"]);
    assert_eq!(
        Graph::read(&data).violations(true),
        ["forbidden transitive dependency: rosier-client -> adapter -> other-server"]
    );
    // hyper serves and calls. A client that calls the API through it is allowed.
    let mut data = fixture(&["rosier-client"], &[("rosier-client", "hyper")]);
    data["packages"][1]["categories"] = json!(["web-programming::http-client", "web-programming::http-server"]);
    assert!(Graph::read(&data).violations(true).is_empty());
}

#[test]
fn portable_views_and_handlers_share_the_interfaces() {
    let data = fixture(
        &[
            "rosier-web",
            "rosier-android",
            "rosier-ui",
            "rosier-client",
            "rosier-api",
            "rosier-core",
            "rosier-server",
            "rosier-server-handlers",
        ],
        &[
            ("rosier-web", "rosier-ui"),
            ("rosier-android", "rosier-client"),
            ("rosier-ui", "gpui"),
            ("rosier-ui", "rosier-client"),
            ("rosier-client", "rosier-api"),
            ("rosier-client", "rosier-core"),
            ("rosier-server", "rosier-server-handlers"),
            ("rosier-server-handlers", "axum"),
            ("rosier-server-handlers", "rosier-api"),
            ("rosier-server-handlers", "rosier-core"),
        ],
    );
    assert_eq!(Graph::read(&data).violations(true), Vec::<String>::new());
}

#[test]
fn only_the_clip_reader_needs_sql_in_media() {
    let mut data = fixture(&["rosier-media"], &[("rosier-media", "rusqlite")]);
    assert!(Graph::read(&data).violations(true).is_empty());
    data["resolve"]["nodes"][0]["deps"][0]["dep_kinds"][0]["kind"] = json!("dev");
    assert_eq!(Graph::read(&data).violations(true), ["forbidden dev dependency: rosier-media -> rusqlite"]);
    // The SQLite under rusqlite is the clip reader's too, and nothing else below it is let through.
    let sqlite = &[("rosier-media", "rusqlite"), ("rusqlite", "libsqlite3-sys")];
    assert!(Graph::read(&fixture(&["rosier-media"], sqlite)).violations(true).is_empty());
    let below = fixture(&["rosier-media"], &[("rosier-media", "rusqlite"), ("rusqlite", "gpui")]);
    assert_eq!(
        Graph::read(&below).violations(true),
        ["forbidden transitive dependency: rosier-media -> rusqlite -> gpui"]
    );
}
