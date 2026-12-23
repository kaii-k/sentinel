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
    if r.pistol {
        items.push("c:pistol".to_owned());
    } else {
        items.push(match r.team_loadout {
            0..=1999 => "c:eco".to_owned(),
            2000..=3899 => "c:half".to_owned(),
            _ => "c:full".to_owned(),
        });
    }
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
            Event::Plant { t, site, team, .. } if is_our_team(r, team) => Some((*t, *site)),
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

    if let Some((_, killer, killer_team)) = r
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Kill {
                t,
                killer,
                killer_team,
                ..
            } => Some((*t, killer, killer_team)),
            _ => None,
        })
        .min_by(|left, right| left.0.total_cmp(&right.0))
    {
        if is_our_team(r, killer_team) {
            items.push(format!("a:first_kill={killer}"));
        } else {
            items.push("a:lost_opening".to_owned());
        }
    }

    items.extend(r.events.iter().filter_map(|event| match event {
        Event::Ability { t, agent, team, .. } if *t < 15.0 && is_our_team(r, team) => {
            Some(format!("a:early_util={agent}"))
        }
        _ => None,
    }));
    let exec_agents = r
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Ability { t, agent, team, .. } if *t < 20.0 && is_our_team(r, team) => {
                Some(agent.as_str())
            }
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

fn is_our_team(round: &Round, event_team: &str) -> bool {
    !event_team.is_empty()
        && (event_team.eq_ignore_ascii_case(&round.team_id)
            || event_team.eq_ignore_ascii_case(&round.team))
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
            team_id: "test-id".to_owned(),
            opponent: "Other".to_owned(),
            side: Side::Attack,
            score_diff: 0,
            team_loadout: 1500,
            events: vec![Event::Plant {
                t: 30.0,
                site: 'B',
                team: "test-id".to_owned(),
                x: 0.0,
                y: 0.0,
            }],
            won: true,
            pistol: false,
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
            team_id: "test-id".to_owned(),
            opponent: "Other".to_owned(),
            side: Side::Attack,
            score_diff: 0,
            team_loadout: 1500,
            events: vec![
                Event::Ability {
                    t: 4.0,
                    player: "Raze1".to_owned(),
                    agent: "Raze".to_owned(),
                    ability: "Paint Shells".to_owned(),
                    team: "test-id".to_owned(),
                    x: 0.0,
                    y: 0.0,
                },
                Event::Ability {
                    t: 8.0,
                    player: "Raze1".to_owned(),
                    agent: "Raze".to_owned(),
                    ability: "Blast Pack".to_owned(),
                    team: "test-id".to_owned(),
                    x: 0.0,
                    y: 0.0,
                },
                Event::Ability {
                    t: 12.0,
                    player: "Sage1".to_owned(),
                    agent: "Sage".to_owned(),
                    ability: "Slow Orb".to_owned(),
                    team: "test-id".to_owned(),
                    x: 0.0,
                    y: 0.0,
                },
                Event::Ability {
                    t: 16.0,
                    player: "Omen1".to_owned(),
                    agent: "Omen".to_owned(),
                    ability: "Paranoia".to_owned(),
                    team: "test-id".to_owned(),
                    x: 0.0,
                    y: 0.0,
                },
                Event::Ability {
                    t: 19.0,
                    player: "Jett1".to_owned(),
                    agent: "Jett".to_owned(),
                    ability: "Updraft".to_owned(),
                    team: "test-id".to_owned(),
                    x: 0.0,
                    y: 0.0,
                },
                Event::Ability {
                    t: 20.0,
                    player: "Phoenix1".to_owned(),
                    agent: "Phoenix".to_owned(),
                    ability: "Curveball".to_owned(),
                    team: "test-id".to_owned(),
                    x: 0.0,
                    y: 0.0,
                },
            ],
            won: true,
            pistol: false,
            label: None,
        };

        assert!(
            round_to_items(&round)
                .iter()
                .any(|item| item == "a:exec_agents=4+")
        );
    }

    #[test]
    fn pistol_and_actions_are_team_relative() {
        let round = Round {
            match_id: "test-match".to_owned(),
            map: "Ascent".to_owned(),
            number: 1,
            team: "Blue".to_owned(),
            team_id: "blue-id".to_owned(),
            opponent: "Red".to_owned(),
            side: Side::Attack,
            score_diff: 0,
            team_loadout: 5000,
            events: vec![
                Event::Kill {
                    t: 2.0,
                    killer: "Red1".to_owned(),
                    victim: "Blue1".to_owned(),
                    weapon: "Vandal".to_owned(),
                    killer_team: "red-id".to_owned(),
                    x: 0.0,
                    y: 0.0,
                },
                Event::Kill {
                    t: 4.0,
                    killer: "Blue1".to_owned(),
                    victim: "Red1".to_owned(),
                    weapon: "Vandal".to_owned(),
                    killer_team: "blue-id".to_owned(),
                    x: 0.0,
                    y: 0.0,
                },
                Event::Plant {
                    t: 20.0,
                    site: 'A',
                    team: "red-id".to_owned(),
                    x: 0.0,
                    y: 0.0,
                },
                Event::Plant {
                    t: 30.0,
                    site: 'B',
                    team: "Blue".to_owned(),
                    x: 0.0,
                    y: 0.0,
                },
                Event::Ability {
                    t: 8.0,
                    player: "Red1".to_owned(),
                    agent: "Raze".to_owned(),
                    ability: "Paint Shells".to_owned(),
                    team: "red-id".to_owned(),
                    x: 0.0,
                    y: 0.0,
                },
                Event::Ability {
                    t: 9.0,
                    player: "Blue1".to_owned(),
                    agent: "Jett".to_owned(),
                    ability: "Updraft".to_owned(),
                    team: "blue-id".to_owned(),
                    x: 0.0,
                    y: 0.0,
                },
            ],
            won: false,
            pistol: true,
            label: None,
        };

        let items = round_to_items(&round);

        assert!(items.contains(&"c:pistol".to_owned()));
        assert!(!items.contains(&"c:full".to_owned()));
        assert!(items.contains(&"a:lost_opening".to_owned()));
        assert!(!items.iter().any(|item| item.starts_with("a:first_kill=")));
        assert!(items.contains(&"a:plant=B".to_owned()));
        assert!(!items.contains(&"a:plant=A".to_owned()));
        assert!(items.contains(&"a:early_util=Jett".to_owned()));
        assert!(!items.contains(&"a:early_util=Raze".to_owned()));
        assert!(items.contains(&"a:exec_agents=0-1".to_owned()));
    }
}
