//! G-1：依赖方向契约（architecture layers guard）。
//!
//! 解析 10 个 crate 的 `Cargo.toml`，把「依赖只能从上向下」写成断言。
//! 目标：任何新的违规依赖边直接 fail；既有违规登记进 `KNOWN_VIOLATIONS` 白名单，
//! 修完一条就删一条（白名单同时断言其仍然存在，避免边被误修后名单不更新）。
//!
//! 规则来源：`docs/backend-layering-contract.md` §4「依赖方向」+
//! `docs/architecture-target.md`；完整违规清单见架构审查报告 §1.2（V1~V9）。
//!
//! 注意：本文件是**测试**，只读仓库文件，不依赖任何第三方 TOML 解析器
//! （`Cargo.toml` 结构固定为 `[dependencies]` 下每行一个 `name = ...`）。

use std::path::{Path, PathBuf};

/// 内部 workspace crate 名单（固定 11 个，改名/增删需同步这里）。
/// `sousou-bootstrap`（2026-12-27，A-6）是纯叶子引导层：只依赖 rustls。
const CRATES: [&str; 11] = [
    "sousou-core",
    "sousou-bootstrap",
    "sousou-storage",
    "sousou-algo",
    "sousou-index",
    "sousou-crawler",
    "sousou-payments",
    "sousou-bot",
    "sousou-admin",
    "sousou-server",
    "sousou-agent",
];

/// 允许的正式依赖边（`[dependencies]`，不含 dev-dependencies）。
///
/// 分层口径（见 `docs/backend-layering-contract.md` §4）：
/// - `core` 是唯一纯叶节点，不依赖任何 workspace crate；
/// - `storage` / `algo` / `index` / `crawler` / `payments` 是基础设施适配层，
///   只向下依赖，不向上依赖接入/编排层；
/// - `bot` 是 Telegram 接入层，`admin` 是 HTTP 接入层，`server` 是入口组合根；
/// - `admin` 与 `bot` **平级**，不得互相依赖（V1）；
/// - `bot` 作为接入层不得直接依赖 `algo` / `index` / `crawler` / `payments`（V2~V5）；
/// - `admin` 作为 HTTP 接入层不得直接依赖 `algo` / `crawler` / `payments`（V6~V8）；
/// - `crawler` 不得依赖 `index`（V9，infra 内部夫妻共生）。
const ALLOWED: &[(&str, &str)] = &[
    // 引导层（A-6）：bootstrap 是叶子（只依赖 rustls，无内部 crate 依赖）
    ("sousou-index", "sousou-bootstrap"),
    ("sousou-crawler", "sousou-bootstrap"),
    ("sousou-payments", "sousou-bootstrap"),
    ("sousou-server", "sousou-bootstrap"),
    ("sousou-agent", "sousou-bootstrap"),
    // 基础设施适配层
    ("sousou-storage", "sousou-core"),
    ("sousou-algo", "sousou-core"),
    ("sousou-index", "sousou-core"),
    ("sousou-index", "sousou-algo"),
    ("sousou-crawler", "sousou-core"),
    ("sousou-crawler", "sousou-algo"),
    ("sousou-payments", "sousou-core"),
    // 接入 / 编排层
    ("sousou-bot", "sousou-core"),
    ("sousou-admin", "sousou-core"),
    ("sousou-agent", "sousou-core"),
    // 组合根
    ("sousou-server", "sousou-core"),
    ("sousou-server", "sousou-storage"),
    ("sousou-server", "sousou-algo"),
    ("sousou-server", "sousou-index"),
    ("sousou-server", "sousou-crawler"),
    ("sousou-server", "sousou-bot"),
    ("sousou-server", "sousou-admin"),
    ("sousou-server", "sousou-payments"),
];

/// 既有违规边白名单（按架构审查报告 §1.2 的 V1~V9 登记）。
///
/// 语义：
/// - 这些边**当前存在**，测试断言它们「仍在白名单里且确实存在」（存在性断言），
///   防止某条边被修好后白名单忘记删（白名单只减不增）。
/// - **任何不在 ALLOWED 且不在本白名单的正式依赖边 → 测试直接 fail。**
/// - 修完一条 → 从本数组删掉。（每删一条后面跟一句注释说明工单号。）
const KNOWN_VIOLATIONS: &[(&str, &str)] = &[
    // V1 (P0) admin → bot：admin（HTTP 接入层）反向依赖 bot（Telegram 接入层）。工单 A-4。
    ("sousou-admin", "sousou-bot"),
    // V2 (P1) bot → algo：接入层直接调算法层。工单 A-?（bot 依赖收敛）
    ("sousou-bot", "sousou-algo"),
    // V3 (P1) bot → crawler：接入层直接依赖采集基础设施。
    ("sousou-bot", "sousou-crawler"),
    // V4 (P1) bot → index：接入层直接持有 SearchEngine。
    ("sousou-bot", "sousou-index"),
    // V5 (P2) bot → payments：接入层直接持有 PaymentService。
    ("sousou-bot", "sousou-payments"),
    // V6 (P2) admin → algo：HTTP 接入层直接跑算法。
    ("sousou-admin", "sousou-algo"),
    // V7 (P2) admin → crawler：HTTP 接入层直接操作采集配置/队列。
    ("sousou-admin", "sousou-crawler"),
    // V8 (P2) admin → payments：HTTP 接入层直接持有 PaymentService。
    ("sousou-admin", "sousou-payments"),
    // V8b (P2) admin → index：HTTP 接入层直接 `use sousou_index::SearchEngine`（lib.rs:12）。
    ("sousou-admin", "sousou-index"),
];

/// 内部 crate 间**必须不存在**的边（未来新代码不得引入；即使白名单有也不能再新增）。
/// 这是「反向边」的硬禁止表：任何新增都不允许，白名单里已有的等待整改消化。
const FORBIDDEN_NEW_EDGES: &[(&str, &str)] = &[
    ("sousou-admin", "sousou-bot"), // V1：平级，不得互依
    ("sousou-bot", "sousou-admin"), // 反向同样禁止
    ("sousou-bot", "sousou-algo"),
    ("sousou-bot", "sousou-index"),
    ("sousou-bot", "sousou-crawler"),
    ("sousou-bot", "sousou-payments"),
    ("sousou-admin", "sousou-algo"),
    ("sousou-admin", "sousou-index"),
    ("sousou-admin", "sousou-crawler"),
    ("sousou-admin", "sousou-payments"),
    ("sousou-crawler", "sousou-index"),
    ("sousou-algo", "sousou-index"), // algo 不向上依赖 index
    // NOTE: core 不得依赖任何 workspace crate —— 由 `leaf_and_isolated_crates_stay_leaf` 断言兜住
    //      （原先这里写过一条 ("sousou-core", "sousou-") 的精确匹配死规则，永远不会命中，已删）。
];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/")
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

/// 读取 `[dependencies]` 段的内部 crate 依赖（`sousou-*` 开头）。
/// 返回 `crate -> Vec<依赖 crate>`。
fn formal_deps(crate_name: &str) -> Vec<String> {
    let path = workspace_root()
        .join("crates")
        .join(crate_name)
        .join("Cargo.toml");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
        .replace("\r\n", "\n");

    let mut in_deps = false;
    let mut deps = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            in_deps = line == "[dependencies]";
            continue;
        }
        if !in_deps || line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((name, _)) = line.split_once('=') {
            let name = name.trim().trim_end_matches(".workspace");
            if name.starts_with("sousou-") {
                deps.push(name.to_string());
            }
        }
    }
    deps
}

fn all_formal_edges() -> Vec<(&'static str, String)> {
    let mut edges = Vec::new();
    for c in CRATES {
        for d in formal_deps(c) {
            edges.push((c, d));
        }
    }
    edges
}

fn is_allowed(from: &str, to: &str) -> bool {
    ALLOWED
        .iter()
        .any(|(f, t)| *f == from && *t == to)
}

fn is_known_violation(from: &str, to: &str) -> bool {
    KNOWN_VIOLATIONS.iter().any(|(f, t)| *f == from && *t == to)
}

/// 核心断言：正式依赖边必须 ∈ ALLOWED ∪ KNOWN_VIOLATIONS。
#[test]
fn dependency_edges_are_layered_downward_only() {
    let mut unexpected = Vec::new();
    for (from, to) in all_formal_edges() {
        if !is_allowed(from, &to) && !is_known_violation(from, &to) {
            unexpected.push(format!("{from} -> {to}"));
        }
    }
    assert!(
        unexpected.is_empty(),
        "发现未登记的违规依赖边（向上依赖 / 新增反向边）。\n\
         若这是有意引入的新分层，先改 docs/backend-layering-contract.md §4 并在 ALLOWED 里登记；\n\
         否则请改为向下依赖。违规边: {unexpected:?}"
    );
}

/// 白名单里的每条边必须仍然存在（修好后要从 KNOWN_VIOLATIONS 删除）。
#[test]
fn known_violations_are_still_present() {
    let edges: Vec<(String, String)> = all_formal_edges()
        .into_iter()
        .map(|(f, d)| (f.to_string(), d))
        .collect();
    let mut stale = Vec::new();
    for (from, to) in KNOWN_VIOLATIONS {
        if !edges.iter().any(|(f, d)| f == from && d == to) {
            stale.push(format!("{from} -> {to}"));
        }
    }
    assert!(
        stale.is_empty(),
        "KNOWN_VIOLATIONS 里的这些边已经不存在了，请删掉白名单条目（白名单只减不增）: {stale:?}"
    );
}

/// 硬禁止边：无论是白名单外新增，还是白名单内已有，只要出现在 FORBIDDEN_NEW_EDGES
/// 就必须已经被登记（当前等于 KNOWN_VIOLATIONS 里的部分）。此断言防止「白名单扩容」。
#[test]
fn forbidden_edges_cannot_be_added() {
    // 所有 forbidden 边里，只有 KNOWN_VIOLATIONS 已存的允许暂存；其余必须为 0。
    let mut leaks = Vec::new();
    for (from, to) in all_formal_edges() {
        if FORBIDDEN_NEW_EDGES.iter().any(|(f, t)| *f == from && *t == to)
            && !is_known_violation(from, &to)
        {
            leaks.push(format!("{from} -> {to}"));
        }
    }
    assert!(
        leaks.is_empty(),
        "出现新的硬禁止依赖边: {leaks:?}"
    );
}

/// 反向边不允许「新长出来」：`sousou-core` 不得依赖 workspace crate；
/// `sousou-agent` 除 core 外不得依赖任何 crate（当前是孤立适配点）。
#[test]
fn leaf_and_isolated_crates_stay_leaf() {
    let core_deps = formal_deps("sousou-core");
    assert!(
        core_deps.is_empty(),
        "sousou-core 必须是纯叶节点，但发现了依赖: {core_deps:?}"
    );
    let boot_deps = formal_deps("sousou-bootstrap");
    assert!(
        boot_deps.is_empty(),
        "sousou-bootstrap 必须是纯叶节点（只依赖 rustls），但发现了: {boot_deps:?}"
    );
    let agent_deps = formal_deps("sousou-agent");
    assert!(
        agent_deps.iter().all(|d| d == "sousou-bootstrap"),
        "sousou-agent 只能依赖 sousou-bootstrap（A-6 后不再依赖 core），但发现了: {agent_deps:?}"
    );
}

/// dev-dependencies 不应成为绕过分层的手段：
/// 仅允许「infra 层 crate 在 dev-deps 里用 `sousou-storage`」做双后端契约测试。
/// （当前白名单镜像：algo / bot / crawler / index / payments 各 1 条。）
#[test]
fn dev_dependencies_do_not_bypass_layers() {
    let mut bad = Vec::new();
    for c in CRATES {
        let path = workspace_root()
            .join("crates")
            .join(c)
            .join("Cargo.toml");
        let text = std::fs::read_to_string(&path).unwrap();
        let mut in_dev = false;
        for raw in text.lines() {
            let line = raw.trim();
            if line.starts_with('[') {
                in_dev = line.starts_with("[dev-dependencies");
                continue;
            }
            if !in_dev || line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((name, _)) = line.split_once('=') {
                let name = name.trim().trim_end_matches(".workspace");
                if !name.starts_with("sousou-") {
                    continue;
                }
                let allowed_dev = (name == "sousou-storage"
                    && matches!(c, "sousou-algo" | "sousou-bot" | "sousou-crawler" | "sousou-index" | "sousou-payments"))
                    // A-7（2026-12-27）：crawler 的正式依赖已去 sousou-index（改 Arc<dyn IndexPort>）；
                    // `tests/crawler_contract/incremental_sync.rs` 仍需真 SearchEngine 验证
                    // 增量同步/发布口端到端（fixture 即实现），故仅 dev-dependency 保留。
                    || (name == "sousou-index" && c == "sousou-crawler");
                if !allowed_dev {
                    bad.push(format!("{c} [dev] -> {name}"));
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "dev-dependencies 不能用于绕过分层（仅 infra 用 sousou-storage 做双后端测试；crawler 测试允许 sousou-index 作 IndexPort 夹具）: {bad:?}"
    );
}

// ---------------------------------------------------------------------------
// C-1（2026-12-27）：源码级 `use` 白名单（补齐只看 Cargo.toml 的盲区）
//
// G-1 只解析 Cargo.toml，看不到「同 crate 内的模块越层」：例如
// `features/*` 直接 `use crate::handlers::BotRuntimeContext`（见
// docs/backend-layering-contract.md §4.7）。本测试扫源码文本，对已存在的
// 越层引用登记白名单；**新出现即 fail**。白名单只减不增。
// ---------------------------------------------------------------------------

/// 已知的模块级越层引用（文件相对 `crates/sousou-bot/src/` 的路径）。
/// 每修掉一个文件，就从这里删掉该行。
const KNOWN_UPWARD_IMPORTS: &[&str] = &[
    // 2026-12-27：A-2 把 BotRuntimeContext 迁到 context.rs 后，features/actions/menu
    // 的 `crate::handlers::BotRuntimeContext` 全部改 `crate::context::BotRuntimeContext`；
    // 白名单清零。新增向上引用（features/actions/menu 里出现 `crate::handlers::`）直接 fail。
];

fn collect_bot_src_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_bot_src_files(&p, out);
        } else if p.extension().and_then(|s| s.to_str()) == Some("rs") {
            out.push(p);
        }
    }
}

/// 任一文件里出现 `crate::handlers::` 就算「向上引用 handlers」。
/// `result_views/*` 必须为 0（§4.7 硬禁令），其它模块只允许白名单内文件。
#[test]
fn bot_module_upward_imports_are_whitelisted() {
    let root = workspace_root();
    let src = root.join("crates").join("sousou-bot").join("src");
    // §4.7 只约束这四个模块（features / result_views / actions / menu）：
    // 它们不得 `use crate::handlers::*`。顶层接入模块（callbacks.rs / jobs.rs /
    // group_modules.rs / render_frame.rs / handlers/* 等）本身属于接入层，允许引用。
    let mut files = Vec::new();
    for sub in ["features", "result_views", "actions", "menu"] {
        collect_bot_src_files(&src.join(sub), &mut files);
    }
    // 以及顶层 menu.rs（facade 文件）
    files.push(src.join("menu.rs"));

    let mut unexpected = Vec::new();
    for f in &files {
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        if !text.contains("crate::handlers::") {
            continue;
        }
        let rel = f.strip_prefix(&src).unwrap_or(f).to_string_lossy().replace(char::from(92u8), "/");
        // result_views 是渲染层，任何 `crate::handlers::` 引用都直接违规
        if rel.starts_with("result_views/") {
            unexpected.push(format!("{rel}（result_views 不得引用 handlers，§4.7）"));
            continue;
        }
        if !KNOWN_UPWARD_IMPORTS.contains(&rel.as_str()) {
            unexpected.push(rel);
        }
    }
    assert!(
        unexpected.is_empty(),
        "出现新的模块级向上引用 `crate::handlers::`（违反 docs/backend-layering-contract.md §4.7）：{unexpected:?}\n\
         修复方向：改用 `&dyn crate::context::CapabilityContext`，或把该类型挪到中性模块。\n\
         如属既有违规，请先登记进 KNOWN_UPWARD_IMPORTS（白名单只减不增）。"
    );
}

/// 白名单里的文件必须仍然真的含该引用（修好后要删白名单条目；防名单只增不减）。
#[test]
fn known_upward_imports_are_still_present() {
    let root = workspace_root();
    let src = root.join("crates").join("sousou-bot").join("src");
    let mut stale = Vec::new();
    for rel in KNOWN_UPWARD_IMPORTS {
        let p = src.join(rel);
        match std::fs::read_to_string(&p) {
            Ok(t) if t.contains("crate::handlers::") => {}
            _ => stale.push(*rel),
        }
    }
    assert!(
        stale.is_empty(),
        "KNOWN_UPWARD_IMPORTS 里这些文件已不再引用 crate::handlers::，请从白名单删除：{stale:?}"
    );
}

/// handlers 不得直接写 storage（§4.7 A-4，2026-12-28 守卫）：写库只经 features 写入口。
///
/// 只查 `handlers/` 生产代码（`#[cfg(test)]` 之后的测试段不算）；只认 `storage.<写动词>`
/// 的调用形状 —— 读方法不受限（handlers 读库是正常的）。写动词用前缀表，避免漏掉新写的
/// `upsert_*` / `record_*` / `set_*` / `add_*` 等。
#[test]
fn handlers_do_not_write_storage_directly() {
    const WRITE_VERBS: &[&str] = &[
        "put_", "upsert_", "record_", "save_", "delete_", "insert_", "set_", "update_",
        "create_", "remove_", "add_", "incr_", "complete_", "finish_", "replace_",
    ];
    let root = workspace_root();
    let src = root.join("crates").join("sousou-bot").join("src").join("handlers");
    let mut hits = Vec::new();
    let mut files = Vec::new();
    collect_bot_src_files(&src, &mut files);
    for f in &files {
        // `tests.rs` / `*_tests.rs` 本身就是测试文件（由 `#[cfg(test)] mod tests;` 挂上），
        // 里面 `#[cfg(test)]` 标记在内嵌 mod 上而不是文件级，按文件名排除。
        let name = f.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if name == "tests.rs" || name.ends_with("_tests.rs") || name.starts_with("test_") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        // 只看测试段之前的生产代码（文件里若没有 #[cfg(test)] 就是全文）。
        let prod = text.split("#[cfg(test)]").next().unwrap_or("");
        for (ln, line) in prod.lines().enumerate() {
            let Some(at) = line.find("storage.") else { continue };
            let rest = &line[at + "storage.".len()..];
            let Some(name) = rest.split('(').next() else { continue };
            let name = name.trim();
            if WRITE_VERBS.iter().any(|v| name.starts_with(v)) {
                hits.push(format!("{}:{} {name}", f.display(), ln + 1));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "handlers 不得直接调 storage 写方法（§4.7 A-4）：改走 features 写入口，见 docs/backend-layering-contract.md：{hits:?}"
    );
}

/// result_views 不得依赖 features / handlers / actions（§4.7 硬禁令，零容忍）。
#[test]
fn result_views_never_imports_upward() {
    let root = workspace_root();
    let src = root.join("crates").join("sousou-bot").join("src").join("result_views");
    let mut hits = Vec::new();
    let mut files = Vec::new();
    collect_bot_src_files(&src, &mut files);
    for f in &files {
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        for needle in ["crate::features::", "crate::actions::", "crate::handlers::"] {
            if text.contains(needle) {
                hits.push(format!("{} contains {needle}", f.display()));
            }
        }
    }
    assert!(hits.is_empty(), "result_views 不得向上依赖: {hits:?}");
}

// ---------------------------------------------------------------------------
// C-1b（2026-12-27，方案 B）：admin 只能通过 `sousou_bot::admin_api` 调用 bot
//
// `sousou-admin` → `sousou-bot` 的 Cargo 边仍在（bot 的预览/绑定/推送能力
// 无法下沉 core）；把这条反向依赖收敛成一个**显式唯一的契约面**：
// admin 所有对 `sousou_bot::` 的引用都必须走 `sousou_bot::admin_api::*`。
// 无论新增什么 cross-crate 调用都会 fail，迫使走 admin_api（并在此登记）。
// ---------------------------------------------------------------------------

/// admin 源码里出现 `sousou_bot::` 时，只允许这条前缀（其它一律 fail）。
const ADMIN_BOT_CONTRACT_PREFIX: &str = "sousou_bot::admin_api::";

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_rs_files(&p, out);
        } else if p.extension().and_then(|s| s.to_str()) == Some("rs") {
            out.push(p);
        }
    }
}

/// admin 只能经 `sousou_bot::admin_api::*` 访问 bot（方案 B 的唯一契约面）。
#[test]
fn admin_talks_to_bot_only_through_admin_api() {
    let root = workspace_root();
    let src = root.join("crates").join("sousou-admin").join("src");
    let mut files = Vec::new();
    collect_rs_files(&src, &mut files);

    let mut violations = Vec::new();
    for f in &files {
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        for (i, line) in text.lines().enumerate() {
            let trimmed = line.trim_start();
            // 注释里提到不算（含 doc 注释）
            if trimmed.starts_with("//") {
                continue;
            }
            let mut rest = line;
            while let Some(pos) = rest.find("sousou_bot::") {
                let tail = &rest[pos..];
                if !tail.starts_with(ADMIN_BOT_CONTRACT_PREFIX) {
                    let rel = f.strip_prefix(&root).unwrap_or(f).to_string_lossy().replace(char::from(92u8), "/");
                    violations.push(format!("{rel}:{}: {}", i + 1, trimmed.chars().take(120).collect::<String>()));
                }
                rest = &rest[pos + "sousou_bot::".len()..];
            }
        }
    }
    assert!(
        violations.is_empty(),
        "admin 只能通过 `sousou_bot::admin_api::*`（方案 B 唯一契约面）调用 bot，发现其他路径：\n{}\n\
         修复：改用 `sousou_bot::admin_api::<symbol>`（见 crates/sousou-bot/src/admin_api.rs）。",
        violations.join("\n")
    );
}

/// `admin_api` 的符号清单（doc 化）：admin 用到的必须都在 admin_api 里导出。
/// （反查：若 admin 用了 admin_api 里没导出的符号，rustc 会先报编译错；
///   这条测试保证**不存在**「admin 里写 admin_api::X 但 X 其实没导出」的历史漂移。）
#[test]
fn admin_api_module_exists_and_exports_expected_symbols() {
    let root = workspace_root();
    let api_path = root.join("crates").join("sousou-bot").join("src").join("admin_api.rs");
    let text = std::fs::read_to_string(&api_path).expect("admin_api.rs must exist (方案 B)");
    let expected = [
        "action_registry",
        "feature_catalog",
        "PreviewRequest",
        "preview_action_outcome",
        "preview_bot_command_step",
        "preview_bot_menu_root",
        "simulate_bot_message",
        "simulate_bot_search_callback",
        "INPUT_FIELD_PLACEHOLDER",
        "validate_page_template",
        "enable_management_mode",
        "push_to_token",
        "bind_bot_instance",
        "BindBotError",
        "BindScope",
        "deliver_ad_message",
    ];
    let missing: Vec<&str> = expected
        .iter()
        .filter(|s| !text.contains(&format!("{s}")))
        .copied()
        .collect();
    assert!(missing.is_empty(), "admin_api.rs 缺少预期导出: {missing:?}");
}

// ---------------------------------------------------------------------------
// M-14b（2026-12-27）：migrations/*.sql 必须全部注册进 pg_redis.rs 的 MIGRATIONS
//
// 背景：磁盘上有 0019–0027 共 9 个迁移文件，但 `MIGRATIONS` 注册表从 0018 直接跳到 0028
// → PG 初始化时 0032 的 `ALTER TABLE submission_reviews` 找不到表，CI storage job 一直红。
// 这里锁死「文件数 == 注册数 == include_str 数」，任何新迁移漏注册都会立即 fail。
// ---------------------------------------------------------------------------

#[test]
fn every_migration_file_is_registered_and_included() {
    let root = workspace_root();
    let dir = root.join("migrations");
    let mut files: Vec<String> = std::fs::read_dir(&dir)
        .expect("migrations dir")
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".sql"))
        .map(|n| n.trim_end_matches(".sql").to_string())
        .collect();
    files.sort();

    // 2026-12-28：按概念拆出 pg/migrations.rs（SQL 常量 + MIGRATIONS 表 + run_migrations）
    let src = std::fs::read_to_string(
        root.join("crates")
            .join("sousou-storage")
            .join("src")
            .join("pg")
            .join("migrations.rs"),
    )
    .expect("pg/migrations.rs");

    let mut missing_reg = Vec::new();
    let mut missing_inc = Vec::new();
    for f in &files {
        if !src.contains(&format!("(\"{f}\",")) {
            missing_reg.push(f.clone());
        }
        if !src.contains(&format!("migrations/{f}.sql")) {
            missing_inc.push(f.clone());
        }
    }
    assert!(
        missing_reg.is_empty(),
        "这些迁移文件没有注册进 MIGRATIONS（会被静默跳过 → PG 初始化失败）: {missing_reg:?}"
    );
    assert!(
        missing_inc.is_empty(),
        "这些迁移文件没有被 include_str! 嵌入: {missing_inc:?}"
    );
    // include_str 里出现但磁盘没有的（悬空引用）也要报
    let mut dangling = Vec::new();
    for line in src.lines() {
        if let Some(pos) = line.find("migrations/") {
            let tail = &line[pos + "migrations/".len()..];
            if let Some(end) = tail.find(".sql") {
                let name = &tail[..end];
                if !files.iter().any(|f| f == name) {
                    dangling.push(name.to_string());
                }
            }
        }
    }
    assert!(dangling.is_empty(), "include_str 引用了不存在的迁移文件: {dangling:?}");

    // BOM 守卫：UTF-8 BOM 在文件头会让 PostgreSQL 解析报 syntax error（0061/0062 曾中招）
    let mut bom = Vec::new();
    for f in &files {
        let bytes = std::fs::read(dir.join(format!("{f}.sql"))).expect("read migration");
        if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            bom.push(f.clone());
        }
    }
    assert!(bom.is_empty(), "这些迁移文件带 UTF-8 BOM（PostgreSQL 会报 syntax error）: {bom:?}");
}

// ---------------------------------------------------------------------------
// 2026-12-27：§5.3 T2 的机器检查（docs/code-quality-standard.md §5.3「必须拆的触发条件」）
//
// §5.2 规定文件内顺序：`… 6. 私有 helper → 7. #[cfg(test)] mod tests` ——
// 测试模块必须是**文件最后一个块**。但实测有 7 个文件把 `#[cfg(test)] mod` 夹在
// 生产代码中间（例如 models.rs 第 705 行是测试模块、后面还有 1,471 行生产代码）。
//
// 测试块夹在中间 = 文件顺序坏了（§5.2 文件内顺序第 7 位：测试在最后）。
//
// 白名单只减不增：把测试块挪到文件末尾就删一条。
// ---------------------------------------------------------------------------

/// T2 违规（`#[cfg(test)] mod` 后面还有生产代码）的已知文件。**只减不增。**
/// 2026-12-28：7 条全部清零（测试块移到文件末尾）。
const KNOWN_TEST_MODULE_IN_MIDDLE: &[&str] = &[];

/// 找 `#[cfg(test)]` 测试模块块；返回 (起始行, 结束行) 0-based。
///
/// 支持两种形态：
/// - 内联 `mod tests { … }`（以列 0 的 `}` 结束）；
/// - 声明 `mod tests;`（单行结束）。
fn test_module_blocks(lines: &[&str]) -> Vec<(usize, usize)> {
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if lines[i].trim_start().starts_with("#[cfg(test)]") {
            // 找紧随其后的 mod 声明（最多看 3 行，允许中间有注释）
            let mut mod_at = None;
            for j in (i + 1)..=std::cmp::min(i + 3, lines.len().saturating_sub(1)) {
                let t = lines[j].trim_start();
                if t.starts_with("mod ") || t.starts_with("pub mod ") || t.starts_with("pub(crate) mod ") {
                    mod_at = Some(j);
                    break;
                }
            }
            if let Some(m) = mod_at {
                if lines[m].trim_end().ends_with(';') {
                    blocks.push((i, m));
                    i = m + 1;
                    continue;
                }
                if let Some(end) = (m + 1..lines.len()).find(|&j| lines[j].trim_end() == "}") {
                    blocks.push((i, end));
                    i = end + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    blocks
}

/// T2 违规：最后一个测试模块之后还有非空非注释行。
fn test_module_is_not_last(lines: &[&str]) -> bool {
    let blocks = test_module_blocks(lines);
    let Some(&(_, last_end)) = blocks.last() else { return false };
    lines
        .iter()
        .skip(last_end + 1)
        .any(|l| {
            let t = l.trim();
            !t.is_empty() && !t.starts_with("//")
        })
}

#[test]
fn test_module_is_last_in_file() {
    let root = workspace_root();
    let crates_dir = root.join("crates");
    let Ok(rd) = std::fs::read_dir(&crates_dir) else { return };
    let mut files: Vec<PathBuf> = Vec::new();
    for entry in rd.flatten() {
        let src = entry.path().join("src");
        if src.is_dir() {
            collect_rs_files(&src, &mut files);
        }
    }
    let mut violations: Vec<String> = Vec::new();
    let mut stale: Vec<String> = Vec::new();
    for f in &files {
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        let lines: Vec<&str> = text.lines().collect();
        let rel = f
            .strip_prefix(&root)
            .unwrap_or(f)
            .to_string_lossy()
            .replace(char::from(92u8), "/");
        let bad = test_module_is_not_last(&lines);
        let listed = KNOWN_TEST_MODULE_IN_MIDDLE.contains(&rel.as_str());
        if bad && !listed {
            violations.push(rel.clone());
        }
        if !bad && listed {
            stale.push(rel);
        }
    }
    assert!(
        violations.is_empty(),
        "这些文件的 `#[cfg(test)] mod` 不在文件最后（docs/code-quality-standard.md §5.3 T2）：{violations:?}\n\
         修复：把测试块挪到文件末尾（§5.2 文件内顺序第 7 位）；挪不动就按域拆文件。"
    );
    assert!(
        stale.is_empty(),
        "KNOWN_TEST_MODULE_IN_MIDDLE 里这些文件已把测试块挪到最后，请从白名单删掉：{stale:?}"
    );
}

// ---------------------------------------------------------------------------
// C-1c（2026-12-27）：能力插件登记守卫 + 组合根单向
//
// 第①步把「注册表 → 插件」的自注册（`actions::registry()` 里调
// `features::register_all`）搬到**组合根** `crate::compose`，于是：
//   * `actions/` 不得再引用 `crate::features::`（依赖转成单向：compose → features）；
//   * `features/` 下每个能力目录都必须在 `features::register_all` 里登记
//     （否则新能力「写了但没注册」不报错——变量表有守卫，action 表此前没有）。
// ---------------------------------------------------------------------------

/// 扫源码：`actions/` 里出现 `crate::features::` 的次数（`#[cfg(test)]` 模块内的引用不计）。
fn count_actions_to_features_refs(src: &Path) -> Vec<String> {
    let mut files = Vec::new();
    collect_bot_src_files(&src.join("actions"), &mut files);
    let mut hits = Vec::new();
    for f in &files {
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        // 只取 #[cfg(test)] 之前的正文段（测试可以引用 test_support）
        let body = match text.find("#[cfg(test)]") {
            Some(i) => &text[..i],
            None => text.as_str(),
        };
        if body.contains("crate::features::") {
            hits.push(f.display().to_string());
        }
    }
    hits
}

/// 组合根存在且是唯一装配点：`actions/` 只提供注册表机制，不再认识 `features`。
#[test]
fn actions_never_reference_features() {
    let root = workspace_root();
    let src = root.join("crates").join("sousou-bot").join("src");
    let hits = count_actions_to_features_refs(&src);
    assert!(
        hits.is_empty(),
        "`actions/` 仍在引用 `crate::features::`（依赖应由组合根 `crate::compose` 承担）：{hits:?}\n\
         修复：把装配调用挪到 compose.rs；actions 只保留注册表机制。"
    );
    // 组合根必须存在并暴露 registry()/build_registry()
    let compose = src.join("compose.rs");
    let text = std::fs::read_to_string(&compose)
        .unwrap_or_else(|e| panic!("缺少组合根 crates/sousou-bot/src/compose.rs：{e}"));
    for needle in ["pub fn registry()", "pub fn build_registry()"] {
        assert!(text.contains(needle), "compose.rs 缺少 {needle}");
    }
}

/// `features/` 下每个能力目录都必须在 `features::register_all` 里登记。
/// （变量投影表已有守卫 `every_feature_declaring_variables_is_listed_in_the_projection_table`；
///   这条补上「动作注册」这一侧的缺口。）
#[test]
fn every_feature_module_is_registered_in_register_all() {
    let root = workspace_root();
    let features_dir = root.join("crates").join("sousou-bot").join("src").join("features");
    let mod_rs = std::fs::read_to_string(features_dir.join("mod.rs")).expect("features/mod.rs");
    let Ok(rd) = std::fs::read_dir(&features_dir) else { return };
    let mut missing = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let is_dir = p.is_dir();
        let stem = if is_dir { name.clone() } else { name.trim_end_matches(".rs").to_string() };
        if stem == "mod" || stem == "test_support" {
            continue;
        }
        // 目录或文件必须出现在 CAPABILITIES 表（唯一登记表）里
        let needle = format!("id: \"{stem}\"");
        if !mod_rs.contains(&needle) {
            missing.push(stem);
        }
    }
    assert!(
        missing.is_empty(),
        "features/ 下这些能力没在 `features::register_all` 登记（新能力加了目录但没注册）: {missing:?}\n\
         修复：在 features/mod.rs 的 register_all 里加一行 `<name>::register(registry);`。"
    );
}

// ---------------------------------------------------------------------------
// C-1d（2026-12-27）：能力层不得直接拿整个 SearchEngine
//
// 能力插件的第②条契约（窄端口）：`features/` 只用 `ctx.storage()`（StorageRepository 端口）
// 和 `ctx.brand()` 等**窄接口**，不得再用 `ctx.engine()` 去摸索引/流水线/权重等编排细节。
// 例外：`search()` 与 `build_peer_preview_for` 需要引擎编排能力（白名单只减不增）。
// ---------------------------------------------------------------------------

/// 允许在 features 里继续用 `ctx.engine()` 的文件（白名单，只减不增；修好删条目）。
/// 2026-12-28：2 条全部清零 —— 两个能力文件改走 `CapabilityContext::{search, build_peer_preview_for}` 窄端口。
const ENGINE_IN_FEATURES_WHITELIST: &[&str] = &[];

#[test]
fn features_do_not_reach_through_engine() {
    let root = workspace_root();
    let src = root.join("crates").join("sousou-bot").join("src");
    let mut files = Vec::new();
    collect_bot_src_files(&src.join("features"), &mut files);
    let mut violations = Vec::new();
    let mut stale = Vec::new();
    for f in &files {
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        // 只检查生产段（#[cfg(test)] 之前）
        let body = match text.find("#[cfg(test)]") {
            Some(i) => &text[..i],
            None => text.as_str(),
        };
        let rel = f
            .strip_prefix(&root)
            .unwrap_or(f)
            .to_string_lossy()
            .replace(char::from(92u8), "/");
        let uses_engine = body.contains(".engine()");
        let listed = ENGINE_IN_FEATURES_WHITELIST.contains(&rel.as_str());
        if uses_engine && !listed {
            violations.push(rel.clone());
        }
        if !uses_engine && listed {
            stale.push(rel);
        }
    }
    assert!(
        violations.is_empty(),
        "features/ 新增了对 `ctx.engine()` 的直接使用（违反能力插件窄端口契约，§3.6）：{violations:?}\n\
         修复：用 `ctx.storage()`（StorageRepository 端口）或把能力加进 CapabilityContext 的窄接口。"
    );
    assert!(
        stale.is_empty(),
        "ENGINE_IN_FEATURES_WHITELIST 里这些文件已不再用 ctx.engine()，请从白名单删掉：{stale:?}"
    );
}

// ---------------------------------------------------------------------------
// §5.4「名字不复述上下文」：<dir>/<file>.rs 的 file 不能以 <dir>_ 开头
// ---------------------------------------------------------------------------

/// 白名单（既有违规，只减不增）：`<dir>` 目录名出现在同目录文件名里。
const NAME_REPEATS_DIR_WHITELIST: &[&str] = &[];

/// 文件名是否复述了父目录名（任意一个词段相同）→ 返回共享的词段。
fn name_repeats_dir(dir: &str, file_stem: &str) -> Vec<String> {
    let dir_tokens: Vec<&str> = dir.split('_').filter(|s| !s.is_empty()).collect();
    let file_tokens: Vec<&str> = file_stem.split('_').filter(|s| !s.is_empty()).collect();
    dir_tokens
        .iter()
        .filter(|t| file_tokens.contains(t))
        .map(|t| t.to_string())
        .collect()
}

#[test]
fn module_file_names_do_not_repeat_the_directory() {
    let root = workspace_root();
    let mut files: Vec<PathBuf> = Vec::new();
    let crates_dir = root.join("crates");
    let Ok(rd) = std::fs::read_dir(&crates_dir) else { return };
    for entry in rd.flatten() {
        let src = entry.path().join("src");
        if src.is_dir() {
            collect_rs_files(&src, &mut files);
        }
    }
    let mut violations: Vec<String> = Vec::new();
    let mut stale: Vec<String> = Vec::new();
    for f in &files {
        let Some(dir) = f.parent().and_then(|p| p.file_name()) else { continue };
        let Some(stem) = f.file_stem().and_then(|s| s.to_str()) else { continue };
        if stem == "mod" || stem == "lib" || stem == "main" {
            continue;
        }
        let dir = dir.to_string_lossy().to_string();
        let shared = name_repeats_dir(&dir, stem);
        let rel = f
            .strip_prefix(&root)
            .unwrap_or(f)
            .to_string_lossy()
            .replace(char::from(92u8), "/");
        let listed = NAME_REPEATS_DIR_WHITELIST.contains(&rel.as_str());
        if !shared.is_empty() && !listed {
            violations.push(format!("{rel}（重复词段: {shared:?}）"));
        }
        if shared.is_empty() && listed {
            stale.push(rel);
        }
    }
    assert!(
        violations.is_empty(),
        "文件名复述了父目录名（docs/code-quality-standard.md §5.4「名字不复述上下文」）：{violations:?}\n\
         修复：去掉重复的词段（`mtproto_pool/mtproto_roles.rs` → `mtproto_pool/roles.rs`）。"
    );
    assert!(
        stale.is_empty(),
        "NAME_REPEATS_DIR_WHITELIST 里这些文件已不再重复目录名，请从白名单删掉：{stale:?}"
    );
}

// ---------------------------------------------------------------------------
// 文档体量守卫：常驻每轮上下文的规则文件不许长回流水账
// ---------------------------------------------------------------------------

/// 常驻每轮上下文的规则文件上限（字节）。按 UTF-8 字节数，中文 3 字节/字。
///
/// 判据：这两个文件每轮开工都要读，膨胀会直接拖慢每一轮。
/// 超限 → 把「历史已完成的流水 / 已收口的计划」迁到 `docs/archive/`，这里只留当前状态与规则。
const ALWAYS_LOADED_RULE_BUDGETS: &[(&str, usize)] = &[
    ("AGENTS.md", 20_000),
    ("PROJECT_STATE.md", 10_000),
];

#[test]
fn always_loaded_rule_files_stay_small() {
    let root = workspace_root();
    let mut over: Vec<String> = Vec::new();
    for (rel, budget) in ALWAYS_LOADED_RULE_BUDGETS {
        let path = root.join(rel);
        let Ok(text) = std::fs::read_to_string(&path) else {
            over.push(format!("{rel} 读不到（路径变了？请同步 ALWAYS_LOADED_RULE_BUDGETS）"));
            continue;
        };
        let bytes = text.len();
        if bytes > *budget {
            over.push(format!(
                "{rel}: {bytes} B > {budget} B（超 {} B）",
                bytes - budget
            ));
        }
    }
    assert!(
        over.is_empty(),
        "常驻规则文件超预算：{over:?}\n\
         修复：把「已完成流水 / 已收口计划」迁到 docs/archive/，这里只留当前状态与规则。\n\
         判据来源：AGENTS.md 开头的「本文件只写怎么干活」（2026-12-28 瘦身）。"
    );
}

// ---------------------------------------------------------------------------
// 2026-12-28：§5.1 文件头守卫（docs/code-quality-standard.md §5.1「文件头」）
//
// 标准 §5.1：每个文件第一行是 `//!` 模块说明，一句话说清这个文件负责什么。
// 下方白名单是既有缺口（只减不增）：补上 `//!` 就从名单删一行。
// ---------------------------------------------------------------------------

/// 缺 `//!` 文件头的既有文件（只减不增）。
const MISSING_MODULE_HEADER: &[&str] = &[];

#[test]
fn every_source_file_starts_with_module_comment() {
    let root = workspace_root();
    let mut files: Vec<PathBuf> = Vec::new();
    let crates_dir = root.join("crates");
    let Ok(rd) = std::fs::read_dir(&crates_dir) else { return };
    for entry in rd.flatten() {
        let src = entry.path().join("src");
        if src.is_dir() {
            collect_rs_files(&src, &mut files);
        }
    }
    let mut violations: Vec<String> = Vec::new();
    let mut stale: Vec<String> = Vec::new();
    for f in &files {
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        let rel = f
            .strip_prefix(&root)
            .unwrap_or(f)
            .to_string_lossy()
            .replace(char::from(92u8), "/");
        let has_header = text.lines().next().map(|l| l.trim_start().starts_with("//!")).unwrap_or(false);
        let listed = MISSING_MODULE_HEADER.contains(&rel.as_str());
        if !has_header && !listed {
            violations.push(rel.clone());
        }
        if has_header && listed {
            stale.push(rel);
        }
    }
    assert!(
        violations.is_empty(),
        "这些文件缺少 `//!` 模块说明（docs/code-quality-standard.md §5.1）：{violations:?}\n\
         修复：在文件第一行加 `//! 一句话说清这个文件负责什么`。"
    );
    assert!(
        stale.is_empty(),
        "MISSING_MODULE_HEADER 里这些文件已补上 `//!`，请从白名单删掉：{stale:?}"
    );
}

// ---------------------------------------------------------------------------
// 2026-12-28：§4「同层平级不互调」守卫
// （docs/code-quality-standard.md §4：「`features/a` 不 import `features/b` 的内部模块」）
// ---------------------------------------------------------------------------

/// 同层互调的既有文件（只减不增）。值是它 import 的兄弟域。
const FEATURE_SIBLING_IMPORTS_WHITELIST: &[&str] = &[];

#[test]
fn features_do_not_import_sibling_features() {
    let root = workspace_root();
    let features_dir = root.join("crates").join("sousou-bot").join("src").join("features");
    let Ok(rd) = std::fs::read_dir(&features_dir) else { return };
    let mut violations: Vec<String> = Vec::new();
    let mut stale: Vec<String> = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(dom) = path.file_name().and_then(|s| s.to_str()) else { continue };
        let mut files: Vec<PathBuf> = Vec::new();
        collect_rs_files(&path, &mut files);
        for f in &files {
            let Ok(text) = std::fs::read_to_string(f) else { continue };
            // 只看生产段（#[cfg(test)] 之前的正文；测试可以引用 test_support）
            let body = match text.find("#[cfg(test)]") {
                Some(i) => &text[..i],
                None => text.as_str(),
            };
            let rel = f
                .strip_prefix(&root)
                .unwrap_or(f)
                .to_string_lossy()
                .replace(char::from(92u8), "/");
            let mut sibling_hit = false;
            for line in body.lines() {
                let Some(pos) = line.find("crate::features::") else { continue };
                let rest = &line[pos + "crate::features::".len()..];
                let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                if !name.is_empty() && name != dom && name != "mod" && name != "test_support" {
                    sibling_hit = true;
                    break;
                }
            }
            let listed = FEATURE_SIBLING_IMPORTS_WHITELIST.contains(&rel.as_str());
            if sibling_hit && !listed {
                violations.push(rel.clone());
            }
            if !sibling_hit && listed {
                stale.push(rel);
            }
        }
    }
    assert!(
        violations.is_empty(),
        "features 同层平级互调（docs/code-quality-standard.md §4「同层平级不互调」）：{violations:?}\n\
         修复：把共享逻辑抽到 features 外（端口 / actions / 上层）或用 ActionRegistry 调用同域动作。"
    );
    assert!(
        stale.is_empty(),
        "FEATURE_SIBLING_IMPORTS_WHITELIST 里这些文件已不再互调，请从白名单删掉：{stale:?}"
    );
}

// ---------------------------------------------------------------------------
// 2026-12-28：§5.3 T4 参数过多用 request struct（不是 #[allow]）的计数守卫
//
// 标准 §5.3 T4：「参数多到需要位置参数列表（读调用点要数第几个）→ 引入 `XxxRequest` struct
// （**不是** `#[allow]`）」。这里只数 `#[allow(clippy::too_many_arguments)]` 的出现
// 次数（白名单 19 处 / 13 文件，只减不增）。
//
// 2026-12-28：19 → 0 之后 CI 已补一条单 lint 步骤
// （`cargo clippy --workspace --all-targets -- -A clippy::all -D clippy::too_many_arguments`），
// 它管「裸写的超参函数」——本守卫只数 `#[allow]` 源码串，看不见裸写。
// ---------------------------------------------------------------------------

/// `#[allow(clippy::too_many_arguments)]` 的既有缺口（只减不增）：文件 + 允许的出现次数。
const TOO_MANY_ARGS_ALLOW_WHITELIST: &[(&str, usize)] = &[];

#[test]
fn too_many_arguments_allows_do_not_grow() {
    let root = workspace_root();
    let mut files: Vec<PathBuf> = Vec::new();
    let crates_dir = root.join("crates");
    let Ok(rd) = std::fs::read_dir(&crates_dir) else { return };
    for entry in rd.flatten() {
        let src = entry.path().join("src");
        if src.is_dir() {
            collect_rs_files(&src, &mut files);
        }
    }
    const NEEDLE: &str = "#[allow(clippy::too_many_arguments)]";
    let mut violations: Vec<String> = Vec::new();
    let mut stale: Vec<String> = Vec::new();
    for f in &files {
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        let rel = f
            .strip_prefix(&root)
            .unwrap_or(f)
            .to_string_lossy()
            .replace(char::from(92u8), "/");
        let n = text.matches(NEEDLE).count();
        let allowed = TOO_MANY_ARGS_ALLOW_WHITELIST
            .iter()
            .find(|(p, _)| *p == rel.as_str())
            .map(|(_, c)| *c)
            .unwrap_or(0);
        if n > allowed {
            violations.push(format!("{rel}（{n} > 允许 {allowed}）"));
        }
        if n < allowed || (n == 0 && allowed > 0) {
            stale.push(format!("{rel}（现在 {n}，白名单 {allowed}）"));
        }
    }
    assert!(
        violations.is_empty(),
        "新增了 `#[allow(clippy::too_many_arguments)]`（docs/code-quality-standard.md §5.3 T4）：{violations:?}\n\
         修复：引入 `XxxRequest` struct 收参数，不要用 `#[allow]` 掩盖（§7 反模式）。"
    );
    assert!(
        stale.is_empty(),
        "TOO_MANY_ARGS_ALLOW_WHITELIST 里这些文件的 allow 已减少，请同步下调或删掉白名单条目：{stale:?}"
    );
}

// ---------------------------------------------------------------------------
// TD-022（2026-12-30）：版本号不许进代码名（docs/code-quality-standard.md §5.4）
//
// 版本只在数据里：`schema_version` / `LEXICAL_MAPPING_VERSION` / analyzer profile
// 的字符串 id / 回调前缀（已删）。**代码标识符**（函数 / 结构 / 常量 / 模块 / 文件名）
// 不许带 `_v<数字>` 后缀 —— 名字描述「是什么」，不描述「第几版」。
//
// 数据字面量（字符串值，如 `"jieba_v1"` / `"trend_metric_v1"`）不算违例：
// 守卫只看 `fn|struct|enum|trait|const|static|mod|type|macro_rules!` 的**声明名**
// 与文件名。
// ---------------------------------------------------------------------------

#[test]
fn code_names_do_not_carry_version_suffix() {
    let root = workspace_root();
    let crates_dir = root.join("crates");
    let mut files = Vec::new();
    collect_rs_files(&crates_dir, &mut files);

    // 声明名不许多带 `_v<数字>`；先按「声明关键字 + 标识符」粗筛，再判 `_v\d+` 尾巴。
    const KEYWORDS: [&str; 9] = [
        "fn ", "struct ", "enum ", "trait ", "const ", "static ", "mod ", "type ",
        "macro_rules! ",
    ];
    let is_versioned = |name: &str| -> bool {
        // 取最后一个 `_v<digits>`：`jieba_v1` 是，`v5_runtime` 的前缀形式也算（§5.4 也禁）。
        let bytes = name.as_bytes();
        let mut i = 0;
        let mut hit = false;
        while i + 2 < bytes.len() {
            if bytes[i] == b'_' && bytes[i + 1] == b'v' && bytes[i + 2].is_ascii_digit() {
                // 尾巴必须是 `_v<digits>`（后面要么结束要么 `_` 或大写起新词）。
                let mut j = i + 2;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                let tail_ok = j == bytes.len() || bytes[j] == b'_' || bytes[j].is_ascii_uppercase();
                if tail_ok {
                    hit = true;
                    break;
                }
            }
            i += 1;
        }
        if hit {
            return true;
        }
        // 前缀形式：`v<N>_...`（如 `v5_runtime`）。
        if let Some(rest) = name.strip_prefix('v')
            && rest.as_bytes().first().is_some_and(u8::is_ascii_digit)
        {
            let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
            if rest.as_bytes().get(digits).copied() == Some(b'_') {
                return true;
            }
        }
        // PascalCase 形式：`JiebaV1Analyzer`（`V<digits>` 前面是小写字母 → 起新词）。
        for (i, ch) in name.char_indices() {
            if ch == 'V' && i > 0 {
                let prev = name.as_bytes()[i - 1];
                let next_is_digit =
                    name.as_bytes().get(i + 1).is_some_and(u8::is_ascii_digit);
                if prev.is_ascii_lowercase() && next_is_digit {
                    return true;
                }
            }
        }
        false
    };

    let mut violations: Vec<String> = Vec::new();
    for f in &files {
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        let rel = f
            .strip_prefix(&root)
            .unwrap_or(f)
            .to_string_lossy()
            .replace(char::from(92u8), "/");
        // 文件名（模块名）不得带版本号。
        if let Some(stem) = f.file_stem().and_then(|s| s.to_str())
            && is_versioned(stem)
        {
            violations.push(format!("{rel}：文件名 `{stem}`"));
        }
        // 声明名：逐行找 `<kw><ident>`。
        for (n, line) in text.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") {
                continue;
            }
            for kw in KEYWORDS {
                let Some(pos) = line.find(kw) else { continue };
                // 关键字前必须是行首/空白（避免 `myfn ` 这种）。
                let before = &line[..pos];
                if !before.trim().is_empty() {
                    continue;
                }
                let after = &line[pos + kw.len()..];
                let name: String = after
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                if !name.is_empty() && is_versioned(&name) {
                    violations.push(format!("{rel}:{}：`{name}`", n + 1));
                }
            }
        }
    }
    assert!(
        violations.is_empty(),
        "代码标识符/文件名带版本号（docs/code-quality-standard.md §5.4 / TD-022）：\n{}\n\
         修复：名字描述「是什么」；版本放进数据（schema_version / *_VERSION 常量 / profile 字符串 id）。",
        violations.join("\n")
    );
}

// ---------------------------------------------------------------------------
// TD-021 ④（2026-12-30）：能力层只许产出中性结果
//
// docs/code-quality-standard.md §3.6：「结果返回**中性模型**（PageView / Data /
// Text）→ 投递与排版在 handlers/；不要让能力层生产 Telegram 专属形状」。
//
// `ActionOutcome` 已重定形为中性变体（`Notice` / `NoticeThenPage` /
// `ReplaceText` / `DirectMessage` / `Refresh` 等），投递层（`action_delivery.rs`）
// 负责翻成 Telegram 的弹窗 / 编辑 / 私聊。
//
// 守卫：`features/` 只能产出中性变体；禁止再出现 Telegram 形状的变体名
// （`Toast` / `ToastThenPage` / `EditText` / `EditPromptText` / `PrivateText`）
// 或直接引 `teloxide` / `InlineKeyboard*` / `ParseMode` 这些 Telegram 类型。
// ---------------------------------------------------------------------------

#[test]
fn features_do_not_produce_telegram_shaped_outcomes() {
    let root = workspace_root();
    let features = root.join("crates").join("sousou-bot").join("src").join("features");
    let mut files = Vec::new();
    collect_rs_files(&features, &mut files);

    // 旧 Telegram 形状变体名：在 features/ 任何位置（代码或测试）都不许再出现。
    const FORBIDDEN: [&str; 5] = [
        "ActionOutcome::Toast",
        "ActionOutcome::ToastThenPage",
        "ActionOutcome::EditText",
        "ActionOutcome::EditPromptText",
        "ActionOutcome::PrivateText",
    ];
    // Telegram 类型：能力层不得直接引（投递在 handlers/）。
    const FORBIDDEN_TYPES: [&str; 5] = [
        "teloxide::",
        "InlineKeyboardMarkup",
        "InlineKeyboardButton",
        "ParseMode",
        "AnswerCallbackQuery",
    ];
    let mut violations = Vec::new();
    for f in &files {
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        let rel = f
            .strip_prefix(&root)
            .unwrap_or(f)
            .to_string_lossy()
            .replace(char::from(92u8), "/");
        for (n, line) in text.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") {
                continue;
            }
            for needle in FORBIDDEN {
                if line.contains(needle) {
                    violations.push(format!("{rel}:{}：Telegram 形状结果 `{needle}`", n + 1));
                }
            }
            for needle in FORBIDDEN_TYPES {
                if line.contains(needle) {
                    violations.push(format!("{rel}:{}：能力层直接引 Telegram 类型 `{needle}`", n + 1));
                }
            }
        }
    }
    assert!(
        violations.is_empty(),
        "能力层生产了 Telegram 专属形状（docs/code-quality-standard.md §3.6 / TD-021 ④）：\n{}\n\
         修复：动作只返回中性 `ActionOutcome`（Text/Page/Data/Notice/…）；\
         弹窗/编辑/私聊/keyboard 由 handlers/action_delivery.rs 适配。",
        violations.join("\n")
    );
}
