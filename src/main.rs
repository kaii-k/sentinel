//! Command-line entry point for Sentinel.

use anyhow::{Context, Result};
use chrono::NaiveDate;
use clap::{Parser, Subcommand};
use rayon::prelude::*;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

pub mod anomaly;
pub mod backtest;
pub mod features;
pub mod grid;
pub mod mining;
pub mod model;
pub mod report;
pub mod sites;
pub mod synth;
pub mod zeroday;

const SITE_MODEL_PATH: &str = "data/sites.json";
const SHRINKAGE_PATH: &str = "data/shrinkage.json";
const ZERODAY_PATH: &str = "data/zeroday.json";

#[derive(Debug, Parser)]
#[command(name = "sentinel", about = "Scout VALORANT opponents using match data")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// List teams and their series counts from the GRID metadata.
    Teams {
        #[arg(long, default_value = "../grid-starter")]
        root: PathBuf,
    },
    /// Build and save site centroids from all GRID series.
    BuildSites {
        #[arg(long, default_value = "../grid-starter")]
        root: PathBuf,
    },
    /// Build a league-wide feature baseline from all GRID series.
    League {
        #[arg(long, default_value = "../grid-starter")]
        root: PathBuf,
        #[arg(long, default_value = "data/league.json")]
        out: PathBuf,
    },
    /// Run a rolling backtest of per-map tactical signals.
    Backtest {
        #[arg(long, default_value = "../grid-starter")]
        root: PathBuf,
        #[arg(long, default_value_t = 2)]
        min_prior_games: usize,
        #[arg(long, default_value_t = 1)]
        horizon: usize,
        #[arg(long, default_value = "data/backtest.json")]
        out: PathBuf,
    },
    /// Evaluate anomaly-flagged plays against their future reuse.
    #[command(name = "zeroday")]
    ZeroDay {
        #[arg(long, default_value = "../grid-starter")]
        root: PathBuf,
        #[arg(long, default_value_t = 3)]
        horizon: usize,
        #[arg(long, default_value_t = 0.10)]
        top: f64,
        #[arg(long, default_value_t = 2)]
        min_prior_games: usize,
        #[arg(long, default_value = "data/zeroday.json")]
        out: PathBuf,
    },
    /// Ingest all GRID series involving a team.
    IngestAll {
        #[arg(long, default_value = "../grid-starter")]
        root: PathBuf,
        #[arg(long)]
        team: String,
        #[arg(long)]
        team_contains: bool,
        #[arg(long, value_name = "YYYY-MM-DD")]
        since: Option<String>,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Ingest a team's GRID series and generate its scouting report in one step.
    Scout {
        #[arg(long)]
        team: String,
        #[arg(long, default_value = "../grid-starter")]
        root: PathBuf,
        #[arg(long, default_value = "data/league.json")]
        league: PathBuf,
        #[arg(long, value_name = "YYYY-MM-DD")]
        since: Option<String>,
        #[arg(long)]
        out: Option<PathBuf>,
    },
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
        #[arg(long)]
        league: Option<PathBuf>,
        #[arg(long, default_value = "report.html")]
        out: std::path::PathBuf,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Teams { root } => {
            let rows = read_series_rows(&root)?;
            let mut counts = HashMap::new();
            for row in rows {
                for team in row.teams.split(" vs ") {
                    let team = strip_seed_suffix(team.trim());
                    if !team.is_empty() {
                        *counts.entry(team).or_insert(0_usize) += 1;
                    }
                }
            }
            let mut teams: Vec<_> = counts.into_iter().collect();
            teams.sort_by(|left, right| {
                right
                    .1
                    .cmp(&left.1)
                    .then_with(|| left.0.to_lowercase().cmp(&right.0.to_lowercase()))
            });
            for (team, count) in teams {
                println!("{team}: {count} series");
            }
        }
        Command::BuildSites { root } => {
            let started = Instant::now();
            let decompressed_bytes = AtomicU64::new(0);
            let (mut rounds, series_parsed) =
                parse_all_series_with_counter(&root, &decompressed_bytes)?;
            let site_model = sites::build(&rounds);
            sites::assign(&mut rounds, &site_model);
            save_site_model(&site_model)?;
            print_site_centroids(&site_model, &rounds);
            print_parse_metrics(series_parsed, &decompressed_bytes, started);
        }
        Command::League { root, out } => {
            let started = Instant::now();
            let decompressed_bytes = AtomicU64::new(0);
            let (mut rounds, series_parsed) =
                parse_all_series_with_counter(&root, &decompressed_bytes)?;
            let site_model = build_and_save_site_model(&rounds)?;
            sites::assign(&mut rounds, &site_model);
            let league = league_rows(&rounds);
            let json = serde_json::to_vec(&league).context("failed to serialize league data")?;
            write_output(&out, &json)?;
            println!("League rows: {}", league.len());
            print_parse_metrics(series_parsed, &decompressed_bytes, started);
        }
        Command::Backtest {
            root,
            min_prior_games,
            horizon,
            out,
        } => {
            if horizon == 0 {
                anyhow::bail!("--horizon must be at least 1");
            }
            let started = Instant::now();
            let site_model = load_site_model()?.with_context(|| {
                format!(
                    "missing {SITE_MODEL_PATH}; build it with: sentinel build-sites --root {}",
                    root.display()
                )
            })?;
            let decompressed_bytes = AtomicU64::new(0);
            let (mut rounds, series_parsed) =
                parse_all_series_with_counter(&root, &decompressed_bytes)?;
            sites::assign(&mut rounds, &site_model);
            let report = backtest::run(&rounds, min_prior_games, horizon);
            backtest::print_table(&report);
            let json = serde_json::to_vec(&report).context("failed to serialize backtest")?;
            write_output(&out, &json)?;
            let shrinkage = backtest::shrinkage_config(&report);
            let shrinkage_json = serde_json::to_vec_pretty(&shrinkage)
                .context("failed to serialize shrinkage data")?;
            write_output(Path::new(SHRINKAGE_PATH), &shrinkage_json)?;
            println!(
                "Backtest: {series_parsed} series, {} teams, {} test games (horizon {horizon}) in {:.2} s -> {}",
                report.teams,
                report.test_games,
                started.elapsed().as_secs_f64(),
                out.display()
            );
        }
        Command::ZeroDay {
            root,
            horizon,
            top,
            min_prior_games,
            out,
        } => {
            if horizon == 0 {
                anyhow::bail!("--horizon must be at least 1");
            }
            if !(top > 0.0 && top <= 1.0) {
                anyhow::bail!("--top must be greater than 0 and at most 1");
            }
            let started = Instant::now();
            let site_model = load_site_model()?.with_context(|| {
                format!(
                    "missing {SITE_MODEL_PATH}; build it with: sentinel build-sites --root {}",
                    root.display()
                )
            })?;
            let decompressed_bytes = AtomicU64::new(0);
            let (mut rounds, series_parsed) =
                parse_all_series_with_counter(&root, &decompressed_bytes)?;
            sites::assign(&mut rounds, &site_model);
            let report = zeroday::run(&rounds, horizon, top, min_prior_games);
            zeroday::print_table(&report);
            let json = serde_json::to_vec_pretty(&report)
                .context("failed to serialize zero-day report")?;
            write_output(&out, &json)?;
            println!(
                "Zero-day: {series_parsed} series, {} teams, {} test games in {:.2} s -> {}",
                report.teams,
                report.evaluated_games,
                started.elapsed().as_secs_f64(),
                out.display()
            );
        }
        Command::IngestAll {
            root,
            team,
            team_contains,
            since,
            out,
            limit,
        } => {
            let started = Instant::now();
            let since = parse_since(since.as_deref())?;
            let mut selected = select_series_rows(&root, &team, team_contains, since)?;
            if let Some(limit) = limit {
                selected.truncate(limit);
            }

            let decompressed_bytes = AtomicU64::new(0);
            let (mut all_rounds, series_parsed) =
                parse_series_rows_with_counter(&root, &selected, &decompressed_bytes);

            let site_model = load_or_build_site_model(&root, false)?;
            warn_missing_site_maps(&all_rounds, &site_model);
            sites::assign(&mut all_rounds, &site_model);
            print_site_centroids(&site_model, &all_rounds);

            all_rounds.retain(|round| team_matches(&round.team, &team, team_contains));
            let maps: BTreeSet<String> = all_rounds.iter().map(|round| round.map.clone()).collect();
            let output_path = out.unwrap_or_else(|| {
                PathBuf::from(format!("data/rounds_{}.json", safe_filename(&team)))
            });
            let rounds_json = serde_json::to_vec_pretty(&all_rounds)
                .context("failed to serialize ingested rounds")?;
            write_output(&output_path, &rounds_json)?;

            let elapsed_seconds = started.elapsed().as_secs_f64();
            let decompressed_gb =
                decompressed_bytes.load(Ordering::Relaxed) as f64 / 1_000_000_000.0;
            let throughput = if elapsed_seconds > 0.0 {
                decompressed_gb / elapsed_seconds
            } else {
                0.0
            };
            println!("Series parsed: {series_parsed}");
            println!("Rounds kept: {}", all_rounds.len());
            println!("Maps: {}", maps.into_iter().collect::<Vec<_>>().join(", "));
            println!("Decompressed: {decompressed_gb:.3} GB");
            println!("Elapsed: {elapsed_seconds:.2} seconds");
            println!("Throughput: {throughput:.3} GB/s");
        }
        Command::Scout {
            team,
            root,
            league,
            since,
            out,
        } => {
            let started = Instant::now();
            let team = strip_seed_suffix(&team);
            let since = parse_since(since.as_deref())?;
            let selected = select_series_rows(&root, &team, false, since)?;
            let decompressed_bytes = AtomicU64::new(0);
            let (mut rounds, series_parsed) =
                parse_series_rows_with_counter(&root, &selected, &decompressed_bytes);
            rounds.retain(|round| team_matches(&round.team, &team, false));
            if rounds.is_empty() {
                anyhow::bail!("no rounds found for team {team:?} under {}", root.display());
            }

            let site_model = load_or_build_site_model(&root, true)?;
            warn_missing_site_maps(&rounds, &site_model);
            sites::assign(&mut rounds, &site_model);

            let league = load_league_with_hint(&league, &root)?;
            let page = render_report(&team, &rounds, league.as_deref(), started)?;
            let out = out.unwrap_or_else(|| {
                PathBuf::from(format!(
                    "report_{}.html",
                    safe_filename(&team).to_ascii_lowercase()
                ))
            });
            write_output(&out, page.as_bytes())?;

            let elapsed_seconds = started.elapsed().as_secs_f64();
            let decompressed_gb =
                decompressed_bytes.load(Ordering::Relaxed) as f64 / 1_000_000_000.0;
            println!(
                "Scouted {team}: {series_parsed} series, {} rounds, {decompressed_gb:.3} GB in {elapsed_seconds:.2} s -> {}",
                rounds.len(),
                out.display()
            );
        }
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
                let actual_anomalies = actual_anomaly_count(&rounds);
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
        Command::Report {
            path,
            team,
            league,
            out,
        } => {
            let started = Instant::now();
            let team = strip_seed_suffix(&team);
            let contents = std::fs::read_to_string(&path)
                .with_context(|| format!("failed to read {}", path.display()))?;
            let rounds: Vec<model::Round> = serde_json::from_str(&contents)
                .with_context(|| format!("failed to parse rounds from {}", path.display()))?;
            let rounds: Vec<_> = rounds
                .into_iter()
                .filter(|round| round.team.eq_ignore_ascii_case(&team))
                .collect();
            if rounds.is_empty() {
                anyhow::bail!(
                    "no rounds found for report team {team:?} in {}",
                    path.display()
                );
            }

            let league: Option<Vec<mining::LeagueRound>> = league
                .map(|league_path| {
                    let contents = std::fs::read_to_string(&league_path)
                        .with_context(|| format!("failed to read {}", league_path.display()))?;
                    serde_json::from_str(&contents)
                        .with_context(|| format!("failed to parse {}", league_path.display()))
                })
                .transpose()?;
            let page = render_report(&team, &rounds, league.as_deref(), started)?;

            std::fs::write(&out, page)
                .with_context(|| format!("failed to write {}", out.display()))?;
            println!("Scouting report written to {}", out.display());
        }
    }
    Ok(())
}

#[derive(Clone)]
struct SeriesRow {
    series_id: String,
    teams: String,
    file: String,
    scheduled_start: Option<String>,
}

fn read_series_rows(root: &Path) -> Result<Vec<SeriesRow>> {
    let path = root.join("val/series.csv");
    let contents = std::fs::read_to_string(&path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let mut lines = contents.lines();
    let header = parse_csv_record(
        lines
            .next()
            .context("series.csv is empty and has no header")?,
    )?;
    let column = |name: &str| {
        header
            .iter()
            .position(|value| value == name)
            .with_context(|| format!("{} has no {name} column", path.display()))
    };
    let series_id_column = column("series_id")?;
    let teams_column = column("teams")?;
    let file_column = column("file")?;
    let scheduled_start_column = header.iter().position(|value| value == "scheduled_start");
    let mut rows = Vec::new();

    for (line_index, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let fields = parse_csv_record(line)
            .with_context(|| format!("invalid CSV record on line {}", line_index + 2))?;
        let field = |index: usize, name: &str| {
            fields
                .get(index)
                .with_context(|| format!("missing {name} on line {}", line_index + 2))
        };
        rows.push(SeriesRow {
            series_id: field(series_id_column, "series_id")?.clone(),
            teams: field(teams_column, "teams")?.clone(),
            file: field(file_column, "file")?.clone(),
            scheduled_start: scheduled_start_column
                .and_then(|index| fields.get(index))
                .cloned(),
        });
    }
    Ok(rows)
}

fn parse_since(value: Option<&str>) -> Result<Option<NaiveDate>> {
    value
        .map(|date| {
            NaiveDate::parse_from_str(date, "%Y-%m-%d")
                .with_context(|| format!("invalid --since date {date:?}; expected YYYY-MM-DD"))
        })
        .transpose()
}

fn select_series_rows(
    root: &Path,
    team: &str,
    team_contains: bool,
    since: Option<NaiveDate>,
) -> Result<Vec<SeriesRow>> {
    let mut selected = Vec::new();
    for row in read_series_rows(root)? {
        if !series_matches_team(&row.teams, team, team_contains) {
            continue;
        }
        if let Some(since) = since {
            let scheduled_start = row
                .scheduled_start
                .as_deref()
                .with_context(|| format!("series {} has no scheduled_start date", row.series_id))?;
            if !scheduled_since(scheduled_start, since)
                .with_context(|| format!("invalid scheduled_start for series {}", row.series_id))?
            {
                continue;
            }
        }
        selected.push(row);
    }
    Ok(selected)
}

fn parse_series_rows_with_counter(
    root: &Path,
    rows: &[SeriesRow],
    decompressed_bytes: &AtomicU64,
) -> (Vec<model::Round>, usize) {
    let results: Vec<_> = rows
        .par_iter()
        .map(|row| {
            let path = root.join(&row.file);
            let parsed = grid::parse_series_with_counter(&path, &row.series_id, decompressed_bytes);
            (
                row.series_id.clone(),
                path,
                row.scheduled_start.clone().unwrap_or_default(),
                parsed,
            )
        })
        .collect();

    let mut rounds = Vec::new();
    let mut series_parsed = 0;
    for (series_id, path, date, result) in results {
        match result {
            Ok(mut parsed) => {
                series_parsed += 1;
                set_round_dates(&mut parsed, &date);
                rounds.extend(parsed);
            }
            Err(error) => eprintln!(
                "Warning: skipping series {series_id} at {}: {error:#}",
                path.display()
            ),
        }
    }
    (rounds, series_parsed)
}

fn render_report(
    team: &str,
    rounds: &[model::Round],
    league: Option<&[mining::LeagueRound]>,
    started: Instant,
) -> Result<String> {
    let transactions: Vec<Vec<String>> = rounds.iter().map(features::round_to_items).collect();
    let itemsets = mining::frequent_itemsets(&transactions, 8, 4);
    let candidates = if league.is_some() {
        mining::rules_for_league(&itemsets, transactions.len(), 0.65, 1.2)
    } else {
        mining::rules(&itemsets, transactions.len(), 0.65, 1.2)
    };
    let candidates: Vec<_> = candidates
        .into_iter()
        .filter(|rule| rule.wilson_lower >= 0.5)
        .collect();
    let rules = if let Some(league) = league {
        mining::compare_to_league(candidates, league, team)
    } else {
        candidates
    };
    let signatures = mining::signatures(&rules);
    let flags = anomaly::flag(rounds, 0.05);
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    let shrinkage = load_shrinkage_config()?;
    let zero_day = load_zero_day_report()?;
    Ok(report::render_with_zero_day(
        team,
        rounds,
        &signatures,
        &flags,
        league,
        elapsed_ms,
        shrinkage.as_ref(),
        zero_day.as_ref(),
    ))
}

fn load_zero_day_report() -> Result<Option<zeroday::ZeroDayReport>> {
    match std::fs::read_to_string(ZERODAY_PATH) {
        Ok(contents) => serde_json::from_str(&contents)
            .with_context(|| format!("failed to parse {ZERODAY_PATH}"))
            .map(Some),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("failed to read {ZERODAY_PATH}")),
    }
}

fn load_shrinkage_config() -> Result<Option<backtest::ShrinkageConfig>> {
    match std::fs::read(SHRINKAGE_PATH) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .context("failed to parse data/shrinkage.json")
            .map(Some),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).context("failed to read data/shrinkage.json"),
    }
}

fn parse_all_series(root: &Path) -> Result<Vec<model::Round>> {
    let decompressed_bytes = AtomicU64::new(0);
    parse_all_series_with_counter(root, &decompressed_bytes).map(|(rounds, _)| rounds)
}

fn parse_all_series_with_counter(
    root: &Path,
    decompressed_bytes: &AtomicU64,
) -> Result<(Vec<model::Round>, usize)> {
    let rows = read_series_rows(root)?;
    Ok(parse_series_rows_with_counter(
        root,
        &rows,
        decompressed_bytes,
    ))
}

fn set_round_dates(rounds: &mut [model::Round], date: &str) {
    for round in rounds {
        round.date = date.to_owned();
    }
}

fn print_parse_metrics(series_parsed: usize, decompressed_bytes: &AtomicU64, started: Instant) {
    let elapsed_seconds = started.elapsed().as_secs_f64();
    let decompressed_gb = decompressed_bytes.load(Ordering::Relaxed) as f64 / 1_000_000_000.0;
    let throughput = if elapsed_seconds > 0.0 {
        decompressed_gb / elapsed_seconds
    } else {
        0.0
    };
    println!("Series parsed: {series_parsed}");
    println!("Decompressed: {decompressed_gb:.3} GB");
    println!("Elapsed: {elapsed_seconds:.2} seconds");
    println!("Throughput: {throughput:.3} GB/s");
}

fn parse_csv_record(line: &str) -> Result<Vec<String>> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut characters = line.chars().peekable();

    while let Some(character) = characters.next() {
        if in_quotes {
            match character {
                '"' if characters.peek() == Some(&'"') => {
                    characters.next();
                    field.push('"');
                }
                '"' => in_quotes = false,
                _ => field.push(character),
            }
        } else {
            match character {
                ',' => fields.push(std::mem::take(&mut field)),
                '"' if field.is_empty() => in_quotes = true,
                _ => field.push(character),
            }
        }
    }
    if in_quotes {
        return Err(anyhow::anyhow!("unterminated quoted CSV field"));
    }
    fields.push(field);
    Ok(fields)
}

fn strip_seed_suffix(team: &str) -> String {
    if let Some((name, suffix)) = team.rsplit_once(" (")
        && suffix.strip_suffix(')').is_some_and(|number| {
            !number.is_empty() && number.chars().all(|character| character.is_ascii_digit())
        })
    {
        return name.to_owned();
    }
    team.to_owned()
}

fn series_matches_team(teams: &str, filter: &str, contains: bool) -> bool {
    if contains {
        teams.to_lowercase().contains(&filter.to_lowercase())
    } else {
        teams
            .split(" vs ")
            .any(|team| team_matches(team, filter, false))
    }
}

fn team_matches(team: &str, filter: &str, contains: bool) -> bool {
    let team = strip_seed_suffix(team.trim());
    if contains {
        team.to_lowercase().contains(&filter.trim().to_lowercase())
    } else {
        team.eq_ignore_ascii_case(filter.trim())
    }
}

fn scheduled_since(scheduled_start: &str, since: NaiveDate) -> Result<bool> {
    let scheduled_date = scheduled_start
        .get(..10)
        .context("scheduled_start must begin with YYYY-MM-DD")?;
    let scheduled_date = NaiveDate::parse_from_str(scheduled_date, "%Y-%m-%d")
        .with_context(|| format!("invalid scheduled_start date {scheduled_start:?}"))?;
    Ok(scheduled_date >= since)
}

fn actual_anomaly_count(rounds: &[model::Round]) -> usize {
    rounds
        .iter()
        .filter(|round| {
            round.label.as_deref() == Some("anomaly") && anomaly::is_anomaly_round(round)
        })
        .count()
}

fn safe_filename(team: &str) -> String {
    team.chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect()
}

fn save_site_model(site_model: &sites::SiteModel) -> Result<()> {
    let site_json =
        serde_json::to_vec_pretty(site_model).context("failed to serialize site model")?;
    write_output(Path::new(SITE_MODEL_PATH), &site_json)
}

fn league_rows(rounds: &[model::Round]) -> Vec<mining::LeagueRound> {
    rounds
        .iter()
        .map(|round| mining::LeagueRound {
            team: round.team.clone(),
            items: features::round_to_items(round),
            plant_time: round_plant_time(round),
        })
        .collect()
}

fn round_plant_time(round: &model::Round) -> Option<f32> {
    if !matches!(&round.side, model::Side::Attack) {
        return None;
    }
    round
        .events
        .iter()
        .filter_map(|event| match event {
            model::Event::Plant { t, team, .. }
                if t.is_finite()
                    && !team.is_empty()
                    && (team.eq_ignore_ascii_case(&round.team_id)
                        || team.eq_ignore_ascii_case(&round.team)) =>
            {
                Some(*t)
            }
            _ => None,
        })
        .min_by(f32::total_cmp)
}

fn load_site_model() -> Result<Option<sites::SiteModel>> {
    let path = Path::new(SITE_MODEL_PATH);
    if !path.exists() {
        return Ok(None);
    }
    let contents = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    serde_json::from_str(&contents)
        .with_context(|| format!("failed to parse {}", path.display()))
        .map(Some)
}

fn load_or_build_site_model(root: &Path, print_missing_hint: bool) -> Result<sites::SiteModel> {
    if let Some(site_model) = load_site_model()? {
        return Ok(site_model);
    }
    if print_missing_hint {
        eprintln!(
            "Missing {SITE_MODEL_PATH}; building it automatically. To rebuild it explicitly, run: sentinel build-sites --root {}",
            root.display()
        );
    }
    let global_rounds = parse_all_series(root)?;
    build_and_save_site_model(&global_rounds)
}

fn load_league_with_hint(path: &Path, root: &Path) -> Result<Option<Vec<mining::LeagueRound>>> {
    if !path.exists() {
        eprintln!(
            "Missing {}. Build it with: sentinel league --root {} --out {}",
            path.display(),
            root.display(),
            path.display()
        );
        return Ok(None);
    }
    let contents = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    serde_json::from_str(&contents)
        .with_context(|| format!("failed to parse {}", path.display()))
        .map(Some)
}

fn build_and_save_site_model(rounds: &[model::Round]) -> Result<sites::SiteModel> {
    let site_model = sites::build(rounds);
    save_site_model(&site_model)?;
    Ok(site_model)
}

fn warn_missing_site_maps(rounds: &[model::Round], site_model: &sites::SiteModel) {
    let missing_maps: BTreeSet<_> = rounds
        .iter()
        .map(|round| round.map.as_str())
        .filter(|round_map| {
            !site_model
                .maps
                .keys()
                .any(|model_map| model_map.eq_ignore_ascii_case(round_map))
        })
        .collect();
    for map in missing_maps {
        eprintln!(
            "Warning: no site centroids for map {map:?} in {SITE_MODEL_PATH}; run build-sites to refresh the global model"
        );
    }
}

fn write_output(path: &Path, contents: &[u8]) -> Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    std::fs::write(path, contents).with_context(|| format!("failed to write {}", path.display()))
}

fn print_site_centroids(model: &sites::SiteModel, rounds: &[model::Round]) {
    let mut counts = HashMap::new();
    let mut seen_events = HashSet::new();
    for round in rounds {
        for (event_index, event) in round.events.iter().enumerate() {
            if let model::Event::Plant { site, .. } = event
                && seen_events.insert((
                    round.match_id.clone(),
                    round.map.clone(),
                    round.number,
                    event_index,
                ))
            {
                *counts.entry((round.map.clone(), *site)).or_insert(0_usize) += 1;
            }
        }
    }

    let mut maps: Vec<_> = model.maps.iter().collect();
    maps.sort_by(|left, right| left.0.cmp(right.0));
    for (map, centroids) in maps {
        let summary = centroids
            .iter()
            .map(|(x, y, site)| {
                let count = counts.get(&(map.clone(), *site)).copied().unwrap_or(0);
                format!("{site}=({x:.1}, {y:.1}) plants={count}")
            })
            .collect::<Vec<_>>()
            .join("  ");
        println!("{map}: {summary}");
    }
}

#[cfg(test)]
mod tests {
    use super::{
        actual_anomaly_count, league_rows, scheduled_since, series_matches_team, team_matches,
    };
    use crate::model::{Event, Round, Side};
    use crate::sites::{SiteModel, assign};
    use chrono::NaiveDate;
    use std::collections::HashMap;

    #[test]
    fn team_matching_is_exact_by_default_and_contains_when_requested() {
        assert!(series_matches_team(
            "Blue Team (2) vs Red",
            "blue team",
            false
        ));
        assert!(!series_matches_team("Blue Team (2) vs Red", "blue", false));
        assert!(series_matches_team("Blue Team (2) vs Red", "blue", true));
        assert!(team_matches("Blue Team (2)", "blue team", false));
    }

    #[test]
    fn scheduled_start_filter_is_inclusive_for_dates_and_timestamps() {
        let since = NaiveDate::from_ymd_opt(2025, 1, 2).expect("valid date");

        assert!(scheduled_since("2025-01-02T10:00:00Z", since).expect("valid timestamp"));
        assert!(!scheduled_since("2025-01-01", since).expect("valid date"));
    }

    #[test]
    fn anomaly_recall_denominator_excludes_defense_and_pistol_rounds() {
        let make_round = |side, pistol| Round {
            match_id: "match".to_owned(),
            map: "Ascent".to_owned(),
            date: String::new(),
            number: 2,
            team: "Blue".to_owned(),
            team_id: "blue".to_owned(),
            opponent: "Red".to_owned(),
            side,
            score_diff: 0,
            team_loadout: 0,
            events: vec![Event::Plant {
                t: 30.0,
                site: 'B',
                team: "blue".to_owned(),
                x: 0.0,
                y: 0.0,
            }],
            won: false,
            pistol,
            label: Some("anomaly".to_owned()),
        };
        let rounds = [
            make_round(Side::Attack, false),
            make_round(Side::Attack, true),
            make_round(Side::Defense, false),
            {
                let mut no_plant = make_round(Side::Attack, false);
                no_plant.events.clear();
                no_plant
            },
        ];

        assert_eq!(actual_anomaly_count(&rounds), 1);
    }

    #[test]
    fn league_rows_include_site_labels_assigned_to_grid_plants() {
        let mut rounds = vec![Round {
            match_id: "match".to_owned(),
            map: "Ascent".to_owned(),
            date: String::new(),
            number: 2,
            team: "Blue".to_owned(),
            team_id: "blue".to_owned(),
            opponent: "Red".to_owned(),
            side: Side::Attack,
            score_diff: 0,
            team_loadout: 3000,
            events: vec![Event::Plant {
                t: 20.0,
                site: '?',
                team: "blue".to_owned(),
                x: 1.0,
                y: 1.0,
            }],
            won: false,
            pistol: false,
            label: None,
        }];
        let site_model = SiteModel {
            maps: HashMap::from([("Ascent".to_owned(), vec![(1.0, 1.0, 'A')])]),
        };

        assign(&mut rounds, &site_model);
        let rows = league_rows(&rounds);

        assert!(rows[0].items.contains(&"a:plant=A".to_owned()));
        assert!(!rows[0].items.contains(&"a:plant=?".to_owned()));
        assert_eq!(rows[0].plant_time, Some(20.0));
    }
}
