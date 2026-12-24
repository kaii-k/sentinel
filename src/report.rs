//! Reporting for mined rules and anomalous rounds.

use crate::anomaly::Flag;
use crate::features::round_to_items;
use crate::mining::{LeagueRound, Signature, compare_rules};
use crate::model::{Event, Round, Side};
use maud::{PreEscaped, html};
use std::collections::{BTreeMap, BTreeSet, HashMap};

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
    let tendencies = map_tendencies(rounds, league, team);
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
                            span { "Generated in " (format!("{elapsed_ms:.1}")) " ms" }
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
                                        th scope="col" { "Opening won %" }
                                    }
                                }
                                tbody {
                                    @for tendency in &tendencies {
                                        tr {
                                            td { (&tendency.map) }
                                            td { (tendency.rounds) }
                                            td { (site_split_label(tendency)) }
                                            td {
                                                @if let Some(time) = tendency.median_plant_time {
                                                    (format!("{time:.1}s"))
                                                } @else {
                                                    "—"
                                                }
                                            }
                                            td { (percentage_label(tendency.fast_exec_pct, tendency.league_fast_exec_pct)) }
                                            td {
                                                @if let Some(opening_won_pct) = tendency.opening_won_pct {
                                                    (percentage_label(opening_won_pct, tendency.league_opening_won_pct))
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
                            "How to read this: worst-case = 95% lower bound on confidence; lift = how much more likely than this team's average round."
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
                                            span class="chip" { (condition.strip_prefix("c:").unwrap_or(condition)) }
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

                    section aria-labelledby="anomalies-heading" {
                        h2 id="anomalies-heading" { "Anomalies — possible new or prepared strats" }
                        @if flags.is_empty() {
                            p class="muted" { "No anomaly flags were produced." }
                        } @else {
                            table {
                                thead {
                                    tr {
                                        th scope="col" { "Map" }
                                        th scope="col" { "Match" }
                                        th scope="col" { "Round" }
                                        th scope="col" { "Score" }
                                        th scope="col" { "Unusual actions" }
                                    }
                                }
                                tbody {
                                    @for flag in flags.iter().take(10) {
                                        tr {
                                            td { (&flag.map) }
                                            td { (&flag.match_id) }
                                            td { "R" (flag.number) }
                                            td { (format!("{:.2}", flag.score)) }
                                            td {
                                                div class="unusual" {
                                                    @for item in &flag.unusual {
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

                    footer {
                        "Generated by Sentinel · github.com/kaii-k/sentinel · Sites auto-detected by k-means on all GRID plants."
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
    opening_duels: usize,
    opening_won: usize,
}

impl TendencyStats {
    fn record_items(&mut self, items: &[String]) {
        self.rounds += 1;
        if items.iter().any(|item| item == "a:exec_agents=4+") {
            self.fast_exec_rounds += 1;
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

#[derive(Debug)]
struct MapTendency {
    map: String,
    rounds: usize,
    site_split: Vec<(char, f64, Option<f64>)>,
    median_plant_time: Option<f32>,
    fast_exec_pct: f64,
    league_fast_exec_pct: Option<f64>,
    opening_won_pct: Option<f64>,
    league_opening_won_pct: Option<f64>,
}

fn map_tendencies(
    rounds: &[Round],
    league: Option<&[LeagueRound]>,
    report_team: &str,
) -> Vec<MapTendency> {
    let mut local: HashMap<String, TendencyStats> = HashMap::new();
    for round in rounds
        .iter()
        .filter(|round| matches!(&round.side, Side::Attack) && !round.pistol)
    {
        let stats = local.entry(round.map.clone()).or_default();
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
            let stats = league_maps.entry(map.to_owned()).or_default();
            stats.record_items(&round.items);
            if let Some(site) = item_value(&round.items, "a:plant=")
                && site != "none"
                && let Some(site) = site.chars().next()
            {
                *stats.site_counts.entry(site).or_default() += 1;
                stats.planted_rounds += 1;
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
                            percentage(stats.site_count(site), stats.planted_rounds),
                            league_stats.and_then(|stats| {
                                rate(stats.site_count(site), stats.planted_rounds)
                            }),
                        )
                    })
                    .collect()
            };
            stats.plant_times.sort_by(f32::total_cmp);
            let median_plant_time = match stats.plant_times.len() {
                0 => None,
                len if len % 2 == 1 => Some(stats.plant_times[len / 2]),
                len => Some((stats.plant_times[len / 2 - 1] + stats.plant_times[len / 2]) / 2.0),
            };
            MapTendency {
                map,
                rounds: stats.rounds,
                site_split,
                median_plant_time,
                fast_exec_pct: percentage(stats.fast_exec_rounds, stats.rounds),
                league_fast_exec_pct: league_stats
                    .and_then(|stats| rate(stats.fast_exec_rounds, stats.rounds)),
                opening_won_pct: rate(stats.opening_won, stats.opening_duels),
                league_opening_won_pct: league_stats
                    .and_then(|stats| rate(stats.opening_won, stats.opening_duels)),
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

fn rate(count: usize, total: usize) -> Option<f64> {
    (total > 0).then(|| percentage(count, total))
}

fn site_split_label(tendency: &MapTendency) -> String {
    if tendency.site_split.is_empty() {
        return "—".to_owned();
    }
    tendency
        .site_split
        .iter()
        .map(|(site, pct, league_pct)| format!("{site} {}", percentage_label(*pct, *league_pct)))
        .collect::<Vec<_>>()
        .join(" · ")
}

fn percentage_label(pct: f64, league_pct: Option<f64>) -> String {
    let mut label = format!("{pct:.0}%");
    if let Some(league_pct) = league_pct {
        let difference = pct - league_pct;
        let arrow = if difference >= 0.0 { "▲" } else { "▼" };
        label.push_str(&format!(
            " (league {league_pct:.0}%, {arrow}{:.0}pp)",
            difference.abs()
        ));
    }
    label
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
        _ => condition
            .strip_prefix("c:map=")
            .or_else(|| condition.strip_prefix("c:"))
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
    use super::{action_label, map_tendencies, render, signature_summary};
    use crate::anomaly::Flag;
    use crate::mining::{LeagueRound, Rule, Signature};
    use crate::model::{Event, Round, Side};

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
            unusual: vec!["a:early_util=Raze".to_owned()],
        };

        let page = render("<Rivals>", &[], &[signature], &[flag], None, 2.5);

        assert!(page.contains("Scouting report: &lt;Rivals&gt;"));
        assert!(page.contains("Signatures"));
        assert!(page.contains("Anomalies — possible new or prepared strats"));
        assert!(page.contains("Map tendencies (attack, non-pistol)"));
        assert!(
            page.find("Map tendencies").expect("tendencies section")
                < page.find("Signatures").expect("signatures section")
        );
        assert!(page.contains("Early util: Raze"));
        assert!(page.contains("league 55% (1.6×)"));
        assert!(page.contains("SIGNATURE #1"));
        assert!(page.contains("Ascent · eco rounds → Plants B — 8/10 rounds"));
        assert!(page.contains("How to read this: worst-case = 95% lower bound on confidence"));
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
                }
            })
            .collect();

        let tendencies = map_tendencies(&rounds, Some(&league), "Alpha");

        assert_eq!(tendencies.len(), 1);
        let tendency = &tendencies[0];
        assert_eq!(tendency.rounds, 10);
        assert_eq!(tendency.site_split[0], ('A', 80.0, Some(50.0)));
        assert_eq!(tendency.site_split[1], ('B', 20.0, Some(50.0)));
        assert_eq!(tendency.median_plant_time, Some(12.0));
        assert_eq!(tendency.fast_exec_pct, 40.0);
        assert_eq!(tendency.league_fast_exec_pct, Some(20.0));
        assert_eq!(tendency.opening_won_pct, Some(60.0));
        assert_eq!(tendency.league_opening_won_pct, Some(80.0));
    }
}
