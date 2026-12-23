//! Command-line entry point for Sentinel.

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::time::Instant;

pub mod anomaly;
pub mod features;
pub mod grid;
pub mod mining;
pub mod model;
pub mod report;
pub mod synth;

#[derive(Debug, Parser)]
#[command(name = "sentinel", about = "Scout VALORANT opponents using match data")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Ingest rounds stored as JSON.
    Ingest { path: std::path::PathBuf },
    /// Ingest one compressed GRID series feed.
    IngestGrid {
        path: std::path::PathBuf,
        #[arg(long)]
        series: String,
        #[arg(long)]
        team: Option<String>,
        #[arg(long, default_value = "data/rounds.json")]
        out: std::path::PathBuf,
    },
    /// Generate synthetic rounds and write them as JSON.
    Synth {
        #[arg(long)]
        team: String,
        #[arg(long)]
        rounds: usize,
        #[arg(long)]
        out: std::path::PathBuf,
    },
    /// Mine behavioral rules from ingested rounds.
    Mine {
        path: std::path::PathBuf,
        #[arg(long, default_value_t = 8)]
        min_support: usize,
        #[arg(long, default_value_t = 0.65)]
        min_conf: f64,
        #[arg(long, default_value_t = 1.2)]
        min_lift: f64,
        #[arg(long, default_value_t = 0.5)]
        min_wilson: f64,
        #[arg(long, default_value_t = 4)]
        max_len: usize,
        #[arg(long, default_value = "data/rules.json")]
        out: std::path::PathBuf,
    },
    /// Flag rounds that are unusual for their map and side.
    Anomalies {
        path: std::path::PathBuf,
        #[arg(long, default_value_t = 0.05)]
        top: f64,
        #[arg(long, default_value = "data/anomalies.json")]
        out: std::path::PathBuf,
    },
    /// Generate a self-contained scouting report for a team.
    Report {
        path: std::path::PathBuf,
        #[arg(long)]
        team: String,
        #[arg(long, default_value = "report.html")]
        out: std::path::PathBuf,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Ingest { path } => {
            let contents = std::fs::read_to_string(&path)
                .with_context(|| format!("failed to read {}", path.display()))?;
            let rounds: Vec<model::Round> = serde_json::from_str(&contents)
                .with_context(|| format!("failed to parse rounds from {}", path.display()))?;
            println!("Loaded {} rounds", rounds.len());
            for round in rounds.iter().take(3) {
                println!(
                    "Round {}: {:?}",
                    round.number,
                    features::round_to_items(round)
                );
            }
        }
        Command::IngestGrid {
            path,
            series,
            team,
            out,
        } => {
            let mut rounds = grid::parse_series(&path, &series)?;
            if let Some(team_filter) = team {
                let team_filter = team_filter.to_lowercase();
                rounds.retain(|round| round.team.to_lowercase().contains(team_filter.as_str()));
            }
            let maps: std::collections::BTreeSet<&str> =
                rounds.iter().map(|round| round.map.as_str()).collect();
            println!("Maps: {}", maps.into_iter().collect::<Vec<_>>().join(", "));
            println!("Loaded {} rounds", rounds.len());
            for round in rounds.iter().take(3) {
                println!(
                    "Round {}: {:?}",
                    round.number,
                    features::round_to_items(round)
                );
            }
            let json = serde_json::to_vec_pretty(&rounds).context("failed to serialize rounds")?;
            std::fs::write(&out, json)
                .with_context(|| format!("failed to write {}", out.display()))?;
        }
        Command::Synth { team, rounds, out } => {
            let rounds = synth::generate(&team, rounds, 0);
            let json = serde_json::to_vec_pretty(&rounds).context("failed to serialize rounds")?;
            std::fs::write(&out, json)
                .with_context(|| format!("failed to write {}", out.display()))?;
        }
        Command::Mine {
            path,
            min_support,
            min_conf,
            min_lift,
            min_wilson,
            max_len,
            out,
        } => {
            let started = Instant::now();
            let contents = std::fs::read_to_string(&path)
                .with_context(|| format!("failed to read {}", path.display()))?;
            let rounds: Vec<model::Round> = serde_json::from_str(&contents)
                .with_context(|| format!("failed to parse rounds from {}", path.display()))?;
            let transactions: Vec<Vec<String>> =
                rounds.iter().map(features::round_to_items).collect();
            let itemsets = mining::frequent_itemsets(&transactions, min_support, max_len);
            let rules: Vec<mining::Rule> =
                mining::rules(&itemsets, transactions.len(), min_conf, min_lift)
                    .into_iter()
                    .filter(|rule| rule.wilson_lower >= min_wilson)
                    .collect();
            let signatures = mining::signatures(&rules);

            for (index, signature) in signatures.iter().take(8).enumerate() {
                println!(
                    "SIGNATURE #{}  [{}]",
                    index + 1,
                    signature.conditions.join(" · ")
                );
                for rule in &signature.actions {
                    println!(
                        "  → {:<20} conf {:>2.0}%  (≥{:>2.0}% worst-case)  lift {:.1}  n={}",
                        rule.action,
                        rule.confidence * 100.0,
                        rule.wilson_lower * 100.0,
                        rule.lift,
                        rule.support
                    );
                }
            }

            let output = serde_json::json!({
                "rules": rules,
                "signatures": signatures,
            });
            let json =
                serde_json::to_vec_pretty(&output).context("failed to serialize mining output")?;
            std::fs::write(&out, json)
                .with_context(|| format!("failed to write {}", out.display()))?;
            println!("Mining completed in {:?}", started.elapsed());
        }
        Command::Anomalies { path, top, out } => {
            let started = Instant::now();
            let contents = std::fs::read_to_string(&path)
                .with_context(|| format!("failed to read {}", path.display()))?;
            let rounds: Vec<model::Round> = serde_json::from_str(&contents)
                .with_context(|| format!("failed to parse rounds from {}", path.display()))?;
            let flags = anomaly::flag(&rounds, top);

            for flag in &flags {
                println!(
                    "⚠ {} R{}  score {:.2}  unusual: {}",
                    flag.map,
                    flag.number,
                    flag.score,
                    flag.unusual.join(", ")
                );
            }

            if rounds.iter().any(|round| round.label.is_some()) {
                let actual_anomalies = rounds
                    .iter()
                    .filter(|round| round.label.as_deref() == Some("anomaly"))
                    .count();
                let true_positives = flags
                    .iter()
                    .filter(|flag| rounds[flag.round_index].label.as_deref() == Some("anomaly"))
                    .count();
                let precision = if flags.is_empty() {
                    0.0
                } else {
                    true_positives as f64 / flags.len() as f64
                };
                let recall = if actual_anomalies == 0 {
                    0.0
                } else {
                    true_positives as f64 / actual_anomalies as f64
                };
                println!(
                    "Precision {:.1}%  Recall {:.1}%",
                    precision * 100.0,
                    recall * 100.0
                );
            }

            let json =
                serde_json::to_vec_pretty(&flags).context("failed to serialize anomaly flags")?;
            std::fs::write(&out, json)
                .with_context(|| format!("failed to write {}", out.display()))?;
            println!("Anomaly detection completed in {:?}", started.elapsed());
        }
        Command::Report { path, team, out } => {
            let started = Instant::now();
            let contents = std::fs::read_to_string(&path)
                .with_context(|| format!("failed to read {}", path.display()))?;
            let rounds: Vec<model::Round> = serde_json::from_str(&contents)
                .with_context(|| format!("failed to parse rounds from {}", path.display()))?;

            let transactions: Vec<Vec<String>> =
                rounds.iter().map(features::round_to_items).collect();
            let itemsets = mining::frequent_itemsets(&transactions, 8, 4);
            let rules: Vec<mining::Rule> = mining::rules(&itemsets, transactions.len(), 0.65, 1.2)
                .into_iter()
                .filter(|rule| rule.wilson_lower >= 0.5)
                .collect();
            let signatures = mining::signatures(&rules);
            let flags = anomaly::flag(&rounds, 0.05);
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            let page = report::render(&team, rounds.len(), &signatures, &flags, elapsed_ms);

            std::fs::write(&out, page)
                .with_context(|| format!("failed to write {}", out.display()))?;
            println!("Scouting report written to {}", out.display());
        }
    }
    Ok(())
}
