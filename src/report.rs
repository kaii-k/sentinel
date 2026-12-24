//! Reporting for mined rules and anomalous rounds.

use crate::anomaly::Flag;
use crate::mining::Signature;
use maud::{PreEscaped, html};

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
    n_rounds: usize,
    signatures: &[Signature],
    flags: &[Flag],
    elapsed_ms: f64,
) -> String {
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
                            span { (n_rounds) " rounds analyzed" }
                            span { "Generated in " (format!("{elapsed_ms:.1}")) " ms" }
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

                    footer { "Generated by Sentinel · github.com/kaii-k/sentinel" }
                }
            }
        }
    }
    .into_string()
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
    ranked_actions
        .sort_by(|left, right| summary_rule_score(right).total_cmp(&summary_rule_score(left)));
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

fn summary_rule_score(rule: &crate::mining::Rule) -> f64 {
    rule.wilson_lower * rule.lift.ln().max(0.0) + 0.0001 * rule.support as f64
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
    use super::{action_label, render, signature_summary};
    use crate::anomaly::Flag;
    use crate::mining::{Rule, Signature};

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

        let page = render("<Rivals>", 12, &[signature], &[flag], 2.5);

        assert!(page.contains("Scouting report: &lt;Rivals&gt;"));
        assert!(page.contains("Signatures"));
        assert!(page.contains("Anomalies — possible new or prepared strats"));
        assert!(page.contains("Early util: Raze"));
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
                },
                Rule {
                    conditions: vec![],
                    action: "a:plant<40s".to_owned(),
                    support: 16,
                    confidence: 1.0,
                    lift: 1.0,
                    wilson_lower: 0.8,
                },
                Rule {
                    conditions: vec![],
                    action: "a:first_kill=Jett1".to_owned(),
                    support: 10,
                    confidence: 0.625,
                    lift: 1.0,
                    wilson_lower: 0.5,
                },
            ],
            score: 1.0,
        };

        assert_eq!(
            signature_summary(&signature),
            "Ascent · attack · eco rounds → Plants B, Plants before 0:40 — 16/16 rounds"
        );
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

        let page = render("Test", 12, &[], &flags, 1.0);

        assert!(page.contains("match-9"));
        assert!(!page.contains("match-10"));
        assert!(!page.contains("match-11"));
    }
}
