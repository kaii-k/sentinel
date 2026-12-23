//! Feature extraction for behavioral analysis.

use crate::model::{Event, Round, Side};
use std::collections::HashSet;

/// Convert a round into the items used by behavioral-rule mining.
pub fn round_to_items(r: &Round) -> Vec<String> {
    let mut items = vec![format!("c:map={}", r.map)];

    items.push(match r.side {
        Side::Attack => "c:side=atk".to_owned(),
        Side::Defense => "c:side=def".to_owned(),
    });
    items.push(match r.team_loadout {
        0..=1999 => "c:eco".to_owned(),
        2000..=3899 => "c:half".to_owned(),
        _ => "c:full".to_owned(),
    });
    items.push(if r.score_diff <= -2 {
        "c:down2+".to_owned()
    } else if r.score_diff >= 2 {
        "c:up2+".to_owned()
    } else {
        "c:even".to_owned()
    });

    let plant = r
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Plant { t, site } => Some((*t, *site)),
            _ => None,
        })
        .min_by(|left, right| left.0.total_cmp(&right.0));
    if let Some((time, site)) = plant {
        items.push(format!("a:plant={site}"));
        items.push(if time < 40.0 {
            "a:plant<40s".to_owned()
        } else if time <= 70.0 {
            "a:plant40-70s".to_owned()
        } else {
            "a:plant>70s".to_owned()
        });
    } else {
        items.push("a:plant=none".to_owned());
    }

    if let Some(killer) = r
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Kill { t, killer, .. } => Some((*t, killer)),
            _ => None,
        })
        .min_by(|left, right| left.0.total_cmp(&right.0))
        .map(|(_, killer)| killer)
    {
        items.push(format!("a:first_kill={killer}"));
    }

    items.extend(r.events.iter().filter_map(|event| match event {
        Event::Ability { t, agent, .. } if *t < 15.0 => Some(format!("a:early_util={agent}")),
        _ => None,
    }));
    let exec_agents = r
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Ability { t, agent, .. } if *t < 20.0 => Some(agent.as_str()),
            _ => None,
        })
        .collect::<HashSet<_>>()
        .len();
    items.push(format!(
        "a:exec_agents={}",
        match exec_agents {
            0..=1 => "0-1",
            2..=3 => "2-3",
            _ => "4+",
        }
    ));
    items.push(if r.won {
        "a:won".to_owned()
    } else {
        "a:lost".to_owned()
    });

    items.sort();
    items.dedup();
    items
}

/// Return whether an extracted item describes a round condition.
pub fn is_condition(item: &str) -> bool {
    item.starts_with("c:")
}

#[cfg(test)]
mod tests {
    use super::{is_condition, round_to_items};
    use crate::model::{Event, Round, Side};

    #[test]
    fn eco_ascent_attack_with_early_b_plant_has_expected_items() {
        let round = Round {
            match_id: "test-match".to_owned(),
            map: "Ascent".to_owned(),
            number: 1,
            team: "Test".to_owned(),
            side: Side::Attack,
            score_diff: 0,
            team_loadout: 1500,
            events: vec![Event::Plant { t: 30.0, site: 'B' }],
            won: true,
            label: None,
        };

        let items = round_to_items(&round);

        assert!(items.iter().any(|item| item == "c:eco"));
        assert!(items.iter().any(|item| item == "c:map=Ascent"));
        assert!(items.iter().any(|item| item == "a:plant=B"));
        assert!(items.iter().any(|item| item == "a:plant<40s"));
        assert!(is_condition("c:eco"));
        assert!(!is_condition("a:plant=B"));
    }

    #[test]
    fn execution_agent_count_uses_distinct_agents_before_twenty_seconds() {
        let round = Round {
            match_id: "test-match".to_owned(),
            map: "Ascent".to_owned(),
            number: 1,
            team: "Test".to_owned(),
            side: Side::Attack,
            score_diff: 0,
            team_loadout: 1500,
            events: vec![
                Event::Ability {
                    t: 4.0,
                    player: "Raze1".to_owned(),
                    agent: "Raze".to_owned(),
                    ability: "Paint Shells".to_owned(),
                },
                Event::Ability {
                    t: 8.0,
                    player: "Raze1".to_owned(),
                    agent: "Raze".to_owned(),
                    ability: "Blast Pack".to_owned(),
                },
                Event::Ability {
                    t: 12.0,
                    player: "Sage1".to_owned(),
                    agent: "Sage".to_owned(),
                    ability: "Slow Orb".to_owned(),
                },
                Event::Ability {
                    t: 16.0,
                    player: "Omen1".to_owned(),
                    agent: "Omen".to_owned(),
                    ability: "Paranoia".to_owned(),
                },
                Event::Ability {
                    t: 19.0,
                    player: "Jett1".to_owned(),
                    agent: "Jett".to_owned(),
                    ability: "Updraft".to_owned(),
                },
                Event::Ability {
                    t: 20.0,
                    player: "Phoenix1".to_owned(),
                    agent: "Phoenix".to_owned(),
                    ability: "Curveball".to_owned(),
                },
            ],
            won: true,
            label: None,
        };

        assert!(
            round_to_items(&round)
                .iter()
                .any(|item| item == "a:exec_agents=4+")
        );
    }
}
