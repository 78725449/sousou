//! RI-04：运行固定回归集 AnalyzerProfile 对比，输出可复现 JSON 报告。
//! 用法：`cargo run -p sousou-index --example analyzer_profile_bench`

use sousou_core::AnalyzerProfileSpec;
use sousou_index::run_profile_benchmark;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

fn runtime_bench_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("SOUSOU_RUNTIME_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir).join("ri04-analyzer-profile-bench");
        }
    }
    // 仓库内 `sousou/crates/sousou-index` 向上三级为 SuperTG 工作区根。
    if let Some(root) = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3) {
        let runtime = root.join("scripts").join("runtime");
        if runtime.is_dir() {
            return runtime.join("ri04-analyzer-profile-bench");
        }
    }
    PathBuf::from("../scripts/runtime/ri04-analyzer-profile-bench")
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let parent = runtime_bench_dir();
    std::fs::create_dir_all(&parent)?;
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let base = parent.join(format!("run-{nanos}"));
    let base_str = base.to_string_lossy().to_string();

    let profiles = [AnalyzerProfileSpec::jieba_v1(), AnalyzerProfileSpec::multilingual_v1()];
    let mut reports = Vec::new();
    for profile in &profiles {
        let report = run_profile_benchmark(profile, Some(&base)).await?;
        reports.push(report);
        let effective = PathBuf::from(profile.effective_index_dir(&base_str));
        let _ = std::fs::remove_dir_all(effective);
    }
    let _ = std::fs::remove_dir_all(&base);

    let out = serde_json::json!({
        "benchmark": "ri04_analyzer_profile_fixed_regression_v1",
        "environment": format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        "profiles": reports,
    });
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}