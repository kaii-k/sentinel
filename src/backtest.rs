//! Rolling, leakage-free evaluation of map-specific tactical signals.

use crate::features;
use crate::model::{Round, Side};
use crate::report;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

const SHRINKAGE_K: [usize; 6] = [0, 5, 10, 20, 40, 80];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShrinkageConfig {
    pub site: usize,
    pub fast_exec: usize,
    pub first_util_fast: usize,
    #[serde(default = "default_shrinkage_horizon")]
    pub horizon: usize,
    #[serde(default)]
    pub held_out_games: usize,
}

fn default_shrinkage_horizon() -> usize {
    1
}

impl ShrinkageConfig {
    pub fn k_for(&self, signal_type: &str) -> Option<usize> {
        match signal_type {
            "site" => Some(self.site),
            "fast_exec" => Some(self.fast_exec),
            "first_util_fast" => Some(self.first_util_fast),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct BacktestReport {
    pub teams: usize,
    pub test_games: usize,
    pub horizon: usize,
    pub overall: MetricSplit,
    pub by_signal_type: BTreeMap<String, MetricSplit>,
    pub best_k_by_signal_type: BTreeMap<String, usize>,
    pub rows: Vec<BacktestRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BacktestRow {
    pub team: String,
    pub map: String,
    pub signal: String,
    pub signal_type: String,
    pub test_game: String,
    pub test_games: Vec<String>,
    pub test_date: String,
    pub p_team: f64,
    pub p_league: f64,
    pub p_shrunk: f64,
    pub shrinkage_k: usize,
    pub n_team: usize,
    pub test_successes: usize,
    pub test_rounds: usize,
    pub test_rate: f64,
    pub kept: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct MetricSplit {
    pub kept: MetricSummary,
    pub filtered: MetricSummary,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct MetricSummary {
    pub count: usize,
    pub mean_p_team: Option<f64>,
    pub mean_p_league: Option<f64>,
    pub mean_test_rate: Option<f64>,
    pub repeat_lift_pp: Option<f64>,
    pub direction_hit_rate: Option<f64>,
    pub gap_retained: Option<f64>,
    pub mae_p_team: Option<f64>,
    pub mae_p_league: Option<f64>,
    pub brier_p_team: Option<f64>,
    pub brier_p_league: Option<f64>,
    pub brier_p_shrunk: Option<f64>,
    pub bss_p_team: Option<f64>,
    pub bss_p_shrunk: Option<f64>,
    pub mae_shrunk_by_k: BTreeMap<String, f64>,
    pub best_k: Option<usize>,
    pub best_k_mae: Option<f64>,
}

#[derive(Clone, Copy)]
struct SignalSpec {
    name: &'static str,
    signal_type: &'static str,
    item: &'static str,
    planted_denominator: bool,
}

const SIGNALS: [SignalSpec; 5] = [
    SignalSpec {
        name: "site=A",
        signal_type: "site",
        item: "a:plant=A",
        planted_denominator: true,
    },
    SignalSpec {
        name: "site=B",
        signal_type: "site",
        item: "a:plant=B",
        planted_denominator: true,
    },
    SignalSpec {
        name: "site=C",
        signal_type: "site",
        item: "a:plant=C",
        planted_denominator: true,
    },
    SignalSpec {
        name: "fast_exec",
        signal_type: "fast_exec",
        item: "a:exec_agents=4+",
        planted_denominator: false,
    },
    SignalSpec {
        name: "first_util_fast",
        signal_type: "first_util_fast",
        item: "a:first_util_t<5s",
        planted_denominator: false,
    },
];

struct PreparedRound<'a> {
    round: &'a Round,
    date: NaiveDate,
    team_key: String,
    map_key: String,
    items: Vec<String>,
}

#[derive(Clone, Copy, Default)]
struct RateCounts {
    successes: usize,
    total: usize,
}

impl RateCounts {
    fn rate(self) -> f64 {
        self.successes as f64 / self.total as f64
    }
}

struct Evaluation {
    team: String,
    map: String,
    signal: &'static str,
    signal_type: &'static str,
    test_game: String,
    test_games: Vec<String>,
    test_date: NaiveDate,
    test_end_date: NaiveDate,
    p_team: f64,
    p_league: f64,
    test_successes: usize,
    test_rounds: usize,
    test_rate: f64,
    n_team: usize,
    p_shrunk: f64,
    shrinkage_k: usize,
    kept: bool,
}

struct Analysis {
    evaluations: Vec<Evaluation>,
    teams: usize,
    test_games: usize,
}

struct GameRounds<'a, 'r> {
    id: String,
    date: NaiveDate,
    rounds: Vec<&'a PreparedRound<'r>>,
}

/// Evaluate each horizon using only team and league rounds from strictly earlier dates.
pub fn run(rounds: &[Round], min_prior_games: usize, horizon: usize) -> BacktestReport {
    let horizon = horizon.max(1);
    let mut analysis = analyze(rounds, min_prior_games, horizon);
    assign_prequential_shrinkage(&mut analysis.evaluations);
    let best_k_by_signal_type: BTreeMap<String, usize> = SIGNALS
        .iter()
        .map(|signal| {
            let evaluations: Vec<_> = analysis
                .evaluations
                .iter()
                .filter(|evaluation| evaluation.signal_type == signal.signal_type)
                .collect();
            (
                signal.signal_type.to_owned(),
                best_k(&evaluations).unwrap_or(20),
            )
        })
        .collect();
    let mut by_signal_type = BTreeMap::new();
    for signal in SIGNALS {
        by_signal_type
            .entry(signal.signal_type.to_owned())
            .or_insert_with(|| {
                summarize_split(
                    analysis
                        .evaluations
                        .iter()
                        .filter(|evaluation| evaluation.signal_type == signal.signal_type),
                    best_k_by_signal_type.get(signal.signal_type).copied(),
                )
            });
    }

    let rows = analysis
        .evaluations
        .iter()
        .map(|evaluation| BacktestRow {
            team: evaluation.team.clone(),
            map: evaluation.map.clone(),
            signal: evaluation.signal.to_owned(),
            signal_type: evaluation.signal_type.to_owned(),
            test_game: evaluation.test_game.clone(),
            test_games: evaluation.test_games.clone(),
            test_date: evaluation.test_date.to_string(),
            p_team: evaluation.p_team,
            p_league: evaluation.p_league,
            p_shrunk: evaluation.p_shrunk,
            shrinkage_k: evaluation.shrinkage_k,
            n_team: evaluation.n_team,
            test_successes: evaluation.test_successes,
            test_rounds: evaluation.test_rounds,
            test_rate: evaluation.test_rate,
            kept: evaluation.kept,
        })
        .collect();

    BacktestReport {
        teams: analysis.teams,
        test_games: analysis.test_games,
        horizon,
        overall: summarize_split(&analysis.evaluations, None),
        by_signal_type,
        best_k_by_signal_type,
        rows,
    }
}

pub fn shrinkage_config(report: &BacktestReport) -> ShrinkageConfig {
    ShrinkageConfig {
        site: report
            .best_k_by_signal_type
            .get("site")
            .copied()
            .unwrap_or(20),
        fast_exec: report
            .best_k_by_signal_type
            .get("fast_exec")
            .copied()
            .unwrap_or(20),
        first_util_fast: report
            .best_k_by_signal_type
            .get("first_util_fast")
            .copied()
            .unwrap_or(20),
        horizon: report.horizon,
        held_out_games: report.test_games,
    }
}

/// Print a compact comparison table for the command-line report.
pub fn print_table(report: &BacktestReport) {
    println!(
        "{:<18} {:<9} {:>5} {:>5} {:>7} {:>7} {:>7} {:>8} {:>6} {:>8} {:>9} {:>8} {:>8} {:>8} {:>8} {:>8}",
        "Signal",
        "Set",
        "Count",
        "Best k",
        "Team",
        "League",
        "Test",
        "Lift pp",
        "Dir",
        "MAE team",
        "MAE league",
        "Gap",
        "Brier T",
        "Brier L",
        "Brier S",
        "BSS T/S"
    );
    print_split("overall", &report.overall);
    for (signal_type, split) in &report.by_signal_type {
        print_split(signal_type, split);
    }
}

fn print_split(name: &str, split: &MetricSplit) {
    print_summary(name, "kept", &split.kept);
    print_summary(name, "filtered", &split.filtered);
}

fn print_summary(name: &str, set: &str, summary: &MetricSummary) {
    println!(
        "{name:<18} {set:<9} {:>5} {:>5} {:>6} {:>6} {:>6} {:>7} {:>6} {:>7} {:>8} {:>7} {:>7} {:>7} {:>7} {:>7}",
        summary.count,
        summary
            .best_k
            .map(|k| k.to_string())
            .unwrap_or_else(|| "—".to_owned()),
        percent(summary.mean_p_team),
        percent(summary.mean_p_league),
        percent(summary.mean_test_rate),
        summary
            .repeat_lift_pp
            .map(|value| format!("{value:+.1}"))
            .unwrap_or_else(|| "—".to_owned()),
        percent(summary.direction_hit_rate),
        percent(summary.mae_p_team),
        percent(summary.mae_p_league),
        summary
            .gap_retained
            .map(|value| format!("{value:.2}"))
            .unwrap_or_else(|| "—".to_owned()),
        decimal(summary.brier_p_team),
        decimal(summary.brier_p_league),
        decimal(summary.brier_p_shrunk),
        summary
            .bss_p_team
            .zip(summary.bss_p_shrunk)
            .map(|(team, shrunk)| format!("{team:+.2}/{shrunk:+.2}"))
            .unwrap_or_else(|| "—".to_owned()),
    );
}

fn percent(value: Option<f64>) -> String {
    value
        .map(|value| format!("{:.1}%", value * 100.0))
        .unwrap_or_else(|| "—".to_owned())
}

fn decimal(value: Option<f64>) -> String {
    value
        .map(|value| format!("{value:.3}"))
        .unwrap_or_else(|| "—".to_owned())
}

fn analyze(rounds: &[Round], min_prior_games: usize, horizon: usize) -> Analysis {
    let (prepared, skipped_dates) = prepare_rounds(rounds);
    if skipped_dates > 0 {
        eprintln!(
            "Warning: skipped {skipped_dates} attack-side, non-pistol rounds with invalid scheduled_start dates"
        );
    }
    let mut by_map: HashMap<&str, Vec<&PreparedRound<'_>>> = HashMap::new();
    let mut by_game: BTreeMap<(&str, &str, &str), Vec<&PreparedRound<'_>>> = BTreeMap::new();
    let mut teams = HashSet::new();

    for prepared_round in &prepared {
        by_map
            .entry(prepared_round.map_key.as_str())
            .or_default()
            .push(prepared_round);
        by_game
            .entry((
                prepared_round.team_key.as_str(),
                prepared_round.map_key.as_str(),
                prepared_round.round.match_id.as_str(),
            ))
            .or_default()
            .push(prepared_round);
        teams.insert(prepared_round.team_key.as_str());
    }

    let mut by_team_map: BTreeMap<(&str, &str), Vec<GameRounds<'_, '_>>> = BTreeMap::new();
    for ((team_key, map_key, game_id), game_rounds) in by_game {
        let Some(date) = game_rounds.iter().map(|round| round.date).min() else {
            continue;
        };
        by_team_map
            .entry((team_key, map_key))
            .or_default()
            .push(GameRounds {
                id: game_id.to_owned(),
                date,
                rounds: game_rounds,
            });
    }

    let mut evaluations = Vec::new();
    let mut evaluated_games = HashSet::new();
    for ((team_key, map_key), games) in &mut by_team_map {
        games.sort_by(|left, right| {
            left.date
                .cmp(&right.date)
                .then_with(|| left.id.cmp(&right.id))
        });
        let map_rounds = by_map.get(map_key).map(Vec::as_slice).unwrap_or(&[]);
        for (index, anchor) in games.iter().enumerate() {
            let Some(window_end) = index.checked_add(horizon) else {
                continue;
            };
            if window_end > games.len() {
                continue;
            }
            let test_games = &games[index..window_end];
            let test_date = anchor.date;
            let (training_team, training_league) =
                training_partition(map_rounds, team_key, &anchor.id, test_date);
            let prior_game_ids: HashSet<&str> = training_team
                .iter()
                .map(|prepared_round| prepared_round.round.match_id.as_str())
                .collect();
            if prior_game_ids.len() < min_prior_games {
                continue;
            }

            let test_rounds: Vec<_> = test_games
                .iter()
                .flat_map(|game| game.rounds.iter().copied())
                .collect();
            let test_game_ids: Vec<_> = test_games.iter().map(|game| game.id.clone()).collect();
            let test_end_date = test_games
                .iter()
                .map(|game| game.date)
                .max()
                .unwrap_or(test_date);
            let mut game_evaluations = Vec::new();
            for signal in SIGNALS {
                let team_counts = rate_counts(&training_team, signal);
                let league_counts = rate_counts(&training_league, signal);
                let test_counts = rate_counts(&test_rounds, signal);
                if test_counts.total < 3
                    || team_counts.total == 0
                    || league_counts.total == 0
                    || team_counts.successes + league_counts.successes == 0
                {
                    continue;
                }
                let p_team = team_counts.rate();
                let p_league = league_counts.rate();
                let test_rate = test_counts.rate();
                let Some(z) = report::two_proportion_z_test(
                    team_counts.successes,
                    team_counts.total,
                    league_counts.successes,
                    league_counts.total,
                ) else {
                    continue;
                };
                game_evaluations.push(Evaluation {
                    team: (*team_key).to_owned(),
                    map: (*map_key).to_owned(),
                    signal: signal.name,
                    signal_type: signal.signal_type,
                    test_game: anchor.id.clone(),
                    test_games: test_game_ids.clone(),
                    test_date,
                    test_end_date,
                    p_team,
                    p_league,
                    test_successes: test_counts.successes,
                    test_rounds: test_counts.total,
                    test_rate,
                    n_team: team_counts.total,
                    p_shrunk: 0.0,
                    shrinkage_k: 20,
                    kept: is_kept(z, p_team, p_league),
                });
            }
            if !game_evaluations.is_empty() {
                evaluated_games.insert((
                    (*team_key).to_owned(),
                    (*map_key).to_owned(),
                    anchor.id.clone(),
                ));
                evaluations.extend(game_evaluations);
            }
        }
    }

    Analysis {
        evaluations,
        teams: teams.len(),
        test_games: evaluated_games.len(),
    }
}

fn assign_prequential_shrinkage(evaluations: &mut [Evaluation]) {
    let mut order: Vec<_> = (0..evaluations.len()).collect();
    order.sort_by(|left, right| {
        evaluations[*left]
            .test_date
            .cmp(&evaluations[*right].test_date)
            .then_with(|| {
                evaluations[*left]
                    .signal_type
                    .cmp(evaluations[*right].signal_type)
            })
            .then_with(|| evaluations[*left].team.cmp(&evaluations[*right].team))
            .then_with(|| {
                evaluations[*left]
                    .test_game
                    .cmp(&evaluations[*right].test_game)
            })
    });

    for index in order {
        let k = {
            let evaluation = &evaluations[index];
            let prior: Vec<_> = evaluations
                .iter()
                .filter(|previous| {
                    previous.signal_type == evaluation.signal_type
                        && previous.test_end_date < evaluation.test_date
                })
                .collect();
            best_k(&prior).unwrap_or(20)
        };
        let current = &mut evaluations[index];
        current.shrinkage_k = k;
        current.p_shrunk = shrunk_rate(current.p_team, current.p_league, current.n_team, k);
    }
}

fn prepare_rounds(rounds: &[Round]) -> (Vec<PreparedRound<'_>>, usize) {
    let mut prepared = Vec::new();
    let mut skipped_dates = 0;
    for round in rounds
        .iter()
        .filter(|round| matches!(&round.side, Side::Attack) && !round.pistol)
    {
        let Some(date_text) = round.date.get(..10) else {
            skipped_dates += 1;
            continue;
        };
        let Ok(date) = NaiveDate::parse_from_str(date_text, "%Y-%m-%d") else {
            skipped_dates += 1;
            continue;
        };
        prepared.push(PreparedRound {
            round,
            date,
            team_key: round.team.to_ascii_lowercase(),
            map_key: round.map.to_ascii_lowercase(),
            items: features::round_to_items(round),
        });
    }
    (prepared, skipped_dates)
}

fn is_kept(z: f64, p_team: f64, p_league: f64) -> bool {
    z.abs() >= 1.96 && (p_team >= 1.25 * p_league || p_team <= 0.8 * p_league)
}

fn training_partition<'a, 'b>(
    map_rounds: &[&'a PreparedRound<'b>],
    team_key: &str,
    test_game: &str,
    test_date: NaiveDate,
) -> (Vec<&'a PreparedRound<'b>>, Vec<&'a PreparedRound<'b>>) {
    let mut training_team = Vec::new();
    let mut training_league = Vec::new();
    for prepared_round in map_rounds {
        if prepared_round.date >= test_date || prepared_round.round.match_id == test_game {
            continue;
        }
        if prepared_round.team_key.as_str() == team_key {
            training_team.push(*prepared_round);
        } else {
            training_league.push(*prepared_round);
        }
    }
    (training_team, training_league)
}

fn rate_counts(rounds: &[&PreparedRound<'_>], signal: SignalSpec) -> RateCounts {
    let mut counts = RateCounts::default();
    for prepared_round in rounds {
        if signal.planted_denominator
            && !prepared_round
                .items
                .iter()
                .any(|item| item.starts_with("a:plant=") && item != "a:plant=none")
        {
            continue;
        }
        counts.total += 1;
        if prepared_round.items.iter().any(|item| item == signal.item) {
            counts.successes += 1;
        }
    }
    counts
}

fn summarize_split<'a>(
    evaluations: impl IntoIterator<Item = &'a Evaluation>,
    selected_k: Option<usize>,
) -> MetricSplit {
    let (kept, filtered): (Vec<_>, Vec<_>) = evaluations
        .into_iter()
        .partition(|evaluation| evaluation.kept);
    MetricSplit {
        kept: summarize(&kept, selected_k),
        filtered: summarize(&filtered, selected_k),
    }
}

fn summarize(evaluations: &[&Evaluation], selected_k: Option<usize>) -> MetricSummary {
    if evaluations.is_empty() {
        return MetricSummary::default();
    }
    let count = evaluations.len();
    let mean = |value: &dyn Fn(&Evaluation) -> f64| {
        evaluations
            .iter()
            .map(|&evaluation| value(evaluation))
            .sum::<f64>()
            / count as f64
    };
    let mae = |predict: &dyn Fn(&Evaluation) -> f64| {
        mean(&|evaluation| (predict(evaluation) - evaluation.test_rate).abs())
    };
    let mut mae_shrunk_by_k = BTreeMap::new();
    let best_k = selected_k.or_else(|| best_k(evaluations));
    let mut best_k_mae = None;
    for k in SHRINKAGE_K {
        let shrunk_mae = mae(&|evaluation| {
            shrunk_rate(evaluation.p_team, evaluation.p_league, evaluation.n_team, k)
        });
        mae_shrunk_by_k.insert(k.to_string(), shrunk_mae);
        if Some(k) == best_k {
            best_k_mae = Some(shrunk_mae);
        }
    }

    let mean_p_league = mean(&|evaluation| evaluation.p_league);
    let mean_test_rate = mean(&|evaluation| evaluation.test_rate);
    let brier_p_team = brier_score(evaluations, |evaluation| evaluation.p_team);
    let brier_p_league = brier_score(evaluations, |evaluation| evaluation.p_league);
    let brier_p_shrunk = brier_score(evaluations, |evaluation| evaluation.p_shrunk);

    MetricSummary {
        count,
        mean_p_team: Some(mean(&|evaluation| evaluation.p_team)),
        mean_p_league: Some(mean_p_league),
        mean_test_rate: Some(mean_test_rate),
        repeat_lift_pp: Some((mean_test_rate - mean_p_league) * 100.0),
        direction_hit_rate: direction_hit_rate(evaluations),
        gap_retained: gap_retained(evaluations),
        mae_p_team: Some(mae(&|evaluation| evaluation.p_team)),
        mae_p_league: Some(mae(&|evaluation| evaluation.p_league)),
        brier_p_team,
        brier_p_league,
        brier_p_shrunk,
        bss_p_team: brier_skill_score(brier_p_team, brier_p_league),
        bss_p_shrunk: brier_skill_score(brier_p_shrunk, brier_p_league),
        mae_shrunk_by_k,
        best_k,
        best_k_mae,
    }
}

fn best_k(evaluations: &[&Evaluation]) -> Option<usize> {
    if evaluations.is_empty() {
        return None;
    }
    SHRINKAGE_K.into_iter().min_by(|left, right| {
        let mae = |k| {
            evaluations
                .iter()
                .map(|evaluation| {
                    (shrunk_rate(evaluation.p_team, evaluation.p_league, evaluation.n_team, k)
                        - evaluation.test_rate)
                        .abs()
                })
                .sum::<f64>()
                / evaluations.len() as f64
        };
        mae(*left).total_cmp(&mae(*right))
    })
}

fn direction_hit_rate(evaluations: &[&Evaluation]) -> Option<f64> {
    let eligible: Vec<_> = evaluations
        .iter()
        .filter(|evaluation| {
            evaluation.test_rate != evaluation.p_league && evaluation.p_team != evaluation.p_league
        })
        .collect();
    if eligible.is_empty() {
        return None;
    }
    let hits = eligible
        .iter()
        .filter(|evaluation| {
            ordering(evaluation.test_rate, evaluation.p_league)
                == ordering(evaluation.p_team, evaluation.p_league)
        })
        .count();
    Some(hits as f64 / eligible.len() as f64)
}

fn gap_retained(evaluations: &[&Evaluation]) -> Option<f64> {
    let (numerator, denominator) = evaluations
        .iter()
        .fold((0.0, 0.0), |(num, den), evaluation| {
            let team_gap = evaluation.p_team - evaluation.p_league;
            let test_gap = evaluation.test_rate - evaluation.p_league;
            (num + team_gap * test_gap, den + team_gap * team_gap)
        });
    (denominator > 0.0).then_some(numerator / denominator)
}

fn brier_score(
    evaluations: &[&Evaluation],
    prediction: impl Fn(&Evaluation) -> f64,
) -> Option<f64> {
    let rounds = evaluations
        .iter()
        .map(|evaluation| evaluation.test_rounds)
        .sum::<usize>();
    if rounds == 0 {
        return None;
    }
    let loss = evaluations
        .iter()
        .map(|evaluation| {
            let p = prediction(evaluation);
            let successes = evaluation.test_successes as f64;
            let failures = (evaluation.test_rounds - evaluation.test_successes) as f64;
            successes * (1.0 - p).powi(2) + failures * p.powi(2)
        })
        .sum::<f64>();
    Some(loss / rounds as f64)
}

fn brier_skill_score(model: Option<f64>, league: Option<f64>) -> Option<f64> {
    match (model, league) {
        (Some(model), Some(league)) if league > 0.0 => Some(1.0 - model / league),
        _ => None,
    }
}

fn ordering(left: f64, right: f64) -> std::cmp::Ordering {
    left.partial_cmp(&right)
        .unwrap_or(std::cmp::Ordering::Equal)
}

fn shrunk_rate(p_team: f64, p_league: f64, n_team: usize, k: usize) -> f64 {
    let n_team = n_team as f64;
    let k = k as f64;
    if n_team + k == 0.0 {
        p_league
    } else {
        (n_team * p_team + k * p_league) / (n_team + k)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Evaluation, PreparedRound, SIGNALS, analyze, assign_prequential_shrinkage, brier_score,
        direction_hit_rate, gap_retained, is_kept, prepare_rounds, rate_counts, shrunk_rate,
        training_partition,
    };
    use crate::model::{Event, Round, Side};
    use chrono::NaiveDate;

    fn make_round(
        team: &str,
        team_id: &str,
        opponent: &str,
        match_id: &str,
        date: &str,
        number: u8,
        site: char,
    ) -> Round {
        Round {
            match_id: match_id.to_owned(),
            map: "Ascent".to_owned(),
            date: date.to_owned(),
            number,
            team: team.to_owned(),
            team_id: team_id.to_owned(),
            opponent: opponent.to_owned(),
            side: Side::Attack,
            score_diff: 0,
            team_loadout: 5000,
            events: vec![Event::Plant {
                t: 35.0,
                site,
                team: team_id.to_owned(),
                x: 0.0,
                y: 0.0,
            }],
            won: true,
            pistol: false,
            label: None,
        }
    }

    fn make_evaluation(p_team: f64, p_league: f64, test_rate: f64) -> Evaluation {
        let date = NaiveDate::from_ymd_opt(2024, 1, 1).expect("valid test date");
        Evaluation {
            team: "Blue".to_owned(),
            map: "Ascent".to_owned(),
            signal: "site=A",
            signal_type: "site",
            test_game: "game".to_owned(),
            test_games: vec!["game".to_owned()],
            test_date: date,
            test_end_date: date,
            p_team,
            p_league,
            test_successes: 0,
            test_rounds: 10,
            test_rate,
            n_team: 10,
            p_shrunk: 0.0,
            shrinkage_k: 20,
            kept: false,
        }
    }

    #[test]
    fn training_rounds_are_strictly_earlier_than_the_test_date() {
        let rounds = vec![
            make_round("Blue", "blue", "Red", "blue-g1", "2024-01-01", 1, 'A'),
            make_round("Blue", "blue", "Red", "blue-same-day", "2024-01-03", 1, 'A'),
            make_round("Red", "red", "Blue", "red-g1", "2024-01-02", 1, 'B'),
            make_round("Red", "red", "Blue", "red-same-day", "2024-01-03", 1, 'B'),
            make_round("Blue", "blue", "Red", "blue-g2", "2024-01-03", 1, 'A'),
        ];
        let (prepared, skipped_dates) = prepare_rounds(&rounds);
        assert_eq!(skipped_dates, 0);
        let map_rounds: Vec<&PreparedRound<'_>> = prepared.iter().collect();
        let test_date = NaiveDate::from_ymd_opt(2024, 1, 3).expect("valid date");
        let (training_team, training_league) =
            training_partition(&map_rounds, "blue", "blue-g2", test_date);

        assert_eq!(training_team.len(), 1);
        assert_eq!(training_league.len(), 1);
        assert!(training_team.iter().all(|round| round.date < test_date));
        assert!(training_league.iter().all(|round| round.date < test_date));
    }

    #[test]
    fn always_a_team_is_kept_and_predicts_its_test_rate() {
        let mut rounds = Vec::new();
        for (game_id, date) in [("blue-g1", "2024-01-01"), ("blue-g2", "2024-01-02")] {
            for number in 0..60 {
                rounds.push(make_round(
                    "Blue",
                    "blue",
                    "Red",
                    game_id,
                    date,
                    number + 1,
                    'A',
                ));
            }
        }
        for number in 0..120 {
            rounds.push(make_round(
                "Red",
                "red",
                "Blue",
                "red-g1",
                "2024-01-01",
                number + 1,
                'B',
            ));
        }
        for number in 0..5 {
            rounds.push(make_round(
                "Blue",
                "blue",
                "Red",
                "blue-g3",
                "2024-01-03",
                number + 1,
                'A',
            ));
        }

        let analysis = analyze(&rounds, 2, 1);
        let site_a = analysis
            .evaluations
            .iter()
            .find(|evaluation| evaluation.signal == "site=A" && evaluation.test_game == "blue-g3")
            .expect("site A signal is evaluated");

        assert!(site_a.kept);
        assert_eq!(site_a.p_team, 1.0);
        assert_eq!(site_a.test_rate, 1.0);
        assert_eq!((site_a.p_team - site_a.test_rate).abs(), 0.0);
        assert!(analysis.evaluations.iter().all(|evaluation| {
            evaluation.test_game != "blue-g3" || evaluation.signal != "site=C"
        }));
    }

    #[test]
    fn horizon_pools_the_next_games_for_the_test_rate() {
        let mut rounds = Vec::new();
        for (game_id, date, site, count) in [
            ("blue-g1", "2024-01-01", 'A', 10),
            ("blue-g2", "2024-01-02", 'A', 10),
            ("blue-g3", "2024-01-03", 'A', 5),
            ("blue-g4", "2024-01-04", 'B', 4),
        ] {
            for number in 0..count {
                rounds.push(make_round(
                    "Blue",
                    "blue",
                    "Red",
                    game_id,
                    date,
                    number + 1,
                    site,
                ));
            }
        }
        for number in 0..40 {
            rounds.push(make_round(
                "Red",
                "red",
                "Blue",
                "red-g1",
                "2024-01-01",
                number + 1,
                'B',
            ));
        }

        let analysis = analyze(&rounds, 2, 2);
        let site_a = analysis
            .evaluations
            .iter()
            .find(|evaluation| evaluation.signal == "site=A" && evaluation.test_game == "blue-g3")
            .expect("site A signal is evaluated");
        assert_eq!(site_a.test_games, vec!["blue-g3", "blue-g4"]);
        assert_eq!((site_a.test_successes, site_a.test_rounds), (5, 9));
        assert!(
            analysis
                .evaluations
                .iter()
                .all(|evaluation| evaluation.test_game != "blue-g4")
        );
    }

    #[test]
    fn site_rates_use_planted_rounds_but_utility_rates_use_all_eligible_rounds() {
        let mut rounds = vec![
            make_round("Blue", "blue", "Red", "blue-g1", "2024-01-01", 1, 'A'),
            make_round("Blue", "blue", "Red", "blue-g1", "2024-01-01", 2, 'B'),
            make_round("Blue", "blue", "Red", "blue-g1", "2024-01-01", 3, 'A'),
        ];
        rounds[2].events.clear();
        let (prepared, skipped_dates) = prepare_rounds(&rounds);
        assert_eq!(skipped_dates, 0);
        let prepared_rounds: Vec<_> = prepared.iter().collect();

        let site_a = rate_counts(&prepared_rounds, SIGNALS[0]);
        let fast_exec = rate_counts(&prepared_rounds, SIGNALS[3]);
        assert_eq!((site_a.successes, site_a.total), (1, 2));
        assert_eq!((fast_exec.successes, fast_exec.total), (0, 3));
    }

    #[test]
    fn significance_alone_does_not_keep_a_near_league_rate() {
        assert!(!is_kept(5.0, 0.55, 0.5));
        assert!(is_kept(5.0, 0.8, 0.5));
        assert!(is_kept(-5.0, 0.3, 0.5));
    }

    #[test]
    fn zero_shrinkage_matches_the_team_rate() {
        assert_eq!(shrunk_rate(0.73, 0.2, 12, 0), 0.73);
    }

    #[test]
    fn gap_retention_is_the_no_intercept_ols_slope() {
        let evaluations = [
            make_evaluation(0.7, 0.5, 0.6),
            make_evaluation(0.9, 0.5, 0.8),
        ];
        let refs: Vec<_> = evaluations.iter().collect();
        assert!((gap_retained(&refs).expect("nonzero team gap") - 0.7).abs() < 1e-12);
    }

    #[test]
    fn direction_hit_rate_excludes_ties_from_both_counts() {
        let evaluations = [
            make_evaluation(0.6, 0.5, 0.6),
            make_evaluation(0.4, 0.5, 0.6),
            make_evaluation(0.7, 0.5, 0.5),
            make_evaluation(0.5, 0.5, 0.8),
        ];
        let refs: Vec<_> = evaluations.iter().collect();
        assert_eq!(direction_hit_rate(&refs), Some(0.5));
    }

    #[test]
    fn brier_score_uses_each_test_round_outcome() {
        let mut evaluation = make_evaluation(0.5, 0.4, 0.5);
        evaluation.test_successes = 2;
        evaluation.test_rounds = 4;
        let refs = [&evaluation];

        assert_eq!(brier_score(&refs, |_| 0.5), Some(0.25));
        assert_eq!(brier_score(&refs, |_| 0.0), Some(0.5));
    }

    #[test]
    fn prequential_shrinkage_does_not_use_the_current_window_outcome() {
        let mut first = make_evaluation(0.9, 0.2, 0.1);
        first.test_date = NaiveDate::from_ymd_opt(2024, 1, 2).expect("valid test date");
        first.test_end_date = NaiveDate::from_ymd_opt(2024, 1, 3).expect("valid test date");
        let mut later = make_evaluation(0.8, 0.2, 0.9);
        later.test_date = NaiveDate::from_ymd_opt(2024, 1, 3).expect("valid test date");
        later.test_end_date = later.test_date;
        let mut evaluations = [first, later];

        assign_prequential_shrinkage(&mut evaluations);

        assert_eq!(evaluations[1].shrinkage_k, 20);
        let expected = shrunk_rate(0.8, 0.2, 10, 20);
        assert_eq!(evaluations[1].p_shrunk, expected);
    }

    #[test]
    fn all_requested_signals_are_declared_once() {
        assert_eq!(SIGNALS.len(), 5);
    }
}
