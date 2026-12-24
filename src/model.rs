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
    #[serde(default)]
    pub date: String,
    pub number: u8,
    pub team: String,
    #[serde(default)]
    pub team_id: String,
    #[serde(default)]
    pub opponent: String,
    pub side: Side,
    pub score_diff: i8,
    pub team_loadout: u32,
    pub events: Vec<Event>,
    pub won: bool,
    #[serde(default)]
    pub pistol: bool,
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
        #[serde(default)]
        killer_team: String,
        #[serde(default)]
        x: f32,
        #[serde(default)]
        y: f32,
    },
    Ability {
        t: f32,
        player: String,
        agent: String,
        ability: String,
        #[serde(default)]
        team: String,
        #[serde(default)]
        x: f32,
        #[serde(default)]
        y: f32,
    },
    Plant {
        t: f32,
        site: char,
        #[serde(default)]
        team: String,
        #[serde(default)]
        x: f32,
        #[serde(default)]
        y: f32,
    },
}
