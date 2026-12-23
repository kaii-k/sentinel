//! Command-line entry point for Sentinel.

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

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
    Mine,
    /// Report anomalies for a team.
    Report { team: String },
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
        Command::Synth { team, rounds, out } => {
            let rounds = synth::generate(&team, rounds, 0);
            let json = serde_json::to_vec_pretty(&rounds).context("failed to serialize rounds")?;
            std::fs::write(&out, json)
                .with_context(|| format!("failed to write {}", out.display()))?;
        }
        Command::Mine => println!("Would mine behavioral rules with FP-Growth."),
        Command::Report { team } => println!("Would report anomalies for {team}."),
    }
    Ok(())
}
