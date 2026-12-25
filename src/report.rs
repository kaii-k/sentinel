//! Reporting for mined rules and anomalous rounds.

use crate::anomaly::Flag;
use crate::backtest::ShrinkageConfig;
use crate::features::round_to_items;
use crate::mining::{LeagueRound, Signature, compare_rules};
use crate::model::{Event, Round, Side};
use crate::zeroday::ZeroDayReport;
use chrono::NaiveDate;
use maud::{Markup, PreEscaped, html};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

const STYLE: &str = r#"
:root { color-scheme: dark; --accent: #00AEEF; --bg: #0b1118; --panel: #121c27; --muted: #9aabba; --line: #263545; }
* { box-sizing: border-box; }
body { margin: 0; background: var(--bg); color: #e8f0f7; font-family: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif; line-height: 1.5; }
main { width: min(1080px, calc(100% - 32px)); margin: 0 auto; padding: 48px 0; }
header { border-bottom: 1px solid var(--line); padding-bottom: 28px; margin-bottom: 36px; }
.eyebrow { color: var(--accent); font-size: .78rem; font-weight: 750; letter-spacing: .14em; text-transform: uppercase; }
h1 { margin: 8px 0; font-size: clamp(1.8rem, 5vw, 3rem); line-height: 1.15; }
h2 { font-size: 1.45rem; margin: 0 0 18px; }
.meta, .muted { color: var(--muted); }
.meta { display: flex; flex-wrap: wrap; gap: 8px 24px; margin-top: 16px; }
section { margin: 0 0 42px; }
.signature { background: var(--panel); border: 1px solid var(--line); border-radius: 12px; padding: 22px; margin: 14px 0; }
.signature-heading { margin: 0 0 8px; color: var(--accent); font-size: .9rem; letter-spacing: .08em; }
.signature-summary { margin: 0 0 16px; font-weight: 600; }
.help { margin: -12px 0 18px; font-size: .9rem; }
.chips { display: flex; flex-wrap: wrap; gap: 8px; margin-bottom: 18px; }
.chip { border: 1px solid #28516a; border-radius: 999px; color: #a9e8ff; background: #102b3a; padding: 4px 11px; font-size: .84rem; }
.action { display: grid; grid-template-columns: minmax(150px, 1.1fr) minmax(100px, 1.5fr) minmax(185px, 1fr); align-items: center; gap: 12px; padding: 10px 0; border-top: 1px solid var(--line); }
.action-name { font-weight: 650; }
.bar-track { height: 9px; overflow: hidden; background: #263545; border-radius: 99px; }
.bar { display: block; height: 100%; background: var(--accent); border-radius: inherit; }
.metrics { color: var(--muted); font-size: .88rem; white-space: nowrap; }
table { width: 100%; border-collapse: collapse; background: var(--panel); border: 1px solid var(--line); border-radius: 10px; overflow: hidden; }
th, td { text-align: left; vertical-align: top; padding: 13px 15px; border-bottom: 1px solid var(--line); }
th { color: #a9e8ff; font-size: .82rem; letter-spacing: .04em; }
tbody tr:last-child td { border-bottom: 0; }
.unusual { display: flex; flex-wrap: wrap; gap: 8px; }
.unusual .chip { font-size: .78rem; }
.sig { font-weight: 750; color: #a9e8ff; }
.small-sample { display: inline-block; margin-left: 6px; font-size: .78rem; }
.takeaway-label { display: inline-block; margin-right: 7px; padding: 1px 6px; border: 1px solid var(--line); border-radius: 999px; color: #a9e8ff; font-size: .72rem; font-weight: 750; text-transform: uppercase; }
footer { border-top: 1px solid var(--line); padding-top: 18px; color: var(--muted); font-size: .88rem; }
@media (max-width: 680px) { main { padding: 30px 0; } .action { grid-template-columns: 1fr auto; } .bar-track { grid-column: 1 / -1; grid-row: 2; } .metrics { text-align: right; } table { display: block; overflow-x: auto; } }
"#;

/// Render a self-contained HTML scouting report.
pub fn render(
    team: &str,
    rounds: &[Round],
    signatures: &[Signature],
    flags: &[Flag],
    league: Option<&[LeagueRound]>,
    elapsed_ms: f64,
) -> String {
    render_with_shrinkage(team, rounds, signatures, flags, league, elapsed_ms, None)
}

pub fn render_with_shrinkage(
    team: &str,
    rounds: &[Round],
    signatures: &[Signature],
    flags: &[Flag],
    league: Option<&[LeagueRound]>,
    elapsed_ms: f64,
    shrinkage: Option<&ShrinkageConfig>,
) -> String {
    render_with_zero_day(
        team, rounds, signatures, flags, league, elapsed_ms, shrinkage, None,
    )
}

pub fn render_with_zero_day(
    team: &str,
    rounds: &[Round],
    signatures: &[Signature],
    flags: &[Flag],
    league: Option<&[LeagueRound]>,
    elapsed_ms: f64,
    shrinkage: Option<&ShrinkageConfig>,
    zero_day: Option<&ZeroDayReport>,
) -> String {
    let shrinkage = shrinkage.filter(|config| config.held_out_games > 0);
    let tendencies = map_tendencies(rounds, league, team, shrinkage);
    let takeaways = map_takeaways(&tendencies, shrinkage.is_some() && league.is_some());
    let usual = usual_summaries(rounds);
    let new_plays = new_play_rows(rounds, league, team, zero_day);
    let date_range = date_range(rounds);
    let series_count = series_count(rounds);
    html! {
        (PreEscaped("<!DOCTYPE html>"))
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                title { "Sentinel scouting report — " (team) }
                style { (PreEscaped(STYLE)) }
            }
            body {
                main {
                    header {
                        div class="eyebrow" { "Sentinel · Valorant scouting" }
                        h1 { "SENTINEL — Scouting report: " (team) }
                        div class="meta" {
                            span { (rounds.len()) " rounds analyzed" }
                            span { (date_range) " · " (series_count) " series" }
                            span { "Generated in " (format!("{elapsed_ms:.1}")) " ms" }
                        }
                    }

                    section aria-labelledby="takeaways-heading" {
                        h2 id="takeaways-heading" { "Key takeaways" }
                        @if let Some(watch) = takeaways.first().filter(|takeaway| takeaway.fallback) {
                                p class="muted" { "No reliable differences from the league yet — sample too small" }
                                @if !watch.text.is_empty() {
                                    ul {
                                        li {
                                            span class="takeaway-label" { "watch" }
                                            (watch.text)
                                        }
                                    }
                                }
                            } @else {
                                ul {
                                    @for takeaway in &takeaways {
                                        li {
                                            span class="takeaway-label" { (takeaway.label) }
                                            (takeaway.text)
                                        }
                                    }
                                }
                        }
                    }

                    section aria-labelledby="map-tendencies-heading" {
                        h2 id="map-tendencies-heading" { "Map tendencies (attack, non-pistol)" }
                        @if tendencies.is_empty() {
                            p class="muted" { "No maps have at least 10 attack, non-pistol rounds." }
                        } @else {
                            table {
                                thead {
                                    tr {
                                        th scope="col" { "Map" }
                                        th scope="col" { "Rounds" }
                                        th scope="col" { "Site split" }
                                        th scope="col" { "Median plant time" }
                                        th scope="col" { "Fast exec %" }
                                        th scope="col" { "First util <5s %" }
                                        th scope="col" { "Opening won %" }
                                    }
                                }
                                tbody {
                                    @for tendency in &tendencies {
                                        tr class=(if tendency.rounds < 20 { "muted" } else { "" }) {
                                            td { (&tendency.map) }
                                            td {
                                                (tendency.rounds)
                                                @if tendency.rounds < 20 {
                                                    span class="small-sample" { "small sample" }
                                                }
                                            }
                                            td { (site_split_label(tendency)) }
                                            td {
                                                @if let Some(time) = tendency.median_plant_time {
                                                    (format!("{time:.1}s"))
                                                    @if let Some(league_time) = tendency.league_median_plant_time {
                                                        " (league " (format!("{league_time:.1}s")) ")"
                                                    }
                                                } @else {
                                                    "—"
                                                }
                                            }
                                            td { (percentage_label(&tendency.fast_exec)) }
                                            td { (percentage_label(&tendency.first_util_fast)) }
                                            td {
                                                @if let Some(opening_won) = &tendency.opening_won {
                                                    (percentage_label(opening_won))
                                                } @else {
                                                    "—"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    section aria-labelledby="signatures-heading" {
                        h2 id="signatures-heading" { "Signatures" }
                        p class="muted help" {
                            "How to read this: worst-case = 95% lower bound; league = same situation for every other team in the dataset; × = how many times more often than the league."
                        }
                        @if signatures.is_empty() {
                            p class="muted" { "No signatures met the mining thresholds." }
                        } @else {
                            @for (index, signature) in signatures.iter().take(8).enumerate() {
                                article class="signature" {
                                    h3 class="signature-heading" { "SIGNATURE #" (index + 1) }
                                    p class="signature-summary" { (signature_summary(signature)) }
                                    div class="chips" aria-label="Conditions" {
                                        @for condition in &signature.conditions {
                                            span class="chip" { (condition_label(condition)) }
                                        }
                                    }
                                    @for rule in &signature.actions {
                                        @let confidence = if rule.confidence.is_finite() {
                                            rule.confidence.clamp(0.0, 1.0) * 100.0
                                        } else {
                                            0.0
                                        };
                                        div class="action" {
                                            span class="action-name" { (action_label(&rule.action)) }
                                            div class="bar-track" aria-label=(format!("{confidence:.0}% confidence")) {
                                                span class="bar" style=(format!("width: {confidence:.1}%")) {}
                                            }
                                            span class="metrics" {
                                                (format!("{:.0}%", rule.confidence * 100.0))
                                                " · worst-case ≥"
                                                (format!("{:.0}%", rule.wilson_lower * 100.0))
                                                " · lift " (format!("{:.1}", rule.lift))
                                                " · n=" (rule.support)
                                                @if let Some(league_conf) = rule.league_conf {
                                                    " · league " (format!("{:.0}%", league_conf * 100.0))
                                                    " (" (rule.vs_league.map(multiplier_label).unwrap_or_else(|| "—".to_owned())) "×)"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    section aria-labelledby="new-plays-heading" {
                        h2 id="new-plays-heading" { "New this match" }
                        @if new_plays.is_empty() {
                            p class="muted" { "No new plays on maps with enough history." }
                        } @else {
                            table {
                                thead {
                                    tr {
                                        th scope="col" { "New play" }
                                    }
                                }
                                tbody {
                                    @for play in &new_plays {
                                        tr {
                                            td {
                                                (capitalize_map(&play.map))
                                                " · " (play.site) " · "
                                                (if play.fast_exec { "fast exec" } else { "standard exec" })
                                                " ("
                                                @for (index, timing) in play.timing_buckets.iter().enumerate() {
                                                    @if index > 0 { ", " }
                                                    (timing)
                                                }
                                                ") — new · league "
                                                (play.league_prevalence.map_or_else(|| "—".to_owned(), |rate| format!("{:.0}%", rate * 100.0)))
                                                " · comes back "
                                                (play.comeback_rate.map_or_else(|| "—".to_owned(), |rate| format!("~{:.0}%", rate * 100.0)))
                                                " · "
                                                @for (index, number) in play.rounds.iter().enumerate() {
                                                    @if index > 0 { ", " }
                                                    "R" (number)
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        details {
                            summary { "Unusual rounds (one-offs)" }
                            @if flags.is_empty() {
                                p class="muted" { "No anomaly flags were produced." }
                            } @else {
                                table {
                                    thead {
                                        tr {
                                            th scope="col" { "Map" }
                                            th scope="col" { "Usually" }
                                            th scope="col" { "Match" }
                                            th scope="col" { "Round" }
                                            th scope="col" { "Score" }
                                            th scope="col" { "Unusual actions" }
                                        }
                                    }
                                    tbody {
                                        @for flag in flags.iter().take(10) {
                                            tr {
                                                td { (capitalize_map(&flag.map)) }
                                                td { (usual.get(&map_key(&flag.map)).map(String::as_str).unwrap_or("—")) }
                                                td { (&flag.match_id) }
                                                td { "R" (flag.number) }
                                                td { (format!("{:.2}", flag.score)) }
                                                td {
                                                    div class="unusual" {
                                                        @for item in flag.unusual.iter().filter(|item| !item.starts_with("a:first_kill=")) {
                                                            span class="chip" { (action_label(item)) }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    footer {
                        "Generated by Sentinel · github.com/kaii-k/sentinel · Sites auto-detected by k-means on all GRID plants."
                        @if let Some(shrinkage) = shrinkage {
                            @if shrinkage.held_out_games > 0 {
                                br;
                                (format!("Forecasts calibrated on {} held-out games.", format_count(shrinkage.held_out_games)))
                            }
                        }
                    }
                }
            }
        }
    }
    .into_string()
}

#[derive(Debug, Default)]
struct TendencyStats {
    rounds: usize,
    site_counts: BTreeMap<char, usize>,
    planted_rounds: usize,
    plant_times: Vec<f32>,
    fast_exec_rounds: usize,
    first_util_fast_rounds: usize,
    opening_duels: usize,
    opening_won: usize,
}

impl TendencyStats {
    fn record_items(&mut self, items: &[String]) {
        self.rounds += 1;
        if items.iter().any(|item| item == "a:exec_agents=4+") {
            self.fast_exec_rounds += 1;
        }
        if items.iter().any(|item| item == "a:first_util_t<5s") {
            self.first_util_fast_rounds += 1;
        }
        let won_opening = items.iter().any(|item| item.starts_with("a:first_kill="));
        let lost_opening = items.iter().any(|item| item == "a:lost_opening");
        if won_opening || lost_opening {
            self.opening_duels += 1;
            if won_opening {
                self.opening_won += 1;
            }
        }
    }

    fn site_count(&self, site: char) -> usize {
        self.site_counts.get(&site).copied().unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy)]
struct RateComparison {
    pct: f64,
    league_pct: Option<f64>,
    z: Option<f64>,
    forecast_pct: Option<f64>,
    forecast_z: Option<f64>,
    forecast_horizon: Option<usize>,
}

#[derive(Debug)]
struct MapTendency {
    map: String,
    rounds: usize,
    site_split: Vec<(char, RateComparison)>,
    median_plant_time: Option<f32>,
    league_median_plant_time: Option<f32>,
    fast_exec: RateComparison,
    first_util_fast: RateComparison,
    opening_won: Option<RateComparison>,
}

fn map_tendencies(
    rounds: &[Round],
    league: Option<&[LeagueRound]>,
    report_team: &str,
    shrinkage: Option<&ShrinkageConfig>,
) -> Vec<MapTendency> {
    let mut local: HashMap<String, TendencyStats> = HashMap::new();
    for round in rounds
        .iter()
        .filter(|round| matches!(&round.side, Side::Attack) && !round.pistol)
    {
        let stats = local.entry(map_key(&round.map)).or_default();
        stats.record_items(&round_to_items(round));
        if let Some((site, time)) = first_plant(round) {
            *stats.site_counts.entry(site).or_default() += 1;
            stats.planted_rounds += 1;
            stats.plant_times.push(time);
        }
    }

    let mut league_maps: HashMap<String, TendencyStats> = HashMap::new();
    if let Some(league) = league {
        for round in league
            .iter()
            .filter(|round| !round.team.eq_ignore_ascii_case(report_team))
        {
            let Some(map) = item_value(&round.items, "c:map=") else {
                continue;
            };
            if !round.items.iter().any(|item| item == "c:side=atk")
                || round.items.iter().any(|item| item == "c:pistol")
            {
                continue;
            }
            let stats = league_maps.entry(map_key(map)).or_default();
            stats.record_items(&round.items);
            if let Some(site) = item_value(&round.items, "a:plant=")
                && site != "none"
                && let Some(site) = site.chars().next()
            {
                *stats.site_counts.entry(site).or_default() += 1;
                stats.planted_rounds += 1;
            }
            if let Some(time) = round.plant_time.filter(|time| time.is_finite()) {
                stats.plant_times.push(time);
            }
        }
    }

    let mut tendencies: Vec<_> = local
        .into_iter()
        .filter(|(_, stats)| stats.rounds >= 10)
        .map(|(map, mut stats)| {
            let league_stats = league_maps.get(&map);
            let sites: BTreeSet<char> = stats
                .site_counts
                .keys()
                .chain(
                    league_stats
                        .into_iter()
                        .flat_map(|stats| stats.site_counts.keys()),
                )
                .copied()
                .collect();
            let site_split = if stats.planted_rounds == 0 {
                Vec::new()
            } else {
                sites
                    .into_iter()
                    .map(|site| {
                        (
                            site,
                            rate_comparison(
                                stats.site_count(site),
                                stats.planted_rounds,
                                league_stats.map_or(0, |stats| stats.site_count(site)),
                                league_stats.map_or(0, |stats| stats.planted_rounds),
                                shrinkage.map(|config| config.site),
                                shrinkage.map(|config| config.horizon),
                            ),
                        )
                    })
                    .collect()
            };
            let median_plant_time = median_time(&mut stats.plant_times);
            let league_median_plant_time =
                league_stats.and_then(|stats| median_time(&mut stats.plant_times.clone()));
            MapTendency {
                map: capitalize_map(&map),
                rounds: stats.rounds,
                site_split,
                median_plant_time,
                league_median_plant_time,
                fast_exec: rate_comparison(
                    stats.fast_exec_rounds,
                    stats.rounds,
                    league_stats.map_or(0, |stats| stats.fast_exec_rounds),
                    league_stats.map_or(0, |stats| stats.rounds),
                    shrinkage.map(|config| config.fast_exec),
                    shrinkage.map(|config| config.horizon),
                ),
                first_util_fast: rate_comparison(
                    stats.first_util_fast_rounds,
                    stats.rounds,
                    league_stats.map_or(0, |stats| stats.first_util_fast_rounds),
                    league_stats.map_or(0, |stats| stats.rounds),
                    shrinkage.map(|config| config.first_util_fast),
                    shrinkage.map(|config| config.horizon),
                ),
                opening_won: (stats.opening_duels > 0).then(|| {
                    rate_comparison(
                        stats.opening_won,
                        stats.opening_duels,
                        league_stats.map_or(0, |stats| stats.opening_won),
                        league_stats.map_or(0, |stats| stats.opening_duels),
                        None,
                        None,
                    )
                }),
            }
        })
        .collect();
    tendencies.sort_by(|left, right| {
        right
            .rounds
            .cmp(&left.rounds)
            .then_with(|| left.map.cmp(&right.map))
    });
    tendencies
}

fn first_plant(round: &Round) -> Option<(char, f32)> {
    round
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Plant { t, site, team, .. }
                if !team.is_empty()
                    && (team.eq_ignore_ascii_case(&round.team_id)
                        || team.eq_ignore_ascii_case(&round.team))
                    && t.is_finite() =>
            {
                Some((*site, *t))
            }
            _ => None,
        })
        .min_by(|left, right| left.1.total_cmp(&right.1))
}

#[derive(Debug)]
struct NewPlayRow {
    map: String,
    site: char,
    fast_exec: bool,
    timing_buckets: Vec<String>,
    rounds: Vec<u8>,
    league_prevalence: Option<f64>,
    comeback_rate: Option<f64>,
}

#[derive(Default)]
struct NewPlayGroup {
    timing_buckets: BTreeSet<String>,
    rounds: Vec<u8>,
    comeback_weighted: f64,
    comeback_weight: usize,
}

struct LeaguePlayPrevalence {
    totals: HashMap<String, usize>,
    by_site_exec: HashMap<(String, char, bool), f64>,
    by_key: HashMap<(String, String), f64>,
}

struct DatedGame<'a> {
    id: String,
    date: NaiveDate,
    rounds: Vec<&'a Round>,
}

fn new_play_rows(
    rounds: &[Round],
    league: Option<&[LeagueRound]>,
    team: &str,
    zero_day: Option<&ZeroDayReport>,
) -> Vec<NewPlayRow> {
    let target_team = strip_seed_suffix(team.trim());
    let mut grouped: BTreeMap<(String, String), Vec<&Round>> = BTreeMap::new();
    for round in rounds.iter().filter(|round| {
        strip_seed_suffix(round.team.trim()).eq_ignore_ascii_case(&target_team)
            && matches!(&round.side, Side::Attack)
            && !round.pistol
            && round_date(round).is_some()
    }) {
        grouped
            .entry((map_key(&round.map), round.match_id.clone()))
            .or_default()
            .push(round);
    }

    let mut games_by_map: BTreeMap<String, Vec<DatedGame<'_>>> = BTreeMap::new();
    for ((map, id), game_rounds) in grouped {
        let Some(date) = game_rounds
            .iter()
            .filter_map(|round| round_date(round))
            .min()
        else {
            continue;
        };
        games_by_map.entry(map).or_default().push(DatedGame {
            id,
            date,
            rounds: game_rounds,
        });
    }

    let league_rates = league_play_prevalence(league.unwrap_or_default(), team);
    let mut new_plays = Vec::new();
    for (map, games) in games_by_map {
        let Some(recent) = games.iter().max_by(|left, right| {
            left.date
                .cmp(&right.date)
                .then_with(|| left.id.cmp(&right.id))
        }) else {
            continue;
        };
        let earlier_games: Vec<_> = games
            .iter()
            .filter(|game| game.date < recent.date)
            .collect();
        if earlier_games.len() < 3 {
            continue;
        }
        let mut earlier_keys = HashSet::new();
        let mut prior_planted_rounds = 0;
        for earlier in earlier_games {
            for round in &earlier.rounds {
                if let Some(key) = crate::zeroday::play_key(round) {
                    earlier_keys.insert(key);
                    prior_planted_rounds += 1;
                }
            }
        }
        if prior_planted_rounds < 20 {
            continue;
        }

        let mut recent_plays: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for round in &recent.rounds {
            if let Some(key) = crate::zeroday::play_key(round) {
                recent_plays.entry(key).or_default().push(round.number);
            }
        }
        let mut merged_plays: BTreeMap<(char, bool), NewPlayGroup> = BTreeMap::new();
        for (key, mut play_rounds) in recent_plays {
            if earlier_keys.contains(&key) {
                continue;
            }
            let Some((site, timing, fast_exec)) = play_key_parts(&key) else {
                continue;
            };
            let Some(timing_label) = plant_timing_label(timing) else {
                continue;
            };
            play_rounds.sort_unstable();
            play_rounds.dedup();
            let key_prevalence = league_rates.totals.get(&map).map(|_| {
                league_rates
                    .by_key
                    .get(&(map.clone(), key.clone()))
                    .copied()
                    .unwrap_or(0.0)
            });
            let key_comeback_rate = key_prevalence.and_then(|prevalence| {
                let bucket = crate::zeroday::league_prevalence_bucket(prevalence);
                zero_day
                    .into_iter()
                    .flat_map(|report| report.new_plays_by_league_prevalence.iter())
                    .find(|row| row.bucket == bucket)
                    .and_then(|row| row.reuse_rate)
            });
            let group = merged_plays.entry((site, fast_exec)).or_default();
            group.timing_buckets.insert(timing_label.to_owned());
            if let Some(rate) = key_comeback_rate {
                group.comeback_weighted += rate * play_rounds.len() as f64;
                group.comeback_weight += play_rounds.len();
            }
            group.rounds.extend(play_rounds);
        }
        for ((site, fast_exec), mut group) in merged_plays {
            group.rounds.sort_unstable();
            group.rounds.dedup();
            let league_prevalence = league_rates.totals.get(&map).map(|_| {
                league_rates
                    .by_site_exec
                    .get(&(map.clone(), site, fast_exec))
                    .copied()
                    .unwrap_or(0.0)
            });
            let comeback_rate = (group.comeback_weight > 0)
                .then(|| group.comeback_weighted / group.comeback_weight as f64);
            new_plays.push(NewPlayRow {
                map: map.clone(),
                site,
                fast_exec,
                timing_buckets: group.timing_buckets.into_iter().collect(),
                rounds: group.rounds,
                league_prevalence,
                comeback_rate,
            });
        }
    }
    new_plays.sort_by(|left, right| {
        right
            .comeback_rate
            .unwrap_or(-1.0)
            .total_cmp(&left.comeback_rate.unwrap_or(-1.0))
            .then_with(|| right.rounds.len().cmp(&left.rounds.len()))
            .then_with(|| left.map.cmp(&right.map))
            .then_with(|| left.site.cmp(&right.site))
            .then_with(|| left.fast_exec.cmp(&right.fast_exec))
    });
    new_plays.truncate(5);
    new_plays
}

fn play_key_parts(key: &str) -> Option<(char, &str, bool)> {
    let mut parts = key.split('|');
    let site = parts.next()?.chars().next()?;
    let timing = parts.next()?;
    let fast_exec = match parts.next()? {
        "fast" => true,
        "std" => false,
        _ => return None,
    };
    parts.next().is_none().then_some((site, timing, fast_exec))
}

fn plant_timing_label(timing: &str) -> Option<&'static str> {
    match timing {
        "<40s" => Some("before 0:40"),
        "40-70s" => Some("0:40–1:10"),
        ">70s" => Some("after 1:10"),
        _ => None,
    }
}

fn league_play_prevalence(league: &[LeagueRound], report_team: &str) -> LeaguePlayPrevalence {
    let target_team = strip_seed_suffix(report_team.trim());
    let mut map_totals: HashMap<String, usize> = HashMap::new();
    let mut site_exec_counts: HashMap<(String, char, bool), usize> = HashMap::new();
    let mut key_counts: HashMap<(String, String), usize> = HashMap::new();
    for round in league.iter().filter(|round| {
        !strip_seed_suffix(round.team.trim()).eq_ignore_ascii_case(&target_team)
            && round.items.iter().any(|item| item == "c:side=atk")
            && !round.items.iter().any(|item| item == "c:pistol")
    }) {
        let Some(map) = item_value(&round.items, "c:map=") else {
            continue;
        };
        let map = map_key(map);
        *map_totals.entry(map.clone()).or_default() += 1;
        let Some(site_name) = item_value(&round.items, "a:plant=").filter(|site| *site != "none")
        else {
            continue;
        };
        let Some(site) = site_name.chars().next() else {
            continue;
        };
        let fast_exec = round.items.iter().any(|item| item == "a:exec_agents=4+");
        *site_exec_counts
            .entry((map.clone(), site, fast_exec))
            .or_default() += 1;
        if let Some(time) = league_plant_time(round)
            && let Some(key) = crate::zeroday::play_key_from_parts(site, time, fast_exec)
        {
            *key_counts.entry((map, key)).or_default() += 1;
        }
    }

    let by_site_exec = site_exec_counts
        .into_iter()
        .filter_map(|(key, count)| {
            map_totals
                .get(&key.0)
                .map(|total| (key, count as f64 / *total as f64))
        })
        .collect();
    let by_key = key_counts
        .into_iter()
        .filter_map(|(key, count)| {
            map_totals
                .get(&key.0)
                .map(|total| (key, count as f64 / *total as f64))
        })
        .collect();
    LeaguePlayPrevalence {
        totals: map_totals,
        by_site_exec,
        by_key,
    }
}

fn league_plant_time(round: &LeagueRound) -> Option<f32> {
    round
        .plant_time
        .filter(|time| time.is_finite())
        .or_else(|| {
            round.items.iter().find_map(|item| match item.as_str() {
                "a:plant<40s" => Some(20.0),
                "a:plant40-70s" => Some(55.0),
                "a:plant>70s" => Some(80.0),
                _ => None,
            })
        })
}

fn round_date(round: &Round) -> Option<NaiveDate> {
    round
        .date
        .get(..10)
        .and_then(|date| NaiveDate::parse_from_str(date, "%Y-%m-%d").ok())
}

fn item_value<'a>(items: &'a [String], prefix: &str) -> Option<&'a str> {
    items.iter().find_map(|item| item.strip_prefix(prefix))
}

fn percentage(count: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        count as f64 * 100.0 / total as f64
    }
}

fn rate_comparison(
    count: usize,
    total: usize,
    league_count: usize,
    league_total: usize,
    shrinkage_k: Option<usize>,
    shrinkage_horizon: Option<usize>,
) -> RateComparison {
    let forecast_rate = if total > 0 && league_total > 0 {
        shrinkage_k.map(|k| {
            let team_rate = count as f64 / total as f64;
            let league_rate = league_count as f64 / league_total as f64;
            (total as f64 * team_rate + k as f64 * league_rate) / (total as f64 + k as f64)
        })
    } else {
        None
    };
    RateComparison {
        pct: percentage(count, total),
        league_pct: (league_total > 0).then(|| percentage(league_count, league_total)),
        z: two_proportion_z_test(count, total, league_count, league_total),
        forecast_pct: forecast_rate.map(|rate| rate * 100.0),
        forecast_z: forecast_rate.and_then(|rate| {
            let league_rate = league_count as f64 / league_total as f64;
            two_proportion_rate_z_test(rate, total, league_rate, league_total)
        }),
        forecast_horizon: forecast_rate.and(shrinkage_horizon),
    }
}

pub(crate) fn two_proportion_z_test(
    team_successes: usize,
    team_total: usize,
    league_successes: usize,
    league_total: usize,
) -> Option<f64> {
    if team_total == 0 || league_total == 0 {
        return None;
    }
    let team_rate = team_successes as f64 / team_total as f64;
    let league_rate = league_successes as f64 / league_total as f64;
    two_proportion_rate_z_test(team_rate, team_total, league_rate, league_total)
}

fn two_proportion_rate_z_test(
    team_rate: f64,
    team_total: usize,
    league_rate: f64,
    league_total: usize,
) -> Option<f64> {
    if team_total == 0 || league_total == 0 {
        return None;
    }
    let pooled_rate = (team_rate * team_total as f64 + league_rate * league_total as f64)
        / (team_total + league_total) as f64;
    let variance =
        pooled_rate * (1.0 - pooled_rate) * (1.0 / team_total as f64 + 1.0 / league_total as f64);
    if variance == 0.0 {
        return Some(if team_rate == league_rate {
            0.0
        } else if team_rate > league_rate {
            f64::INFINITY
        } else {
            f64::NEG_INFINITY
        });
    }
    Some((team_rate - league_rate) / variance.sqrt())
}

fn site_split_label(tendency: &MapTendency) -> Markup {
    if tendency.site_split.is_empty() {
        return html! { "—" };
    }
    html! {
        @for (index, (site, comparison)) in tendency.site_split.iter().enumerate() {
            @if index > 0 { " · " }
            (site) " " (percentage_label(comparison))
        }
    }
}

fn percentage_label(comparison: &RateComparison) -> Markup {
    let pct = comparison.pct;
    let Some(league_pct) = comparison.league_pct else {
        return html! { (format!("{pct:.0}%")) };
    };
    if let Some(forecast_pct) = comparison.forecast_pct {
        let next = forecast_horizon_label(comparison.forecast_horizon.unwrap_or(1));
        let label = format!("{pct:.0}% → {next} ~{forecast_pct:.0}% (league {league_pct:.0}%)");
        return if comparison.forecast_z.is_some_and(|z| z.abs() >= 1.96) {
            html! { strong class="sig" { (label) } }
        } else {
            html! { span class="muted" { (label) } }
        };
    }
    let difference = pct - league_pct;
    if comparison.z.is_some_and(|z| z.abs() >= 1.96) {
        let arrow = if difference >= 0.0 { "▲" } else { "▼" };
        html! {
            (format!("{pct:.0}% (league {league_pct:.0}%, "))
            strong class="sig" { (format!("{arrow}{:.0}pp", difference.abs())) }
            ")"
        }
    } else {
        html! {
            span class="muted" { (format!("{pct:.0}% ≈ league {league_pct:.0}%")) }
        }
    }
}

fn median_time(times: &mut [f32]) -> Option<f32> {
    times.sort_by(f32::total_cmp);
    match times.len() {
        0 => None,
        len if len % 2 == 1 => Some(times[len / 2]),
        len => Some((times[len / 2 - 1] + times[len / 2]) / 2.0),
    }
}

#[derive(Debug)]
struct Takeaway {
    label: &'static str,
    text: String,
    fallback: bool,
}

#[derive(Debug, Clone)]
struct TakeawayCandidate {
    priority: u8,
    gap: f64,
    z: Option<f64>,
    text: String,
}

#[derive(Clone, Copy)]
enum TakeawayKind {
    FastExec,
    Opening,
    FirstUtil,
    Site(char),
}

fn map_takeaways(tendencies: &[MapTendency], use_shrunk_forecasts: bool) -> Vec<Takeaway> {
    let mut candidates = Vec::new();
    for tendency in tendencies.iter().filter(|tendency| tendency.rounds >= 20) {
        for (site, comparison) in &tendency.site_split {
            if let Some(candidate) = make_takeaway_candidate(
                tendency,
                comparison,
                use_shrunk_forecasts,
                TakeawayKind::Site(*site),
            ) {
                candidates.push(candidate);
            }
        }
        if let Some(candidate) = make_takeaway_candidate(
            tendency,
            &tendency.fast_exec,
            use_shrunk_forecasts,
            TakeawayKind::FastExec,
        ) {
            candidates.push(candidate);
        }
        if let Some(candidate) = make_takeaway_candidate(
            tendency,
            &tendency.first_util_fast,
            use_shrunk_forecasts,
            TakeawayKind::FirstUtil,
        ) {
            candidates.push(candidate);
        }
        if let Some(opening) = &tendency.opening_won
            && let Some(candidate) =
                make_takeaway_candidate(tendency, opening, false, TakeawayKind::Opening)
        {
            candidates.push(candidate);
        }
    }

    let mut qualifying: Vec<_> = candidates
        .iter()
        .filter(|candidate| takeaway_strength(candidate.z).is_some())
        .cloned()
        .collect();
    qualifying.sort_by(|left, right| {
        takeaway_strength_rank(left.z)
            .cmp(&takeaway_strength_rank(right.z))
            .then_with(|| left.priority.cmp(&right.priority))
            .then_with(|| right.gap.abs().total_cmp(&left.gap.abs()))
            .then_with(|| left.text.cmp(&right.text))
    });
    if !qualifying.is_empty() {
        return qualifying
            .into_iter()
            .take(3)
            .map(|candidate| Takeaway {
                label: takeaway_strength(candidate.z).unwrap_or("moderate"),
                text: candidate.text,
                fallback: false,
            })
            .collect();
    }

    candidates.sort_by(|left, right| {
        right
            .gap
            .abs()
            .total_cmp(&left.gap.abs())
            .then_with(|| left.priority.cmp(&right.priority))
            .then_with(|| left.text.cmp(&right.text))
    });
    vec![Takeaway {
        label: "watch",
        text: candidates
            .first()
            .map(|candidate| candidate.text.clone())
            .unwrap_or_default(),
        fallback: true,
    }]
}

fn make_takeaway_candidate(
    tendency: &MapTendency,
    comparison: &RateComparison,
    use_shrunk_forecasts: bool,
    kind: TakeawayKind,
) -> Option<TakeawayCandidate> {
    let use_forecast = use_shrunk_forecasts && !matches!(kind, TakeawayKind::Opening);
    let league_pct = comparison.league_pct?;
    let (pct, z, forecast, horizon) = if use_forecast {
        (
            comparison.forecast_pct?,
            comparison.forecast_z,
            comparison.forecast_pct,
            comparison.forecast_horizon,
        )
    } else {
        (comparison.pct, comparison.z, None, None)
    };
    let gap = pct - league_pct;
    let (priority, text) = match kind {
        TakeawayKind::FastExec => (
            0,
            format!(
                "{} attack: fast 4+ util exec {} (league {:.0}%).",
                tendency.map,
                takeaway_rate_label(pct, forecast, horizon, false),
                league_pct
            ),
        ),
        TakeawayKind::Opening => {
            let only = if gap < 0.0 { "only " } else { "" };
            (
                1,
                format!(
                    "{}: wins {only}{pct:.0}% of opening duels (league {league_pct:.0}%).",
                    tendency.map
                ),
            )
        }
        TakeawayKind::FirstUtil => (
            2,
            format!(
                "{} attack: first utility before 5s {} (league {:.0}%).",
                tendency.map,
                takeaway_rate_label(pct, forecast, horizon, false),
                league_pct
            ),
        ),
        TakeawayKind::Site(site) => {
            let rate = takeaway_rate_label(pct, forecast, horizon, true);
            let wording = if gap > 0.0 {
                format!(
                    "{} attack: hits {site} {rate} (league {league_pct:.0}%) — stack {site}.",
                    tendency.map
                )
            } else {
                format!(
                    "{} attack: hits {site} only {rate} (league {league_pct:.0}%).",
                    tendency.map
                )
            };
            (3, wording)
        }
    };
    Some(TakeawayCandidate {
        priority,
        gap,
        z,
        text,
    })
}

fn takeaway_strength(z: Option<f64>) -> Option<&'static str> {
    let magnitude = z?.abs();
    if magnitude >= 1.96 {
        Some("strong")
    } else if magnitude >= 1.64 {
        Some("moderate")
    } else {
        None
    }
}

fn takeaway_strength_rank(z: Option<f64>) -> u8 {
    if z.is_some_and(|value| value.abs() >= 1.96) {
        0
    } else {
        1
    }
}

fn takeaway_rate_label(
    pct: f64,
    forecast: Option<f64>,
    horizon: Option<usize>,
    is_site: bool,
) -> String {
    forecast.map_or_else(
        || {
            if is_site {
                format!("{pct:.0}% of the time")
            } else {
                format!("{pct:.0}% of rounds")
            }
        },
        |forecast| {
            format!(
                "~{forecast:.0}% {}",
                forecast_horizon_label(horizon.unwrap_or(1))
            )
        },
    )
}

fn forecast_horizon_label(horizon: usize) -> String {
    if horizon == 1 {
        "next".to_owned()
    } else {
        format!("next {horizon} games")
    }
}

fn format_count(count: usize) -> String {
    let digits = count.to_string();
    let mut formatted = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            formatted.push(',');
        }
        formatted.push(digit);
    }
    formatted
}

fn usual_summaries(rounds: &[Round]) -> HashMap<String, String> {
    let mut maps: HashMap<String, TendencyStats> = HashMap::new();
    for round in rounds
        .iter()
        .filter(|round| matches!(&round.side, Side::Attack) && !round.pistol)
    {
        if let Some((site, time)) = first_plant(round) {
            let stats = maps.entry(map_key(&round.map)).or_default();
            *stats.site_counts.entry(site).or_default() += 1;
            stats.planted_rounds += 1;
            stats.plant_times.push(time);
        }
    }
    maps.into_iter()
        .map(|(map, mut stats)| {
            let common_site = stats.site_counts.iter().max_by(
                |(left_site, left_count), (right_site, right_count)| {
                    left_count
                        .cmp(right_count)
                        .then_with(|| right_site.cmp(left_site))
                },
            );
            let summary = match (common_site, median_time(&mut stats.plant_times)) {
                (Some((site, count)), Some(time)) => format!(
                    "Usually {site} {:.0}%, plant ~{time:.0}s",
                    percentage(*count, stats.planted_rounds)
                ),
                (Some((site, count)), None) => format!(
                    "Usually {site} {:.0}%",
                    percentage(*count, stats.planted_rounds)
                ),
                (None, Some(time)) => format!("Usually plant ~{time:.0}s"),
                (None, None) => "—".to_owned(),
            };
            (map, summary)
        })
        .collect()
}

fn date_range(rounds: &[Round]) -> String {
    let mut dates: Vec<_> = rounds
        .iter()
        .filter_map(|round| round.date.get(..10))
        .filter(|date| !date.is_empty())
        .map(str::to_owned)
        .collect();
    dates.sort();
    match (dates.first(), dates.last()) {
        (Some(first), Some(last)) => format!("{first}..{last}"),
        _ => "Date range unavailable".to_owned(),
    }
}

fn series_count(rounds: &[Round]) -> usize {
    rounds
        .iter()
        .map(|round| {
            round
                .match_id
                .rsplit_once("-g")
                .filter(|(_, game)| {
                    !game.is_empty() && game.chars().all(|character| character.is_ascii_digit())
                })
                .map_or(round.match_id.as_str(), |(series, _)| series)
        })
        .collect::<std::collections::HashSet<_>>()
        .len()
}

fn map_key(map: &str) -> String {
    map.to_ascii_lowercase()
}

fn strip_seed_suffix(team: &str) -> String {
    let team = team.trim();
    if let Some((name, suffix)) = team.rsplit_once(" (")
        && suffix.strip_suffix(')').is_some_and(|number| {
            !number.is_empty() && number.chars().all(|character| character.is_ascii_digit())
        })
    {
        return name.to_owned();
    }
    team.to_owned()
}

fn capitalize_map(map: &str) -> String {
    let normalized = map.to_ascii_lowercase();
    let mut characters = normalized.chars();
    characters.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + characters.as_str()
    })
}

fn multiplier_label(multiplier: f64) -> String {
    if multiplier.is_infinite() {
        "∞".to_owned()
    } else {
        format!("{multiplier:.1}")
    }
}

fn signature_summary(signature: &Signature) -> String {
    let mut conditions: Vec<&String> = signature.conditions.iter().collect();
    conditions.sort_by_key(|condition| condition_order(condition));
    let conditions = conditions
        .into_iter()
        .map(|condition| condition_label(condition))
        .collect::<Vec<_>>()
        .join(" · ");
    let mut ranked_actions: Vec<_> = signature.actions.iter().collect();
    ranked_actions.sort_by(|left, right| compare_rules(left, right));
    let actions = ranked_actions
        .iter()
        .take(2)
        .map(|rule| action_label(&rule.action))
        .collect::<Vec<_>>()
        .join(", ");
    let (support, total) = ranked_actions.first().map_or((0, 0), |rule| {
        let total = if rule.confidence.is_finite() && rule.confidence > 0.0 {
            (rule.support as f64 / rule.confidence).round() as usize
        } else {
            rule.support
        };
        (rule.support, total)
    });

    format!("{conditions} → {actions} — {support}/{total} rounds")
}

fn condition_label(condition: &str) -> String {
    match condition {
        "c:eco" => "eco rounds".to_owned(),
        "c:half" => "half-buy".to_owned(),
        "c:full" => "full-buy".to_owned(),
        "c:side=atk" => "attack".to_owned(),
        "c:side=def" => "defense".to_owned(),
        "c:down2+" => "when down 2+".to_owned(),
        "c:up2+" => "when up 2+".to_owned(),
        "c:even" => "close score".to_owned(),
        _ if let Some(map) = condition.strip_prefix("c:map=") => capitalize_map(map),
        _ => condition
            .strip_prefix("c:")
            .unwrap_or(condition)
            .replace('_', " "),
    }
}

fn condition_order(condition: &str) -> u8 {
    if condition.starts_with("c:map=") {
        0
    } else if condition.starts_with("c:side=") {
        1
    } else if matches!(condition, "c:eco" | "c:half" | "c:full") {
        2
    } else if matches!(condition, "c:down2+" | "c:up2+" | "c:even") {
        3
    } else {
        4
    }
}

fn action_label(action: &str) -> String {
    if let Some(site) = action.strip_prefix("a:plant=") {
        return match site {
            "none" => "No plant".to_owned(),
            _ => format!("Plants {site}"),
        };
    }
    match action {
        "a:plant<40s" => "Plants before 0:40".to_owned(),
        "a:plant40-70s" => "Plants 0:40–1:10".to_owned(),
        "a:plant>70s" => "Plants after 1:10".to_owned(),
        "a:first_util_t<5s" => "First team ability before 0:05".to_owned(),
        "a:no_util_30s" => "No team ability before 0:30".to_owned(),
        "a:won" => "Round won".to_owned(),
        "a:lost" => "Round lost".to_owned(),
        _ => {
            if let Some(player) = action.strip_prefix("a:first_kill=") {
                format!("First kill: {player}")
            } else if let Some(count) = action.strip_prefix("a:exec_agents=") {
                format!("{} agents use util early", agent_count_label(count))
            } else if let Some(agent) = action.strip_prefix("a:early_util=") {
                format!("Early util: {agent}")
            } else {
                action
                    .strip_prefix("a:")
                    .unwrap_or(action)
                    .replace('_', " ")
            }
        }
    }
}

fn agent_count_label(count: &str) -> &str {
    match count {
        "4+" => "4+",
        "2-3" => "2–3",
        "0-1" => "0–1",
        _ => count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mining::Rule;
    use crate::zeroday::NewPlayBucketMetrics;

    #[test]
    fn action_labels_are_human_readable() {
        assert_eq!(action_label("a:plant=B"), "Plants B");
        assert_eq!(action_label("a:plant<40s"), "Plants before 0:40");
        assert_eq!(action_label("a:first_kill=Jett1"), "First kill: Jett1");
        assert_eq!(action_label("a:exec_agents=4+"), "4+ agents use util early");
        assert_eq!(
            action_label("a:first_util_t<5s"),
            "First team ability before 0:05"
        );
        assert_eq!(action_label("a:no_util_30s"), "No team ability before 0:30");
        assert_eq!(action_label("a:early_util=Raze"), "Early util: Raze");
    }

    #[test]
    fn render_escapes_values_and_includes_report_sections() {
        let signature = Signature {
            conditions: vec!["c:eco".to_owned(), "c:map=Ascent".to_owned()],
            actions: vec![Rule {
                conditions: vec!["c:eco".to_owned(), "c:map=Ascent".to_owned()],
                action: "a:plant=B".to_owned(),
                support: 8,
                confidence: 0.8,
                lift: 1.5,
                wilson_lower: 0.49,
                league_conf: Some(0.55),
                vs_league: Some(1.6),
            }],
            score: 1.0,
        };
        let flag = Flag {
            round_index: 0,
            map: "Ascent".to_owned(),
            match_id: "match-123".to_owned(),
            number: 2,
            score: 3.21,
            unusual: vec![
                "a:early_util=Raze".to_owned(),
                "a:first_kill=Jett1".to_owned(),
            ],
        };

        let page = render("<Rivals>", &[], &[signature], &[flag], None, 2.5);

        assert!(page.contains("Scouting report: &lt;Rivals&gt;"));
        assert!(page.contains("Signatures"));
        assert!(page.contains("New this match"));
        assert!(page.contains("Unusual rounds (one-offs)"));
        assert!(page.contains("Map tendencies (attack, non-pistol)"));
        assert!(
            page.find("Map tendencies").expect("tendencies section")
                < page.find("Signatures").expect("signatures section")
        );
        assert!(page.contains("Early util: Raze"));
        assert!(!page.contains("First kill: Jett1"));
        assert!(page.contains("league 55% (1.6×)"));
        assert!(page.contains("SIGNATURE #1"));
        assert!(page.contains("Ascent · eco rounds → Plants B — 8/10 rounds"));
        assert!(page.contains("How to read this: worst-case = 95% lower bound; league = same situation for every other team in the dataset; × = how many times more often than the league."));
        assert!(page.contains("match-123"));
        assert!(page.contains("github.com/kaii-k/sentinel"));
    }

    #[test]
    fn signature_summary_uses_plain_english_conditions_and_two_actions() {
        let signature = Signature {
            conditions: vec![
                "c:eco".to_owned(),
                "c:side=atk".to_owned(),
                "c:map=Ascent".to_owned(),
            ],
            actions: vec![
                Rule {
                    conditions: vec![],
                    action: "a:plant=B".to_owned(),
                    support: 16,
                    confidence: 1.0,
                    lift: 1.0,
                    wilson_lower: 0.8,
                    league_conf: None,
                    vs_league: None,
                },
                Rule {
                    conditions: vec![],
                    action: "a:plant<40s".to_owned(),
                    support: 16,
                    confidence: 1.0,
                    lift: 1.0,
                    wilson_lower: 0.8,
                    league_conf: None,
                    vs_league: None,
                },
                Rule {
                    conditions: vec![],
                    action: "a:first_kill=Jett1".to_owned(),
                    support: 10,
                    confidence: 0.625,
                    lift: 1.0,
                    wilson_lower: 0.5,
                    league_conf: None,
                    vs_league: None,
                },
            ],
            score: 1.0,
        };

        let summary = signature_summary(&signature);
        assert!(summary.starts_with("Ascent · attack · eco rounds → "));
        assert!(summary.contains("Plants B"));
        assert!(summary.contains("Plants before 0:40"));
        assert!(summary.contains("16/16 rounds"));
    }

    #[test]
    fn report_shows_only_the_first_ten_anomaly_flags() {
        let flags: Vec<_> = (0..12)
            .map(|index| Flag {
                round_index: index,
                map: "Ascent".to_owned(),
                match_id: format!("match-{index}"),
                number: index as u8,
                score: 12.0 - index as f64,
                unusual: Vec::new(),
            })
            .collect();

        let page = render("Test", &[], &[], &flags, None, 1.0);

        assert!(page.contains("match-9"));
        assert!(!page.contains("match-10"));
        assert!(!page.contains("match-11"));
    }

    #[test]
    fn map_tendencies_aggregate_eligible_rounds_and_league_rates() {
        let mut rounds: Vec<_> = (0..10)
            .map(|number| Round {
                match_id: "match".to_owned(),
                map: "Ascent".to_owned(),
                date: String::new(),
                number,
                team: "Alpha".to_owned(),
                team_id: "blue".to_owned(),
                opponent: "Bravo".to_owned(),
                side: Side::Attack,
                score_diff: 0,
                team_loadout: 3000,
                events: Vec::new(),
                won: false,
                pistol: false,
                label: None,
            })
            .collect();
        for (index, round) in rounds.iter_mut().enumerate() {
            if index < 4 {
                round.events.push(Event::Plant {
                    t: 10.0 + index as f32,
                    site: 'A',
                    team: "blue".to_owned(),
                    x: 0.0,
                    y: 0.0,
                });
                for agent in 0..4 {
                    round.events.push(Event::Ability {
                        t: 10.0,
                        player: format!("Player{agent}"),
                        agent: format!("Agent{agent}"),
                        ability: "Utility".to_owned(),
                        team: "blue".to_owned(),
                        x: 0.0,
                        y: 0.0,
                    });
                }
            } else if index == 4 {
                round.events.push(Event::Plant {
                    t: 20.0,
                    site: 'B',
                    team: "blue".to_owned(),
                    x: 0.0,
                    y: 0.0,
                });
            }
            if index < 5 {
                round.events.push(Event::Kill {
                    t: 5.0,
                    killer: if index < 3 { "Alpha" } else { "Bravo" }.to_owned(),
                    victim: "Victim".to_owned(),
                    weapon: "Vandal".to_owned(),
                    killer_team: if index < 3 { "blue" } else { "red" }.to_owned(),
                    x: 0.0,
                    y: 0.0,
                });
            }
        }
        let league: Vec<_> = (0..10)
            .map(|index| {
                let mut items = vec!["c:map=Ascent".to_owned(), "c:side=atk".to_owned()];
                items.push(if index < 5 {
                    "a:plant=A".to_owned()
                } else {
                    "a:plant=B".to_owned()
                });
                if index < 2 {
                    items.push("a:exec_agents=4+".to_owned());
                }
                if index < 4 {
                    items.push("a:first_kill=Player".to_owned());
                } else if index == 4 {
                    items.push("a:lost_opening".to_owned());
                }
                LeagueRound {
                    team: "League Team".to_owned(),
                    items,
                    plant_time: Some(52.1),
                }
            })
            .collect();

        let tendencies = map_tendencies(&rounds, Some(&league), "Alpha", None);

        assert_eq!(tendencies.len(), 1);
        let tendency = &tendencies[0];
        assert_eq!(tendency.rounds, 10);
        assert_eq!(tendency.site_split[0].0, 'A');
        assert_eq!(tendency.site_split[0].1.pct, 80.0);
        assert_eq!(tendency.site_split[0].1.league_pct, Some(50.0));
        assert_eq!(tendency.site_split[1].0, 'B');
        assert_eq!(tendency.site_split[1].1.pct, 20.0);
        assert_eq!(tendency.site_split[1].1.league_pct, Some(50.0));
        assert_eq!(tendency.median_plant_time, Some(12.0));
        assert_eq!(tendency.league_median_plant_time, Some(52.1));
        assert_eq!(tendency.fast_exec.pct, 40.0);
        assert_eq!(tendency.fast_exec.league_pct, Some(20.0));
        assert_eq!(
            tendency.opening_won.as_ref().map(|rate| rate.pct),
            Some(60.0)
        );
        assert_eq!(
            tendency
                .opening_won
                .as_ref()
                .and_then(|rate| rate.league_pct),
            Some(80.0)
        );
    }

    #[test]
    fn report_shows_shrunk_next_match_site_forecast() {
        let rounds: Vec<_> = (0..10)
            .map(|index| Round {
                match_id: "alpha-match".to_owned(),
                map: "Ascent".to_owned(),
                date: String::new(),
                number: index,
                team: "Alpha".to_owned(),
                team_id: "alpha".to_owned(),
                opponent: "Bravo".to_owned(),
                side: Side::Attack,
                score_diff: 0,
                team_loadout: 3000,
                events: vec![Event::Plant {
                    t: 30.0,
                    site: if index < 8 { 'A' } else { 'B' },
                    team: "alpha".to_owned(),
                    x: 0.0,
                    y: 0.0,
                }],
                won: false,
                pistol: false,
                label: None,
            })
            .collect();
        let league: Vec<_> = (0..10)
            .map(|index| LeagueRound {
                team: "Bravo".to_owned(),
                items: vec![
                    "c:map=Ascent".to_owned(),
                    "c:side=atk".to_owned(),
                    if index < 4 {
                        "a:plant=A".to_owned()
                    } else {
                        "a:plant=B".to_owned()
                    },
                ],
                plant_time: Some(50.0),
            })
            .collect();
        let shrinkage = ShrinkageConfig {
            site: 10,
            fast_exec: 10,
            first_util_fast: 10,
            horizon: 1,
            held_out_games: 1_375,
        };

        let page = render_with_shrinkage(
            "Alpha",
            &rounds,
            &[],
            &[],
            Some(&league),
            1.0,
            Some(&shrinkage),
        );

        assert!(page.contains("80% → next ~60% (league 40%)"));
        assert!(page.contains("Forecasts calibrated on 1,375 held-out games."));
    }

    #[test]
    fn new_play_rows_require_history_and_merge_site_exec_timing_buckets() {
        let make_round =
            |match_id: &str, date: &str, number: u8, site: char, plant_time: f32| Round {
                match_id: match_id.to_owned(),
                map: "Ascent".to_owned(),
                date: date.to_owned(),
                number,
                team: "Alpha (2)".to_owned(),
                team_id: "alpha".to_owned(),
                opponent: "Bravo".to_owned(),
                side: Side::Attack,
                score_diff: 0,
                team_loadout: 5000,
                events: vec![Event::Plant {
                    t: plant_time,
                    site,
                    team: "alpha".to_owned(),
                    x: 0.0,
                    y: 0.0,
                }],
                won: true,
                pistol: false,
                label: None,
            };
        let mut rounds = Vec::new();
        for game in 0..3 {
            let match_id = format!("prior-{game}");
            let date = format!("2024-01-0{}", game + 1);
            for number in 1..=7 {
                rounds.push(make_round(&match_id, &date, number, 'A', 30.0));
            }
        }
        let mut fast_round = make_round("latest", "2024-01-04", 23, 'B', 30.0);
        for agent in 0..4 {
            fast_round.events.push(Event::Ability {
                t: 5.0 + agent as f32,
                player: format!("Player{agent}"),
                agent: format!("Agent{agent}"),
                ability: "Utility".to_owned(),
                team: "alpha".to_owned(),
                x: 0.0,
                y: 0.0,
            });
        }
        rounds.extend([
            make_round("latest", "2024-01-04", 19, 'B', 50.0),
            make_round("latest", "2024-01-04", 20, 'B', 80.0),
            make_round("latest", "2024-01-04", 22, 'B', 90.0),
            fast_round,
        ]);
        let mut league: Vec<_> = (0..20)
            .map(|index| {
                let (site, plant_time) = match index {
                    0 => ('B', 50.0),
                    1 => ('B', 30.0),
                    2 => ('B', 80.0),
                    _ => ('A', 30.0),
                };
                let mut items = vec![
                    "c:map=Ascent".to_owned(),
                    "c:side=atk".to_owned(),
                    format!("a:plant={site}"),
                ];
                if index == 1 {
                    items.push("a:exec_agents=4+".to_owned());
                }
                LeagueRound {
                    team: "Other".to_owned(),
                    items,
                    plant_time: Some(plant_time),
                }
            })
            .collect();
        league.extend((0..20).map(|_| LeagueRound {
            team: "Other".to_owned(),
            items: vec!["c:map=Ascent".to_owned(), "c:side=atk".to_owned()],
            plant_time: None,
        }));
        let mut zero_day = ZeroDayReport::default();
        zero_day
            .new_plays_by_league_prevalence
            .push(NewPlayBucketMetrics {
                bucket: "2-5%".to_owned(),
                count: 5,
                reuse_rate: Some(0.64),
                mean_p_after: Some(0.2),
            });

        let new_plays = new_play_rows(&rounds, Some(&league), "Alpha", Some(&zero_day));

        assert_eq!(new_plays.len(), 2);
        assert_eq!(new_plays[0].site, 'B');
        assert!(!new_plays[0].fast_exec);
        assert_eq!(new_plays[0].timing_buckets, vec!["0:40–1:10", "after 1:10"]);
        assert_eq!(new_plays[0].rounds, vec![19, 20, 22]);
        assert_eq!(new_plays[0].league_prevalence, Some(0.05));
        assert_eq!(new_plays[0].comeback_rate, Some(0.64));
        assert!(new_plays[1].fast_exec);
        assert_eq!(new_plays[1].rounds, vec![23]);

        let page = render_with_zero_day(
            "Alpha",
            &rounds,
            &[],
            &[],
            Some(&league),
            1.0,
            None,
            Some(&zero_day),
        );
        assert!(page.contains(
            "Ascent · B · standard exec (0:40–1:10, after 1:10) — new · league 5% · comes back ~64% · R19, R20, R22"
        ));
    }

    #[test]
    fn new_play_rows_skip_maps_below_either_history_threshold() {
        let make_round = |match_id: &str, date: &str, number| Round {
            match_id: match_id.to_owned(),
            map: "Ascent".to_owned(),
            date: date.to_owned(),
            number,
            team: "Alpha".to_owned(),
            team_id: "alpha".to_owned(),
            opponent: "Bravo".to_owned(),
            side: Side::Attack,
            score_diff: 0,
            team_loadout: 5000,
            events: vec![Event::Plant {
                t: 30.0,
                site: 'A',
                team: "alpha".to_owned(),
                x: 0.0,
                y: 0.0,
            }],
            won: true,
            pistol: false,
            label: None,
        };

        let rounds: Vec<_> = (0..3)
            .flat_map(|game| {
                let match_id = format!("prior-{game}");
                let date = format!("2024-01-0{}", game + 1);
                let count: u8 = if game < 2 { 10 } else { 0 };
                (1..=count).map(move |number| make_round(&match_id, &date, number))
            })
            .collect();
        let mut rounds = rounds;
        rounds.push(make_round("latest", "2024-01-04", 30));
        assert!(new_play_rows(&rounds, None, "Alpha", None).is_empty());

        let mut nineteen_plants: Vec<_> = (0..3)
            .flat_map(|game| {
                let match_id = format!("prior-{game}");
                let date = format!("2024-01-0{}", game + 1);
                let count: u8 = if game == 0 { 7 } else { 6 };
                (1..=count).map(move |number| make_round(&match_id, &date, number))
            })
            .collect();
        nineteen_plants.push(make_round("latest", "2024-01-04", 30));
        assert!(new_play_rows(&nineteen_plants, None, "Alpha", None).is_empty());
    }

    #[test]
    fn held_out_game_count_uses_thousands_separators() {
        assert_eq!(format_count(7), "7");
        assert_eq!(format_count(12), "12");
        assert_eq!(format_count(123), "123");
        assert_eq!(format_count(1_234), "1,234");
        assert_eq!(format_count(12_345), "12,345");
    }

    #[test]
    fn forecast_takeaways_require_significance_after_shrinking() {
        let tendency = MapTendency {
            map: "Ascent".to_owned(),
            rounds: 30,
            site_split: vec![(
                'A',
                RateComparison {
                    pct: 80.0,
                    league_pct: Some(40.0),
                    z: Some(2.5),
                    forecast_pct: Some(55.0),
                    forecast_z: Some(0.7),
                    forecast_horizon: Some(1),
                },
            )],
            median_plant_time: None,
            league_median_plant_time: None,
            fast_exec: RateComparison {
                pct: 0.0,
                league_pct: None,
                z: None,
                forecast_pct: None,
                forecast_z: None,
                forecast_horizon: None,
            },
            first_util_fast: RateComparison {
                pct: 0.0,
                league_pct: None,
                z: None,
                forecast_pct: None,
                forecast_z: None,
                forecast_horizon: None,
            },
            opening_won: None,
        };

        let takeaways = map_takeaways(&[tendency], true);
        assert_eq!(takeaways.len(), 1);
        assert!(takeaways[0].fallback);
        assert_eq!(takeaways[0].label, "watch");
        assert!(takeaways[0].text.contains("~55%"));
    }

    #[test]
    fn two_proportion_z_test_detects_large_differences() {
        let significant = two_proportion_z_test(90, 100, 50, 100).expect("non-empty samples");
        let insignificant = two_proportion_z_test(55, 100, 50, 100).expect("non-empty samples");

        assert!(significant.abs() >= 1.96);
        assert!(insignificant.abs() < 1.96);
        assert_eq!(two_proportion_z_test(0, 0, 2, 10), None);
    }

    #[test]
    fn takeaway_picker_prefers_adequate_samples_then_largest_differences() {
        let tendency = |map: &str, rounds, site_split, fast_exec, opening_won| MapTendency {
            map: map.to_owned(),
            rounds,
            site_split,
            median_plant_time: None,
            league_median_plant_time: None,
            fast_exec,
            first_util_fast: RateComparison {
                pct: 0.0,
                league_pct: None,
                z: None,
                forecast_pct: None,
                forecast_z: None,
                forecast_horizon: None,
            },
            opening_won,
        };
        let rate = |pct, league_pct, z| RateComparison {
            pct,
            league_pct: Some(league_pct),
            z: Some(z),
            forecast_pct: None,
            forecast_z: None,
            forecast_horizon: None,
        };
        let tendencies = vec![
            tendency("Abyss", 25, Vec::new(), rate(100.0, 30.0, 3.0), None),
            tendency(
                "Ascent",
                25,
                Vec::new(),
                RateComparison {
                    pct: 0.0,
                    league_pct: None,
                    z: None,
                    forecast_pct: None,
                    forecast_z: None,
                    forecast_horizon: None,
                },
                Some(rate(0.0, 50.0, -3.0)),
            ),
            tendency(
                "Split",
                25,
                vec![('A', rate(90.0, 47.0, 3.0))],
                RateComparison {
                    pct: 0.0,
                    league_pct: None,
                    z: None,
                    forecast_pct: None,
                    forecast_z: None,
                    forecast_horizon: None,
                },
                None,
            ),
            tendency(
                "Lotus",
                10,
                vec![('B', rate(100.0, 0.0, 4.0))],
                RateComparison {
                    pct: 0.0,
                    league_pct: None,
                    z: None,
                    forecast_pct: None,
                    forecast_z: None,
                    forecast_horizon: None,
                },
                None,
            ),
        ];

        let takeaways = map_takeaways(&tendencies, false);

        assert_eq!(takeaways.len(), 3);
        assert_eq!(takeaways[0].label, "strong");
        assert!(
            takeaways[0]
                .text
                .starts_with("Abyss attack: fast 4+ util exec 100%")
        );
        assert!(
            takeaways[1]
                .text
                .starts_with("Ascent: wins only 0% of opening duels")
        );
        assert!(
            takeaways[2]
                .text
                .starts_with("Split attack: hits A 90% of the time")
        );
        assert!(
            !takeaways
                .iter()
                .any(|takeaway| takeaway.text.starts_with("Lotus"))
        );
    }

    #[test]
    fn map_names_are_capitalized_in_map_conditions() {
        assert_eq!(capitalize_map("lotus"), "Lotus");
        assert_eq!(capitalize_map("LOTUS"), "Lotus");
        assert_eq!(condition_label("c:map=lotus"), "Lotus");
    }
}
