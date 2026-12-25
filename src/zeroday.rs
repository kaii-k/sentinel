//! Rolling evaluation of newly observed plays and their future reuse.

use crate::anomaly;
use crate::features;
use crate::model::{Event, Round, Side};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ZeroDayReport {
    pub horizon: usize,
    pub top_fraction: f64,
    pub min_prior_games: usize,
    pub teams: usize,
    pub evaluated_games: usize,
    pub flagged: PlayMetrics,
    pub control: PlayMetrics,
    pub never_seen: NeverSeenMetrics,
    pub new_plays_by_league_prevalence: Vec<NewPlayBucketMetrics>,
    pub new_plays_by_game_frequency: Vec<NewPlayBucketMetrics>,
    pub by_prior_prevalence: Vec<StratifiedMetrics>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayMetrics {
    pub count: usize,
    pub mean_p_before: Option<f64>,
    pub mean_p_after: Option<f64>,
    pub mean_uplift_pp: Option<f64>,
    pub increase_share_excluding_ties: Option<f64>,
    pub observed_reuse_rate: Option<f64>,
    pub expected_reuse_rate: Option<f64>,
    pub reuse_ratio: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NeverSeenMetrics {
    pub flagged: PlayMetrics,
    pub control: PlayMetrics,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NewPlayBucketMetrics {
    pub bucket: String,
    pub count: usize,
    pub reuse_rate: Option<f64>,
    pub mean_p_after: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StratifiedMetrics {
    pub bucket: String,
    pub flagged: PlayMetrics,
    pub control: PlayMetrics,
}

struct PreparedRound<'a> {
    round: &'a Round,
    date: NaiveDate,
}

struct Game<'a> {
    id: String,
    date: NaiveDate,
    rounds: Vec<&'a Round>,
}

#[derive(Default)]
struct PlayCounts {
    total: usize,
    by_key: HashMap<String, usize>,
}

type LeagueHistory = BTreeMap<String, BTreeMap<NaiveDate, BTreeMap<String, PlayCounts>>>;

#[derive(Clone)]
struct Observation {
    flagged: bool,
    never_seen: bool,
    p_before: f64,
    p_league: f64,
    p_after: f64,
    game_appearances: usize,
    reused: bool,
    expected_reuse: f64,
}

struct Evaluation {
    #[cfg(test)]
    game: String,
    #[cfg(test)]
    play_key: String,
    observation: Observation,
}

struct Analysis {
    evaluations: Vec<Evaluation>,
    teams: usize,
    evaluated_games: usize,
}

/// Evaluate each game against strictly earlier games and the next `horizon` games.
pub fn run(
    rounds: &[Round],
    horizon: usize,
    top_fraction: f64,
    min_prior_games: usize,
) -> ZeroDayReport {
    let horizon = horizon.max(1);
    let top_fraction = if top_fraction.is_finite() {
        top_fraction.clamp(0.0, 1.0)
    } else {
        0.1
    };
    let analysis = analyze(rounds, horizon, top_fraction, min_prior_games);
    let flagged = metrics(
        analysis
            .evaluations
            .iter()
            .filter(|row| row.observation.flagged),
    );
    let control = metrics(
        analysis
            .evaluations
            .iter()
            .filter(|row| !row.observation.flagged),
    );
    let never_seen = NeverSeenMetrics {
        flagged: metrics(
            analysis
                .evaluations
                .iter()
                .filter(|row| row.observation.flagged && row.observation.never_seen),
        ),
        control: metrics(
            analysis
                .evaluations
                .iter()
                .filter(|row| !row.observation.flagged && row.observation.never_seen),
        ),
    };
    let new_plays: Vec<_> = analysis
        .evaluations
        .iter()
        .filter(|row| row.observation.never_seen)
        .collect();
    let new_plays_by_league_prevalence = ["<2%", "2-5%", "5-10%", ">10%"]
        .into_iter()
        .map(|bucket| {
            bucket_metrics(
                bucket,
                new_plays
                    .iter()
                    .copied()
                    .filter(|row| league_prevalence_bucket(row.observation.p_league) == bucket),
            )
        })
        .collect();
    let new_plays_by_game_frequency = ["1", "2+"]
        .into_iter()
        .map(|bucket| {
            bucket_metrics(
                bucket,
                new_plays.iter().copied().filter(|row| {
                    if bucket == "1" {
                        row.observation.game_appearances == 1
                    } else {
                        row.observation.game_appearances >= 2
                    }
                }),
            )
        })
        .collect();
    let by_prior_prevalence = ["0", "(0,5%]", "(5,15%]", ">15%"]
        .into_iter()
        .map(|bucket| {
            let in_bucket: Vec<_> = analysis
                .evaluations
                .iter()
                .filter(|row| prior_prevalence_bucket(row.observation.p_before) == bucket)
                .collect();
            StratifiedMetrics {
                bucket: bucket.to_owned(),
                flagged: metrics(
                    in_bucket
                        .iter()
                        .copied()
                        .filter(|row| row.observation.flagged),
                ),
                control: metrics(in_bucket.into_iter().filter(|row| !row.observation.flagged)),
            }
        })
        .collect();

    ZeroDayReport {
        horizon,
        top_fraction,
        min_prior_games,
        teams: analysis.teams,
        evaluated_games: analysis.evaluated_games,
        flagged,
        control,
        never_seen,
        new_plays_by_league_prevalence,
        new_plays_by_game_frequency,
        by_prior_prevalence,
    }
}

pub fn print_table(report: &ZeroDayReport) {
    println!("Zero-day play reuse (all plays)");
    print_metrics_header();
    print_metrics("FLAGGED", &report.flagged);
    print_metrics("CONTROL", &report.control);
    println!("Zero-day plays (p_before = 0)");
    print_metrics_header();
    print_metrics("FLAGGED", &report.never_seen.flagged);
    print_metrics("CONTROL", &report.never_seen.control);
    println!("New plays by prior league prevalence (all test rounds)");
    print_bucket_header();
    for bucket in &report.new_plays_by_league_prevalence {
        print_bucket(bucket);
    }
    println!("New plays by appearances in test game (all test rounds)");
    print_bucket_header();
    for bucket in &report.new_plays_by_game_frequency {
        print_bucket(bucket);
    }
    println!("Flagged vs control by team prior prevalence");
    println!(
        "{:<10} {:>8} {:>8} {:>9} {:>9}",
        "Bucket", "Group", "Count", "Reuse", "After"
    );
    for bucket in &report.by_prior_prevalence {
        for (group, metrics) in [("FLAGGED", &bucket.flagged), ("CONTROL", &bucket.control)] {
            println!(
                "{:<10} {:>8} {:>8} {:>9} {:>9}",
                bucket.bucket,
                group,
                metrics.count,
                percent(metrics.observed_reuse_rate),
                percent(metrics.mean_p_after),
            );
        }
    }
}

fn print_bucket_header() {
    println!(
        "{:<12} {:>8} {:>9} {:>9}",
        "Bucket", "Count", "Reuse", "After"
    );
}

fn print_bucket(bucket: &NewPlayBucketMetrics) {
    println!(
        "{:<12} {:>8} {:>9} {:>9}",
        bucket.bucket,
        bucket.count,
        percent(bucket.reuse_rate),
        percent(bucket.mean_p_after),
    );
}

fn print_metrics_header() {
    println!(
        "{:<10} {:>7} {:>9} {:>9} {:>10} {:>8} {:>9} {:>9} {:>8}",
        "Group", "Count", "Before", "After", "Uplift pp", "Increase", "Reuse", "Expected", "Ratio"
    );
}

fn print_metrics(name: &str, metrics: &PlayMetrics) {
    println!(
        "{name:<10} {:>7} {:>8} {:>8} {:>9} {:>8} {:>8} {:>8} {:>8}",
        metrics.count,
        percent(metrics.mean_p_before),
        percent(metrics.mean_p_after),
        metrics
            .mean_uplift_pp
            .map(|value| format!("{value:+.1}"))
            .unwrap_or_else(|| "—".to_owned()),
        percent(metrics.increase_share_excluding_ties),
        percent(metrics.observed_reuse_rate),
        percent(metrics.expected_reuse_rate),
        metrics
            .reuse_ratio
            .map(|value| format!("{value:.2}x"))
            .unwrap_or_else(|| "—".to_owned()),
    );
}

fn percent(value: Option<f64>) -> String {
    value
        .map(|value| format!("{:.1}%", value * 100.0))
        .unwrap_or_else(|| "—".to_owned())
}

fn analyze(
    rounds: &[Round],
    horizon: usize,
    top_fraction: f64,
    min_prior_games: usize,
) -> Analysis {
    let (mut by_team_map, skipped_dates) = group_games(rounds);
    if skipped_dates > 0 {
        eprintln!(
            "Warning: skipped {skipped_dates} attack-side, non-pistol rounds with invalid scheduled_start dates"
        );
    }

    let teams = by_team_map
        .keys()
        .map(|(team, _)| team)
        .collect::<HashSet<_>>()
        .len();
    let play_keys: HashMap<usize, Option<String>> = by_team_map
        .values()
        .flat_map(|games| games.iter())
        .flat_map(|game| game.rounds.iter().copied())
        .map(|round| (round as *const Round as usize, play_key(round)))
        .collect();
    let league_history = build_league_history(&by_team_map, &play_keys);
    let mut evaluations = Vec::new();
    let mut evaluated_games = 0;
    for ((team_key, map_key), games) in by_team_map.iter_mut() {
        games.sort_by(|left, right| {
            left.date
                .cmp(&right.date)
                .then_with(|| left.id.cmp(&right.id))
        });
        for (index, game) in games.iter().enumerate() {
            let prior_games: Vec<_> = games
                .iter()
                .filter(|prior| prior.date < game.date)
                .collect();
            if prior_games.len() < min_prior_games {
                continue;
            }
            let baseline_rounds = prior_rounds(&prior_games, game.date);
            let baseline_planted = baseline_rounds
                .iter()
                .filter(|round| anomaly::is_anomaly_round(round))
                .count();
            if baseline_planted == 0 {
                continue;
            }
            let baseline_plays = play_counts(&baseline_rounds, &play_keys);
            let (league_planted, league_plays) =
                league_counts_before(&league_history, map_key, team_key, game.date);

            let future_games: Vec<_> = games.iter().skip(index + 1).take(horizon).collect();
            let future_rounds: Vec<_> = future_games
                .iter()
                .flat_map(|future| future.rounds.iter().copied())
                .filter(|round| anomaly::is_anomaly_round(round))
                .collect();
            let future_planted = future_rounds.len();
            if future_planted < 5 {
                continue;
            }
            let future_plays = play_counts(&future_rounds, &play_keys);

            let baseline = anomaly::build_baseline_from_refs(baseline_rounds.iter().copied());
            let test_rounds: Vec<_> = game
                .rounds
                .iter()
                .copied()
                .filter(|round| anomaly::is_anomaly_round(round))
                .filter_map(|round| {
                    cached_play_key(round, &play_keys)
                        .map(|key| (round, key, anomaly::surprise(&baseline, round)))
                })
                .collect();
            if test_rounds.is_empty() {
                continue;
            }
            let game_play_counts =
                test_rounds
                    .iter()
                    .fold(HashMap::new(), |mut counts, (_, key, _)| {
                        *counts.entry(key.clone()).or_insert(0_usize) += 1;
                        counts
                    });
            let flagged_count = ((test_rounds.len() as f64 * top_fraction).ceil() as usize)
                .max(1)
                .min(test_rounds.len());
            let mut scored: Vec<_> = test_rounds.into_iter().enumerate().collect();
            scored.sort_by(|left, right| {
                right
                    .1
                    .2
                    .total_cmp(&left.1.2)
                    .then_with(|| left.1.0.number.cmp(&right.1.0.number))
                    .then_with(|| left.0.cmp(&right.0))
            });
            let flagged_indices: HashSet<_> = scored
                .iter()
                .take(flagged_count)
                .map(|(index, _)| *index)
                .collect();

            for (index, (_round, key, _score)) in scored {
                let before_count = baseline_plays.get(&key).copied().unwrap_or(0);
                let after_count = future_plays.get(&key).copied().unwrap_or(0);
                let p_before = before_count as f64 / baseline_planted as f64;
                let p_league = if league_planted == 0 {
                    0.0
                } else {
                    league_plays.get(&key).copied().unwrap_or(0) as f64 / league_planted as f64
                };
                let p_after = after_count as f64 / future_planted as f64;
                let observation = Observation {
                    flagged: flagged_indices.contains(&index),
                    never_seen: before_count == 0,
                    p_before,
                    p_league,
                    p_after,
                    game_appearances: game_play_counts.get(&key).copied().unwrap_or(0),
                    reused: after_count > 0,
                    expected_reuse: 1.0 - (1.0 - p_before).powf(future_planted as f64),
                };
                evaluations.push(Evaluation {
                    #[cfg(test)]
                    game: _round.match_id.clone(),
                    #[cfg(test)]
                    play_key: key,
                    observation,
                });
            }
            evaluated_games += 1;
        }
    }

    Analysis {
        evaluations,
        teams,
        evaluated_games,
    }
}

pub(crate) fn league_prevalence_bucket(prevalence: f64) -> &'static str {
    if prevalence < 0.02 {
        "<2%"
    } else if prevalence < 0.05 {
        "2-5%"
    } else if prevalence <= 0.10 {
        "5-10%"
    } else {
        ">10%"
    }
}

fn prior_prevalence_bucket(prevalence: f64) -> &'static str {
    if prevalence <= 0.0 {
        "0"
    } else if prevalence <= 0.05 {
        "(0,5%]"
    } else if prevalence <= 0.15 {
        "(5,15%]"
    } else {
        ">15%"
    }
}

fn bucket_metrics<'a>(
    bucket: &str,
    rows: impl Iterator<Item = &'a Evaluation>,
) -> NewPlayBucketMetrics {
    let rows: Vec<_> = rows.collect();
    let count = rows.len();
    NewPlayBucketMetrics {
        bucket: bucket.to_owned(),
        count,
        reuse_rate: (count > 0).then(|| {
            rows.iter().filter(|row| row.observation.reused).count() as f64 / count as f64
        }),
        mean_p_after: (count > 0)
            .then(|| rows.iter().map(|row| row.observation.p_after).sum::<f64>() / count as f64),
    }
}

fn group_games(rounds: &[Round]) -> (BTreeMap<(String, String), Vec<Game<'_>>>, usize) {
    let mut grouped: BTreeMap<(String, String, String), Vec<PreparedRound<'_>>> = BTreeMap::new();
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
        grouped
            .entry((
                round.team.to_ascii_lowercase(),
                round.map.to_ascii_lowercase(),
                round.match_id.clone(),
            ))
            .or_default()
            .push(PreparedRound { round, date });
    }

    let mut by_team_map: BTreeMap<(String, String), Vec<Game<'_>>> = BTreeMap::new();
    for ((team_key, map_key, id), prepared) in grouped {
        let Some(date) = prepared.iter().map(|round| round.date).min() else {
            continue;
        };
        by_team_map
            .entry((team_key, map_key))
            .or_default()
            .push(Game {
                id,
                date,
                rounds: prepared.into_iter().map(|round| round.round).collect(),
            });
    }
    (by_team_map, skipped_dates)
}

fn prior_rounds<'a>(games: &[&Game<'a>], test_date: NaiveDate) -> Vec<&'a Round> {
    games
        .iter()
        .filter(|game| game.date < test_date)
        .flat_map(|game| game.rounds.iter().copied())
        .collect()
}

fn cached_play_key(round: &Round, play_keys: &HashMap<usize, Option<String>>) -> Option<String> {
    play_keys
        .get(&(round as *const Round as usize))
        .cloned()
        .flatten()
}

fn build_league_history(
    by_team_map: &BTreeMap<(String, String), Vec<Game<'_>>>,
    play_keys: &HashMap<usize, Option<String>>,
) -> LeagueHistory {
    let mut history = LeagueHistory::new();
    for ((team, map), games) in by_team_map {
        for game in games {
            for round in &game.rounds {
                if !anomaly::is_anomaly_round(round) {
                    continue;
                }
                let counts = history
                    .entry(map.clone())
                    .or_default()
                    .entry(game.date)
                    .or_default()
                    .entry(team.clone())
                    .or_default();
                counts.total += 1;
                if let Some(key) = cached_play_key(round, play_keys) {
                    *counts.by_key.entry(key).or_default() += 1;
                }
            }
        }
    }
    history
}

fn league_counts_before(
    history: &LeagueHistory,
    map: &str,
    team: &str,
    test_date: NaiveDate,
) -> (usize, HashMap<String, usize>) {
    let mut total = 0;
    let mut by_key = HashMap::new();
    if let Some(days) = history.get(map) {
        for (_, teams) in days.range(..test_date) {
            for (other_team, counts) in teams {
                if other_team == team {
                    continue;
                }
                total += counts.total;
                for (key, count) in &counts.by_key {
                    *by_key.entry(key.clone()).or_default() += *count;
                }
            }
        }
    }
    (total, by_key)
}

fn play_counts(
    rounds: &[&Round],
    play_keys: &HashMap<usize, Option<String>>,
) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for round in rounds {
        if let Some(key) = cached_play_key(round, play_keys) {
            *counts.entry(key).or_insert(0) += 1;
        }
    }
    counts
}

pub(crate) fn play_key(round: &Round) -> Option<String> {
    let (time, site) = round
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Plant { t, site, team, .. } if is_our_team(round, team) && t.is_finite() => {
                Some((*t, *site))
            }
            _ => None,
        })
        .min_by(|left, right| left.0.total_cmp(&right.0))?;
    let fast_exec = features::round_to_items(round)
        .iter()
        .any(|item| item == "a:exec_agents=4+");
    play_key_from_parts(site, time, fast_exec)
}

pub(crate) fn play_key_from_parts(site: char, time: f32, fast_exec: bool) -> Option<String> {
    if !time.is_finite() {
        return None;
    }
    let bucket = if time < 40.0 {
        "<40s"
    } else if time <= 70.0 {
        "40-70s"
    } else {
        ">70s"
    };
    let exec = if fast_exec { "fast" } else { "std" };
    Some(format!("{}|{bucket}|{exec}", site.to_ascii_uppercase()))
}

fn is_our_team(round: &Round, event_team: &str) -> bool {
    !event_team.is_empty()
        && (event_team.eq_ignore_ascii_case(&round.team_id)
            || event_team.eq_ignore_ascii_case(&round.team))
}

fn metrics<'a>(observations: impl Iterator<Item = &'a Evaluation>) -> PlayMetrics {
    let observations: Vec<_> = observations.collect();
    let count = observations.len();
    if count == 0 {
        return PlayMetrics::default();
    }
    let mean = |value: &dyn Fn(&Observation) -> f64| {
        observations
            .iter()
            .map(|evaluation| value(&evaluation.observation))
            .sum::<f64>()
            / count as f64
    };
    let directional: Vec<_> = observations
        .iter()
        .map(|evaluation| &evaluation.observation)
        .filter(|observation| observation.p_after != observation.p_before)
        .collect();
    let increase_share_excluding_ties = (!directional.is_empty()).then(|| {
        directional
            .iter()
            .filter(|observation| observation.p_after > observation.p_before)
            .count() as f64
            / directional.len() as f64
    });
    let observed_reuse_rate = mean(&|observation| if observation.reused { 1.0 } else { 0.0 });
    let expected_reuse_rate = mean(&|observation| observation.expected_reuse);
    PlayMetrics {
        count,
        mean_p_before: Some(mean(&|observation| observation.p_before)),
        mean_p_after: Some(mean(&|observation| observation.p_after)),
        mean_uplift_pp: Some(mean(&|observation| {
            (observation.p_after - observation.p_before) * 100.0
        })),
        increase_share_excluding_ties,
        observed_reuse_rate: Some(observed_reuse_rate),
        expected_reuse_rate: Some(expected_reuse_rate),
        reuse_ratio: (expected_reuse_rate > 0.0)
            .then_some(observed_reuse_rate / expected_reuse_rate),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Evaluation, LeagueHistory, Observation, PlayCounts, analyze, group_games,
        league_counts_before, league_prevalence_bucket, metrics, play_key, prior_prevalence_bucket,
        prior_rounds, run,
    };
    use crate::model::{Event, Round, Side};
    use chrono::NaiveDate;

    fn round(game: &str, date: &str, number: u8, site: char, plant_time: f32) -> Round {
        Round {
            match_id: game.to_owned(),
            map: "Ascent".to_owned(),
            date: date.to_owned(),
            number,
            team: "Blue".to_owned(),
            team_id: "blue".to_owned(),
            opponent: "Red".to_owned(),
            side: Side::Attack,
            score_diff: 0,
            team_loadout: 5000,
            events: vec![Event::Plant {
                t: plant_time,
                site,
                team: "blue".to_owned(),
                x: 0.0,
                y: 0.0,
            }],
            won: true,
            pistol: false,
            label: None,
        }
    }

    #[test]
    fn baseline_games_never_include_rounds_on_or_after_test_date() {
        let rounds = vec![
            round("g1", "2024-01-01", 1, 'B', 50.0),
            round("same-day", "2024-01-03", 1, 'B', 50.0),
            round("g3", "2024-01-04", 1, 'A', 50.0),
        ];
        let (mut by_team_map, _) = group_games(&rounds);
        let games = by_team_map.values_mut().next().expect("group exists");
        let test_date = NaiveDate::from_ymd_opt(2024, 1, 3).expect("valid date");
        let refs: Vec<_> = games.iter().collect();
        let baseline = prior_rounds(&refs, test_date);

        assert_eq!(baseline.len(), 1);
        assert_eq!(baseline[0].match_id, "g1");
        assert!(baseline.iter().all(|round| {
            NaiveDate::parse_from_str(&round.date, "%Y-%m-%d").expect("valid baseline date")
                < test_date
        }));
    }

    #[test]
    fn new_play_is_flagged_and_has_positive_future_uplift() {
        let mut rounds = Vec::new();
        for (game, date) in [("g1", "2024-01-01"), ("g2", "2024-01-02")] {
            for number in 1..=5 {
                rounds.push(round(game, date, number, 'B', 50.0));
            }
        }
        rounds.push(round("g3", "2024-01-03", 1, 'A', 50.0));
        for number in 2..=10 {
            rounds.push(round("g3", "2024-01-03", number, 'B', 50.0));
        }
        for (game, date) in [
            ("g4", "2024-01-04"),
            ("g5", "2024-01-05"),
            ("g6", "2024-01-06"),
        ] {
            for number in 1..=5 {
                rounds.push(round(game, date, number, 'A', 50.0));
            }
        }

        let analysis = analyze(&rounds, 3, 0.1, 2);
        let report = run(&rounds, 3, 0.1, 2);
        let intro = analysis
            .evaluations
            .iter()
            .find(|row| row.game == "g3" && row.play_key == "A|40-70s|std")
            .expect("new play evaluation exists");

        assert!(intro.observation.flagged);
        assert_eq!(intro.observation.p_before, 0.0);
        assert!(intro.observation.p_after > intro.observation.p_before);
        assert!(
            report
                .flagged
                .mean_uplift_pp
                .is_some_and(|uplift| uplift > 0.0)
        );
    }

    #[test]
    fn reuse_ratio_is_observed_rate_divided_by_expected_rate() {
        let row = Evaluation {
            game: "g".to_owned(),
            play_key: "A|40-70s|std".to_owned(),
            observation: Observation {
                flagged: true,
                never_seen: false,
                p_before: 0.1,
                p_league: 0.03,
                p_after: 0.2,
                game_appearances: 1,
                reused: true,
                expected_reuse: 0.5,
            },
        };
        let summary = metrics([&row].into_iter());

        assert_eq!(summary.observed_reuse_rate, Some(1.0));
        assert_eq!(summary.expected_reuse_rate, Some(0.5));
        assert_eq!(summary.reuse_ratio, Some(2.0));
    }

    #[test]
    fn play_key_uses_plant_time_bucket_and_fast_exec_label() {
        let mut planted = round("g", "2024-01-01", 1, 'c', 39.9);
        assert_eq!(play_key(&planted).as_deref(), Some("C|<40s|std"));
        planted.events[0] = Event::Plant {
            t: 70.0,
            site: 'A',
            team: "blue".to_owned(),
            x: 0.0,
            y: 0.0,
        };
        planted.events.extend((0..4).map(|index| Event::Ability {
            t: 10.0,
            player: format!("player-{index}"),
            agent: format!("agent-{index}"),
            ability: "Utility".to_owned(),
            team: "blue".to_owned(),
            x: 0.0,
            y: 0.0,
        }));
        assert_eq!(play_key(&planted).as_deref(), Some("A|40-70s|fast"));
    }

    #[test]
    fn prevalence_breakdown_buckets_assign_boundaries() {
        assert_eq!(league_prevalence_bucket(0.019), "<2%");
        assert_eq!(league_prevalence_bucket(0.02), "2-5%");
        assert_eq!(league_prevalence_bucket(0.05), "5-10%");
        assert_eq!(league_prevalence_bucket(0.10), "5-10%");
        assert_eq!(league_prevalence_bucket(0.101), ">10%");
        assert_eq!(prior_prevalence_bucket(0.0), "0");
        assert_eq!(prior_prevalence_bucket(0.05), "(0,5%]");
        assert_eq!(prior_prevalence_bucket(0.15), "(5,15%]");
        assert_eq!(prior_prevalence_bucket(0.151), ">15%");
    }

    #[test]
    fn league_prevalence_uses_only_other_teams_before_test_date() {
        let test_date = NaiveDate::from_ymd_opt(2024, 1, 3).expect("valid date");
        let mut history = LeagueHistory::new();
        let mut add = |date: NaiveDate, team: &str, total: usize, key_count: usize| {
            let counts = history
                .entry("ascent".to_owned())
                .or_default()
                .entry(date)
                .or_default()
                .entry(team.to_owned())
                .or_insert_with(PlayCounts::default);
            counts.total = total;
            if key_count > 0 {
                counts.by_key.insert("A|<40s|std".to_owned(), key_count);
            }
        };
        add(
            NaiveDate::from_ymd_opt(2024, 1, 1).expect("valid date"),
            "blue",
            9,
            9,
        );
        add(
            NaiveDate::from_ymd_opt(2024, 1, 1).expect("valid date"),
            "red",
            4,
            2,
        );
        add(test_date, "green", 5, 5);
        add(
            NaiveDate::from_ymd_opt(2024, 1, 4).expect("valid date"),
            "yellow",
            7,
            7,
        );

        let (total, keys) = league_counts_before(&history, "ascent", "blue", test_date);

        assert_eq!(total, 4);
        assert_eq!(keys.get("A|<40s|std"), Some(&2));
    }
}
