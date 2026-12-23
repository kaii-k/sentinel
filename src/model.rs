//! Clean domain types used by Sentinel's analysis pipeline.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Side {
    Attack,
    Defense,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Round {
    pub match_id: String,
    pub map: String,
    pub number: u8,
    pub team: String,
    pub side: Side,
    pub score_diff: i8,
    pub team_loadout: u32,
    pub events: Vec<Event>,
    pub won: bool,
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Event {
    Kill {
        t: f32,
        killer: String,
        victim: String,
        weapon: String,
    },
    Ability {
        t: f32,
        player: String,
        agent: String,
        ability: String,
    },
    Plant {
        t: f32,
        site: char,
    },
}
