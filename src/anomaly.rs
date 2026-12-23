//! Anomaly detection for rounds that deviate from mined team behavior.

use crate::features::round_to_items;
use crate::model::{Round, Side};
use serde::Serialize;
use std::collections::HashMap;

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
    pub number: u8,
    pub score: f64,
    pub unusual: Vec<String>,
}

/// Count action-item occurrences independently for each map and side.
pub fn build_baseline(rounds: &[Round]) -> Baseline {
    let mut baseline = Baseline::default();
    for round in rounds {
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
    let present_score = if actions.is_empty() {
        0.0
    } else {
        actions
            .iter()
            .map(|action| {
                let count = context.actions.get(action).copied().unwrap_or(0) as f64;
                -((count + 1.0) / denominator).ln()
            })
            .sum::<f64>()
            / actions.len() as f64
    };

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
    let missing_score = common_actions
        .iter()
        .take(3)
        .filter(|(action, _)| !actions.contains(action))
        .map(|(_, count)| {
            let p_missing = (context.rounds as f64 - *count as f64 + 1.0) / denominator;
            -p_missing.ln()
        })
        .sum::<f64>();

    present_score + missing_score
}

/// Return the highest-scoring fraction of rounds, in descending score order.
pub fn flag(rounds: &[Round], top_fraction: f64) -> Vec<Flag> {
    if rounds.is_empty() || !top_fraction.is_finite() || top_fraction <= 0.0 {
        return Vec::new();
    }

    let baseline = build_baseline(rounds);
    let mut flags: Vec<Flag> = rounds
        .iter()
        .enumerate()
        .map(|(round_index, round)| Flag {
            round_index,
            map: round.map.clone(),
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
    let count = ((rounds.len() as f64 * top_fraction.min(1.0)).ceil() as usize).max(1);
    flags.truncate(count);
    flags
}

fn rarest_actions(baseline: &Baseline, round: &Round) -> Vec<String> {
    let context = baseline.contexts.get(&context_key(round));
    let denominator = context.map_or(2.0, |counts| counts.rounds as f64 + 2.0);
    let mut actions = action_items(round);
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

fn context_key(round: &Round) -> (String, String) {
    let side = match round.side {
        Side::Attack => "atk",
        Side::Defense => "def",
    };
    (round.map.clone(), side.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{build_baseline, surprise};
    use crate::model::{Event, Round, Side};

    fn round(events: Vec<Event>) -> Round {
        Round {
            match_id: "test-match".to_owned(),
            map: "Ascent".to_owned(),
            number: 1,
            team: "Test".to_owned(),
            side: Side::Attack,
            score_diff: 0,
            team_loadout: 1500,
            events,
            won: true,
            label: None,
        }
    }

    #[test]
    fn common_pattern_scores_lower_than_never_seen_actions() {
        let common = round(vec![Event::Plant { t: 30.0, site: 'B' }]);
        let baseline = build_baseline(&vec![common.clone(); 6]);
        let unseen = round(vec![
            Event::Plant { t: 80.0, site: 'A' },
            Event::Ability {
                t: 10.0,
                player: "Yoru1".to_owned(),
                agent: "Yoru".to_owned(),
                ability: "Gatecrash".to_owned(),
            },
        ]);

        assert!(surprise(&baseline, &common) < surprise(&baseline, &unseen));
    }
}
