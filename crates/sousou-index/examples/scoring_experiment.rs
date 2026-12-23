//! RI-07：运行短消息打分离线对照实验，输出可复现 JSON 报告。
//! 用法：`cargo run -p sousou-index --example scoring_experiment`
//! 开关：`SOUSOU_SCORING_EXPERIMENT=current_bm25|short_message_const_idf`（默认 current_bm25）。

use sousou_algo::scoring_experiment::ScoringExperimentMode;
use sousou_index::run_scoring_experiment;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mode = ScoringExperimentMode::from_env()
        .map_err(|message| std::io::Error::new(std::io::ErrorKind::InvalidInput, message))?;
    let report = run_scoring_experiment(mode).await?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}