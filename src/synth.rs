//! Deterministic synthetic rounds for exercising the analysis pipeline.

use crate::model::{Event, Round, Side};

const MAPS: [&str; 4] = ["Ascent", "Bind", "Haven", "Lotus"];
const PLAYERS: [&str; 6] = ["Jett1", "Raze1", "Sage1", "Sova1", "Omen1", "Phoenix1"];
const NON_JETT_PLAYERS: [&str; 5] = ["Raze1", "Sage1", "Sova1", "Omen1", "Phoenix1"];
const RANDOM_ABILITIES: [(&str, &str); 6] = [
    ("Raze", "Paint Shells"),
    ("Raze", "Blast Pack"),
    ("Jett", "Updraft"),
    ("Sova", "Recon Bolt"),
    ("Omen", "Paranoia"),
    ("Sage", "Slow Orb"),
];
const ANOMALY_ABILITIES: [(&str, &str); 4] = [
    ("Raze", "Paint Shells"),
    ("Jett", "Updraft"),
    ("Sova", "Recon Bolt"),
    ("Omen", "Paranoia"),
];

/// Generate deterministic synthetic rounds with intentionally learnable patterns.
pub fn generate(team: &str, n_rounds: usize, seed: u64) -> Vec<Round> {
    let mut rng = Xorshift64::new(seed);
    let match_id = format!("synth-{seed}");
    let mut current_map = "";
    let mut team_score = 0_i8;
    let mut opponent_score = 0_i8;

    (0..n_rounds)
        .map(|index| {
            let map = MAPS[(index / 24) % MAPS.len()];
            let number = (index % 24 + 1) as u8;
            if map != current_map {
                current_map = map;
                team_score = 0;
                opponent_score = 0;
            }
            let side = if (index / 12) % 2 == 0 {
                Side::Attack
            } else {
                Side::Defense
            };
            let team_loadout = [1200, 3000, 5000][index % 3];
            let score_diff = team_score - opponent_score;
            let won = rng.range(2) == 0;
            let is_anomaly = rng.range(100) < 5;
            let is_predictable_eco =
                map == "Ascent" && matches!(&side, Side::Attack) && team_loadout < 2000;
            let mut events = Vec::new();

            if is_anomaly {
                for (index, (agent, ability)) in ANOMALY_ABILITIES.iter().enumerate() {
                    events.push(Event::Ability {
                        t: 4.0 + index as f32 * 4.0,
                        player: format!("{agent}1"),
                        agent: (*agent).to_owned(),
                        ability: (*ability).to_owned(),
                        team: team.to_owned(),
                        x: 0.0,
                        y: 0.0,
                    });
                }
                events.push(Event::Plant {
                    t: 65.0 + rng.range(26) as f32,
                    site: 'A',
                    team: team.to_owned(),
                    x: 0.0,
                    y: 0.0,
                });
            } else if is_predictable_eco && rng.range(5) < 4 {
                let ability = if rng.range(2) == 0 {
                    "Paint Shells"
                } else {
                    "Blast Pack"
                };
                events.push(Event::Ability {
                    t: 1.0 + rng.range(14) as f32,
                    player: "Raze1".to_owned(),
                    agent: "Raze".to_owned(),
                    ability: ability.to_owned(),
                    team: team.to_owned(),
                    x: 0.0,
                    y: 0.0,
                });
                events.push(Event::Plant {
                    t: 25.0 + rng.range(15) as f32,
                    site: 'B',
                    team: team.to_owned(),
                    x: 0.0,
                    y: 0.0,
                });
            } else {
                events.push(Event::Plant {
                    t: 30.0 + rng.range(61) as f32,
                    site: if rng.range(2) == 0 { 'A' } else { 'B' },
                    team: team.to_owned(),
                    x: 0.0,
                    y: 0.0,
                });
                let ability_count = rng.range(3);
                for _ in 0..ability_count {
                    let (agent, ability) = RANDOM_ABILITIES[rng.range(RANDOM_ABILITIES.len())];
                    events.push(Event::Ability {
                        t: 1.0 + rng.range(80) as f32,
                        player: format!("{agent}1"),
                        agent: agent.to_owned(),
                        ability: ability.to_owned(),
                        team: team.to_owned(),
                        x: 0.0,
                        y: 0.0,
                    });
                }
            }

            let kill_count = 1 + rng.range(3);
            let first_killer = match &side {
                Side::Attack if rng.range(10) < 6 => "Jett1",
                Side::Attack => NON_JETT_PLAYERS[rng.range(NON_JETT_PLAYERS.len())],
                Side::Defense => PLAYERS[rng.range(PLAYERS.len())],
            };
            for kill_index in 0..kill_count {
                let killer = if kill_index == 0 {
                    first_killer
                } else {
                    PLAYERS[rng.range(PLAYERS.len())]
                };
                let victim = PLAYERS[rng.range(PLAYERS.len())];
                let victim = if victim == killer {
                    if killer == PLAYERS[0] {
                        PLAYERS[1]
                    } else {
                        PLAYERS[0]
                    }
                } else {
                    victim
                };
                events.push(Event::Kill {
                    t: if kill_index == 0 {
                        5.0 + rng.range(56) as f32
                    } else {
                        61.0 + rng.range(30) as f32
                    },
                    killer: killer.to_owned(),
                    victim: victim.to_owned(),
                    weapon: ["Vandal", "Phantom", "Operator", "Sheriff"][rng.range(4)].to_owned(),
                    killer_team: team.to_owned(),
                    x: 0.0,
                    y: 0.0,
                });
            }

            events.sort_by(|left, right| event_time(left).total_cmp(&event_time(right)));

            if won {
                team_score += 1;
            } else {
                opponent_score += 1;
            }

            Round {
                match_id: match_id.clone(),
                map: map.to_owned(),
                date: String::new(),
                number,
                team: team.to_owned(),
                team_id: team.to_owned(),
                opponent: "Opponent".to_owned(),
                side,
                score_diff,
                team_loadout,
                events,
                won,
                pistol: number == 1 || number == 13,
                label: is_anomaly.then(|| "anomaly".to_owned()),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::generate;

    #[test]
    fn score_difference_tracks_prior_results_and_resets_on_map_change() {
        let rounds = generate("Test", 30, 17);
        let mut previous_map: Option<String> = None;
        let mut previous_number = 0;
        let mut team_score = 0_i8;
        let mut opponent_score = 0_i8;

        for round in rounds {
            if previous_map.as_deref() != Some(round.map.as_str()) {
                team_score = 0;
                opponent_score = 0;
                previous_number = 0;
            }
            assert_eq!(round.number, previous_number + 1);
            assert_eq!(round.score_diff, team_score - opponent_score);
            if round.won {
                team_score += 1;
            } else {
                opponent_score += 1;
            }
            previous_number = round.number;
            previous_map = Some(round.map.clone());
        }
    }
}

fn event_time(event: &Event) -> f32 {
    match event {
        Event::Kill { t, .. } | Event::Ability { t, .. } | Event::Plant { t, .. } => *t,
    }
}

struct Xorshift64 {
    state: u64,
}

impl Xorshift64 {
    fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        }
    }

    fn next(&mut self) -> u64 {
        let mut value = self.state;
        value ^= value << 13;
        value ^= value >> 7;
        value ^= value << 17;
        self.state = value;
        value
    }

    fn range(&mut self, upper: usize) -> usize {
        (self.next() % upper as u64) as usize
    }
}
