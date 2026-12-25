//! Anomaly detection for rounds that deviate from mined team behavior.

use crate::features::round_to_items;
use crate::model::{Round, Side};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Default)]
pub struct Baseline {
    contexts: HashMap<(String, String), ContextCounts>,
}

#[derive(Debug, Default)]
struct ContextCounts {
    rounds: usize,
    actions: HashMap<String, usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Flag {
    pub round_index: usize,
    pub map: String,
    pub match_id: String,
    pub number: u8,
    pub score: f64,
    pub unusual: Vec<String>,
}

/// Count action-item occurrences independently for each map and side.
pub fn build_baseline(rounds: &[Round]) -> Baseline {
    build_baseline_from_refs(rounds.iter())
}

pub(crate) fn build_baseline_from_refs<'a>(
    rounds: impl IntoIterator<Item = &'a Round>,
) -> Baseline {
    let mut baseline = Baseline::default();
    for round in rounds {
        if !is_anomaly_round(round) {
            continue;
        }
        let context = baseline.contexts.entry(context_key(round)).or_default();
        context.rounds += 1;
        for action in action_items(round) {
            *context.actions.entry(action).or_default() += 1;
        }
    }
    baseline
}

/// Score how unlikely a round's actions and omitted common actions are.
pub fn surprise(baseline: &Baseline, round: &Round) -> f64 {
    let empty = ContextCounts::default();
    let context = baseline.contexts.get(&context_key(round)).unwrap_or(&empty);
    let actions = action_items(round);
    let denominator = context.rounds as f64 + 2.0;
    let mut weighted_score = 0.0;
    let mut total_weight = 0.0;
    for action in &actions {
        let count = context.actions.get(action).copied().unwrap_or(0) as f64;
        let weight = action_weight(action);
        weighted_score += -((count + 1.0) / denominator).ln() * weight;
        total_weight += weight;
    }

    let mut common_actions: Vec<(&String, usize)> = context
        .actions
        .iter()
        .map(|(action, &count)| (action, count))
        .collect();
    common_actions.sort_by(|(left_action, left_count), (right_action, right_count)| {
        right_count
            .cmp(left_count)
            .then_with(|| left_action.cmp(right_action))
    });
    for (_, count) in common_actions
        .iter()
        .take(3)
        .filter(|(action, _)| !actions.contains(action))
    {
        let p_missing = (context.rounds as f64 - *count as f64 + 1.0) / denominator;
        weighted_score += -p_missing.ln();
        total_weight += 1.0;
    }

    if total_weight == 0.0 {
        0.0
    } else {
        weighted_score / total_weight
    }
}

fn action_weight(action: &str) -> f64 {
    if action.starts_with("a:first_kill=") {
        0.3
    } else if action == "a:exec_agents=4+" {
        1.5
    } else {
        1.0
    }
}

pub(crate) fn is_anomaly_round(round: &Round) -> bool {
    matches!(&round.side, Side::Attack)
        && !round.pistol
        && round.events.iter().any(|event| match event {
            crate::model::Event::Plant { team, .. } => is_our_team(round, team),
            _ => false,
        })
}

/// Return the highest-scoring fraction of eligible rounds, in descending score order.
pub fn flag(rounds: &[Round], top_fraction: f64) -> Vec<Flag> {
    if rounds.is_empty() || !top_fraction.is_finite() || top_fraction <= 0.0 {
        return Vec::new();
    }

    let baseline = build_baseline(rounds);
    let mut flags: Vec<Flag> = rounds
        .iter()
        .enumerate()
        .filter(|(_, round)| is_anomaly_round(round))
        .map(|(round_index, round)| Flag {
            round_index,
            map: round.map.clone(),
            match_id: round.match_id.clone(),
            number: round.number,
            score: surprise(&baseline, round),
            unusual: rarest_actions(&baseline, round),
        })
        .collect();
    flags.sort_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| left.round_index.cmp(&right.round_index))
    });
    let mut seen = HashSet::new();
    flags.retain(|flag| {
        let mut unusual = flag.unusual.clone();
        unusual.sort();
        unusual.dedup();
        seen.insert((
            flag.map.to_ascii_lowercase(),
            flag.match_id.clone(),
            unusual,
        ))
    });
    let count = ((flags.len() as f64 * top_fraction.min(1.0)).ceil() as usize).max(1);
    flags.truncate(count);
    flags
}

fn rarest_actions(baseline: &Baseline, round: &Round) -> Vec<String> {
    let context = baseline.contexts.get(&context_key(round));
    let denominator = context.map_or(2.0, |counts| counts.rounds as f64 + 2.0);
    let mut actions: Vec<_> = action_items(round)
        .into_iter()
        .filter(|action| {
            action != "a:lost_opening"
                && action != "a:plant=none"
                && !action.starts_with("a:first_kill=")
        })
        .collect();
    actions.sort_by(|left, right| {
        let left_count = context
            .and_then(|counts| counts.actions.get(left))
            .copied()
            .unwrap_or(0);
        let right_count = context
            .and_then(|counts| counts.actions.get(right))
            .copied()
            .unwrap_or(0);
        ((left_count as f64 + 1.0) / denominator)
            .total_cmp(&((right_count as f64 + 1.0) / denominator))
            .then_with(|| left.cmp(right))
    });
    actions.truncate(3);
    actions
}

fn action_items(round: &Round) -> Vec<String> {
    round_to_items(round)
        .into_iter()
        .filter(|item| item.starts_with("a:") && item != "a:won" && item != "a:lost")
        .collect()
}

fn is_our_team(round: &Round, event_team: &str) -> bool {
    !event_team.is_empty()
        && (event_team.eq_ignore_ascii_case(&round.team_id)
            || event_team.eq_ignore_ascii_case(&round.team))
}

fn context_key(round: &Round) -> (String, String) {
    let side = match round.side {
        Side::Attack => "atk",
        Side::Defense => "def",
    };
    (round.map.clone(), side.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{action_weight, build_baseline, flag, is_anomaly_round, rarest_actions, surprise};
    use crate::model::{Event, Round, Side};

    fn round(events: Vec<Event>) -> Round {
        Round {
            match_id: "test-match".to_owned(),
            map: "Ascent".to_owned(),
            date: String::new(),
            number: 1,
            team: "Test".to_owned(),
            team_id: "test-id".to_owned(),
            opponent: "Other".to_owned(),
            side: Side::Attack,
            score_diff: 0,
            team_loadout: 1500,
            events,
            won: true,
            pistol: false,
            label: None,
        }
    }

    #[test]
    fn common_pattern_scores_lower_than_never_seen_actions() {
        let common = round(vec![Event::Plant {
            t: 30.0,
            site: 'B',
            team: "test-id".to_owned(),
            x: 0.0,
            y: 0.0,
        }]);
        let baseline = build_baseline(&vec![common.clone(); 6]);
        let unseen = round(vec![
            Event::Plant {
                t: 80.0,
                site: 'A',
                team: "test-id".to_owned(),
                x: 0.0,
                y: 0.0,
            },
            Event::Ability {
                t: 10.0,
                player: "Yoru1".to_owned(),
                agent: "Yoru".to_owned(),
                ability: "Gatecrash".to_owned(),
                team: "test-id".to_owned(),
                x: 0.0,
                y: 0.0,
            },
        ]);

        assert!(surprise(&baseline, &common) < surprise(&baseline, &unseen));
    }

    #[test]
    fn action_items_use_the_requested_weights() {
        assert_eq!(action_weight("a:first_kill=Jett1"), 0.3);
        assert_eq!(action_weight("a:exec_agents=4+"), 1.5);
        assert_eq!(action_weight("a:exec_agents=2-3"), 1.0);
        assert_eq!(action_weight("a:plant=B"), 1.0);
        assert_eq!(action_weight("a:early_util=Raze"), 1.0);
    }

    #[test]
    fn flags_only_include_attack_non_pistol_rounds() {
        let attack = round(vec![Event::Plant {
            t: 30.0,
            site: 'B',
            team: "test-id".to_owned(),
            x: 0.0,
            y: 0.0,
        }]);
        let mut pistol = attack.clone();
        pistol.pistol = true;
        let mut defense = attack.clone();
        defense.side = Side::Defense;
        let mut opponent_plant = attack.clone();
        opponent_plant.events[0] = Event::Plant {
            t: 30.0,
            site: 'B',
            team: "other-id".to_owned(),
            x: 0.0,
            y: 0.0,
        };
        let no_plant = round(Vec::new());

        let flags = flag(&[attack, pistol, defense, opponent_plant, no_plant], 1.0);

        assert_eq!(flags.len(), 1);
        assert_eq!(flags[0].round_index, 0);
    }

    #[test]
    fn flags_only_report_team_plants_and_exclude_non_tactical_items() {
        let planted = round(vec![
            Event::Plant {
                t: 30.0,
                site: 'B',
                team: "test-id".to_owned(),
                x: 0.0,
                y: 0.0,
            },
            Event::Kill {
                t: 5.0,
                killer: "Jett".to_owned(),
                killer_team: "test-id".to_owned(),
                victim: "Other".to_owned(),
                weapon: "Vandal".to_owned(),
                x: 0.0,
                y: 0.0,
            },
        ]);
        let no_plant = round(Vec::new());
        let lost_opening = round(vec![Event::Kill {
            t: 5.0,
            killer: "Other".to_owned(),
            killer_team: "other-id".to_owned(),
            victim: "Jett".to_owned(),
            weapon: "Vandal".to_owned(),
            x: 0.0,
            y: 0.0,
        }]);
        let baseline = build_baseline(&[planted.clone()]);
        let flags = flag(
            &[planted.clone(), no_plant.clone(), lost_opening.clone()],
            1.0,
        );

        assert_eq!(flags.len(), 1);
        assert!(is_anomaly_round(&planted));
        assert!(!is_anomaly_round(&no_plant));
        assert!(!is_anomaly_round(&lost_opening));
        for round in [&no_plant, &lost_opening] {
            assert!(rarest_actions(&baseline, round).iter().all(|action| {
                action != "a:lost_opening"
                    && action != "a:plant=none"
                    && !action.starts_with("a:first_kill=")
            }));
        }
        assert!(flags[0].unusual.iter().all(|action| {
            action != "a:lost_opening"
                && action != "a:plant=none"
                && !action.starts_with("a:first_kill=")
        }));
    }

    #[test]
    fn flags_drop_duplicate_map_unusual_set_and_match_rows() {
        let first = round(vec![Event::Plant {
            t: 30.0,
            site: 'B',
            team: "test-id".to_owned(),
            x: 0.0,
            y: 0.0,
        }]);
        let mut duplicate = first.clone();
        duplicate.number = 2;
        let mut other_match = first.clone();
        other_match.match_id = "other-match".to_owned();

        let flags = flag(&[first, duplicate, other_match], 1.0);

        assert_eq!(flags.len(), 2);
        assert_eq!(flags[0].match_id, "test-match");
        assert_eq!(flags[1].match_id, "other-match");
    }
}
