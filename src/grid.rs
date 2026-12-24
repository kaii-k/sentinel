//! Streaming parser for GRID series event feeds.

use crate::model::{Event, Round, Side};
use anyhow::{Context, Result};
use chrono::{DateTime, FixedOffset};
use serde::de::{IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Parse one zstd-compressed GRID JSONL series feed into team-perspective rounds.
pub fn parse_series(path: &Path, series_id: &str) -> Result<Vec<Round>> {
    let decompressed_bytes = AtomicU64::new(0);
    parse_series_with_counter(path, series_id, &decompressed_bytes)
}

/// Parse a feed and add each decompressed byte read to `decompressed_bytes`.
pub fn parse_series_with_counter(
    path: &Path,
    series_id: &str,
    decompressed_bytes: &AtomicU64,
) -> Result<Vec<Round>> {
    let file = File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    let decoder = zstd::stream::read::Decoder::new(file)
        .with_context(|| format!("failed to decode {} as zstd", path.display()))?;
    let counting_reader = CountingReader {
        inner: decoder,
        bytes_read: decompressed_bytes,
    };
    let mut reader = BufReader::new(counting_reader);
    let mut line = String::new();
    let mut line_number = 0_usize;
    let mut state = ParserState::default();

    loop {
        line.clear();
        if reader
            .read_line(&mut line)
            .with_context(|| format!("failed to read {}", path.display()))?
            == 0
        {
            break;
        }
        line_number += 1;
        if line.trim().is_empty() {
            continue;
        }

        let envelope: Envelope = serde_json::from_str(&line)
            .with_context(|| format!("invalid GRID envelope on line {line_number}"))?;
        let occurred_at = DateTime::parse_from_rfc3339(&envelope.occurred_at)
            .with_context(|| format!("invalid occurredAt on line {line_number}"))?;
        for event in envelope.events {
            state.apply_event(event, &occurred_at, series_id);
        }
    }

    Ok(state.finish())
}

struct CountingReader<'a, R> {
    inner: R,
    bytes_read: &'a AtomicU64,
}

impl<R: Read> Read for CountingReader<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let bytes = self.inner.read(buffer)?;
        self.bytes_read.fetch_add(bytes as u64, Ordering::Relaxed);
        Ok(bytes)
    }
}

#[derive(Debug, Deserialize)]
struct Envelope {
    #[serde(rename = "occurredAt", default)]
    occurred_at: String,
    #[serde(rename = "sequenceNumber", default)]
    _sequence_number: i64,
    #[serde(default)]
    events: Vec<GridEvent>,
}

#[derive(Debug, Default, Deserialize)]
struct GridEvent {
    #[serde(rename = "id", default)]
    _id: String,
    #[serde(rename = "type", default)]
    event_type: String,
    #[serde(rename = "includesFullState", default)]
    includes_full_state: bool,
    #[serde(default)]
    actor: Entity,
    #[serde(default)]
    target: Entity,
    #[serde(rename = "seriesState", default)]
    series_state: Option<SeriesState>,
}

#[derive(Debug, Default, Deserialize)]
struct Entity {
    #[serde(rename = "type", default)]
    _entity_type: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    state: EntityState,
    #[serde(rename = "stateDelta", default)]
    state_delta: EntityStateDelta,
}

#[derive(Debug, Default, Deserialize)]
struct EntityState {
    #[serde(default)]
    name: String,
    #[serde(rename = "teamId", default)]
    team_id: String,
    #[serde(default)]
    game: ActorGameState,
}

#[derive(Debug, Default, Deserialize)]
struct ActorGameState {
    #[serde(default)]
    position: Position,
}

#[derive(Debug, Default, Deserialize)]
struct Position {
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    #[serde(rename = "z", default)]
    _z: f64,
}

#[derive(Debug, Default, Deserialize)]
struct EntityStateDelta {
    #[serde(default)]
    round: RoundStateDelta,
}

#[derive(Debug, Default, Deserialize)]
struct RoundStateDelta {
    #[serde(rename = "weaponKills", default)]
    weapon_kills: FirstKey,
}

#[derive(Debug, Default)]
struct FirstKey(Option<String>);

impl<'de> Deserialize<'de> for FirstKey {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct FirstKeyVisitor;

        impl<'de> Visitor<'de> for FirstKeyVisitor {
            type Value = FirstKey;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("an object of weapon kill counts")
            }

            fn visit_map<M>(self, mut map: M) -> std::result::Result<Self::Value, M::Error>
            where
                M: MapAccess<'de>,
            {
                let mut first = None;
                while let Some(key) = map.next_key::<String>()? {
                    map.next_value::<IgnoredAny>()?;
                    if first.is_none() {
                        first = Some(key);
                    }
                }
                Ok(FirstKey(first))
            }
        }

        deserializer.deserialize_map(FirstKeyVisitor)
    }
}

#[derive(Debug, Default, Deserialize)]
struct SeriesState {
    #[serde(default)]
    games: Vec<GameState>,
}

#[derive(Debug, Default, Deserialize)]
struct GameState {
    #[serde(default)]
    sequence: Option<i64>,
    #[serde(rename = "sequenceNumber", default)]
    sequence_number: Option<i64>,
    #[serde(default)]
    map: MapState,
    #[serde(default)]
    teams: Vec<TeamState>,
}

#[derive(Debug, Default, Deserialize)]
struct MapState {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Default, Deserialize)]
struct TeamState {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    side: String,
    #[serde(default)]
    score: i64,
    #[serde(rename = "loadoutValue", default)]
    loadout_value: i64,
    #[serde(rename = "money", default)]
    _money: i64,
    #[serde(default)]
    players: Vec<PlayerState>,
}

#[derive(Debug, Default, Deserialize)]
struct PlayerState {
    #[serde(default)]
    id: String,
    #[serde(default)]
    character: CharacterState,
}

#[derive(Debug, Default, Deserialize)]
struct CharacterState {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Clone)]
struct TeamSnapshot {
    id: String,
    name: String,
    side: String,
    score: i64,
    loadout_value: i64,
}

#[derive(Debug, Clone)]
struct GameSnapshot {
    sequence: i64,
    map: String,
    teams: Vec<TeamSnapshot>,
}

impl GameSnapshot {
    fn from_state(state: &SeriesState) -> Option<(Self, HashMap<String, (String, String)>)> {
        let (game_index, game) = state.games.iter().enumerate().last()?;
        let sequence = game
            .sequence
            .or(game.sequence_number)
            .unwrap_or(game_index as i64 + 1);
        let teams = game
            .teams
            .iter()
            .map(|team| TeamSnapshot {
                id: team.id.clone(),
                name: strip_seed_suffix(&team.name),
                side: team.side.clone(),
                score: team.score,
                loadout_value: team.loadout_value,
            })
            .collect();
        let players = game
            .teams
            .iter()
            .flat_map(|team| {
                team.players.iter().map(move |player| {
                    (
                        player.id.clone(),
                        (team.id.clone(), player.character.name.clone()),
                    )
                })
            })
            .collect();
        Some((
            Self {
                sequence,
                map: game.map.name.clone(),
                teams,
            },
            players,
        ))
    }
}

fn strip_seed_suffix(name: &str) -> String {
    if let Some((base, suffix)) = name.rsplit_once(" (") {
        if suffix.strip_suffix(')').is_some_and(|number| {
            !number.is_empty() && number.chars().all(|character| character.is_ascii_digit())
        }) {
            return base.to_owned();
        }
    }
    name.to_owned()
}

struct RoundBuild {
    match_id: String,
    map: String,
    number: i64,
    started_at: DateTime<FixedOffset>,
    teams: Vec<TeamSnapshot>,
    events: Vec<(usize, Event)>,
    winner: Option<(String, usize)>,
    finished: bool,
    discarded: bool,
}

#[derive(Clone, Copy)]
enum Effect {
    None,
    BeginRound(usize),
    FinishRound(usize),
    StartedRound,
    ModelEvent { round_index: usize, token: usize },
    Winner { round_index: usize, token: usize },
}

struct AppliedEvent {
    base_type: String,
    actor_id: String,
    effect: Effect,
}

#[derive(Default)]
struct ParserState {
    game: Option<GameSnapshot>,
    players: HashMap<String, (String, String)>,
    rounds: Vec<RoundBuild>,
    current_round: Option<usize>,
    current_game_key: Option<(String, i64)>,
    round_number: i64,
    history: Vec<AppliedEvent>,
    next_token: usize,
}

impl ParserState {
    fn apply_event(
        &mut self,
        event: GridEvent,
        occurred_at: &DateTime<FixedOffset>,
        series_id: &str,
    ) {
        let (base_type, is_undo) = normalize_event_type(&event.event_type);
        if is_undo {
            self.undo_event(&base_type, &event.actor.id);
            return;
        }

        if event.includes_full_state {
            if let Some(series_state) = event.series_state.as_ref() {
                if let Some((game, players)) = GameSnapshot::from_state(series_state) {
                    self.game = Some(game);
                    self.players = players;
                } else {
                    self.game = None;
                    self.players.clear();
                }
            }
        }

        let actor_id = event.actor.id.clone();
        let mut effect = Effect::None;
        match base_type.as_str() {
            "round-ended-freezetime" => {
                if let Some(game) = self.game.clone() {
                    let game_key = (game.map.clone(), game.sequence);
                    if self.current_game_key.as_ref() != Some(&game_key) {
                        self.current_game_key = Some(game_key);
                        self.round_number = 0;
                    }
                    self.round_number = self.round_number.saturating_add(1);
                    let index = self.rounds.len();
                    self.rounds.push(RoundBuild {
                        match_id: format!("{series_id}-g{}", game.sequence),
                        map: game.map,
                        number: self.round_number,
                        started_at: occurred_at.clone(),
                        teams: game.teams,
                        events: Vec::new(),
                        winner: None,
                        finished: false,
                        discarded: false,
                    });
                    self.current_round = Some(index);
                    effect = Effect::BeginRound(index);
                }
            }
            "game-started-round" => effect = Effect::StartedRound,
            "team-won-round" => {
                if let Some(round_index) = self.current_round {
                    let token = self.next_token;
                    self.next_token += 1;
                    self.rounds[round_index].winner = Some((actor_id.clone(), token));
                    effect = Effect::Winner { round_index, token };
                }
            }
            "game-ended-round" => {
                if let Some(round_index) = self.current_round.take() {
                    self.rounds[round_index].finished = true;
                    effect = Effect::FinishRound(round_index);
                }
            }
            "player-killed-player" | "player-used-ability" | "player-completed-plantBomb" => {
                if let Some(round_index) = self.current_round {
                    if let Some(model_event) = self.model_event(&base_type, &event, occurred_at) {
                        let token = self.next_token;
                        self.next_token += 1;
                        self.rounds[round_index].events.push((token, model_event));
                        effect = Effect::ModelEvent { round_index, token };
                    }
                }
            }
            _ => {}
        }

        self.history.push(AppliedEvent {
            base_type,
            actor_id,
            effect,
        });
    }

    fn model_event(
        &self,
        event_type: &str,
        event: &GridEvent,
        occurred_at: &DateTime<FixedOffset>,
    ) -> Option<Event> {
        let round = self.rounds.get(self.current_round?)?;
        let t = occurred_at
            .timestamp_millis()
            .saturating_sub(round.started_at.timestamp_millis()) as f32
            / 1000.0;
        let position = &event.actor.state.game.position;
        match event_type {
            "player-killed-player" => Some(Event::Kill {
                t,
                killer: event.actor.state.name.clone(),
                victim: event.target.state.name.clone(),
                weapon: event
                    .actor
                    .state_delta
                    .round
                    .weapon_kills
                    .0
                    .clone()
                    .unwrap_or_default(),
                killer_team: event.actor.state.team_id.clone(),
                x: position.x as f32,
                y: position.y as f32,
            }),
            "player-used-ability" => {
                let (team, agent) = self
                    .players
                    .get(&event.actor.id)
                    .cloned()
                    .unwrap_or_default();
                Some(Event::Ability {
                    t,
                    player: event.actor.state.name.clone(),
                    agent,
                    ability: event.target.id.clone(),
                    team,
                    x: position.x as f32,
                    y: position.y as f32,
                })
            }
            "player-completed-plantBomb" => Some(Event::Plant {
                t,
                site: '?',
                team: event.actor.state.team_id.clone(),
                x: position.x as f32,
                y: position.y as f32,
            }),
            _ => None,
        }
    }

    fn undo_event(&mut self, base_type: &str, actor_id: &str) {
        let Some(history_index) = self
            .history
            .iter()
            .rposition(|applied| applied.base_type == base_type && applied.actor_id == actor_id)
        else {
            return;
        };
        let applied = self.history.remove(history_index);
        match applied.effect {
            Effect::None => {}
            Effect::BeginRound(round_index) => {
                self.discard_round(round_index);
            }
            Effect::FinishRound(round_index) => {
                if !self.rounds[round_index].discarded {
                    self.rounds[round_index].finished = false;
                    self.current_round = Some(round_index);
                }
            }
            Effect::StartedRound => {
                if let Some(round_index) = self.current_round {
                    self.discard_round(round_index);
                }
            }
            Effect::ModelEvent { round_index, token } => {
                self.rounds[round_index]
                    .events
                    .retain(|(event_token, _)| *event_token != token);
            }
            Effect::Winner { round_index, token } => {
                if self.rounds[round_index]
                    .winner
                    .as_ref()
                    .is_some_and(|(_, winner_token)| *winner_token == token)
                {
                    self.rounds[round_index].winner = None;
                }
            }
        }
    }

    fn discard_round(&mut self, round_index: usize) {
        self.rounds[round_index].discarded = true;
        self.rounds[round_index].finished = false;
        if self.current_round == Some(round_index) {
            self.current_round = None;
            if self.rounds[round_index].number == self.round_number {
                self.round_number = self.round_number.saturating_sub(1);
            }
        }
    }

    fn finish(self) -> Vec<Round> {
        self.rounds
            .into_iter()
            .filter_map(|round| finished_rounds(round))
            .flatten()
            .collect()
    }
}

fn normalize_event_type(event_type: &str) -> (String, bool) {
    if let Some((actor_type, action_and_target)) = event_type.split_once('-') {
        if let Some(action_and_target) = action_and_target.strip_prefix('!') {
            return (format!("{actor_type}-{action_and_target}"), true);
        }
    }
    (event_type.to_owned(), false)
}

fn finished_rounds(round: RoundBuild) -> Option<[Round; 2]> {
    if !round.finished || round.discarded || round.teams.len() < 2 {
        return None;
    }
    let mut events: Vec<Event> = round
        .events
        .iter()
        .map(|(_, event)| event.clone())
        .collect();
    events.sort_by(|left, right| event_time(left).total_cmp(&event_time(right)));
    let first = round_for_team(&round, &round.teams[0], &round.teams[1], events.clone());
    let second = round_for_team(&round, &round.teams[1], &round.teams[0], events);
    Some([first, second])
}

fn round_for_team(
    round: &RoundBuild,
    team: &TeamSnapshot,
    opponent: &TeamSnapshot,
    events: Vec<Event>,
) -> Round {
    let score_diff = team.score.saturating_sub(opponent.score).clamp(-127, 127) as i8;
    Round {
        match_id: round.match_id.clone(),
        map: round.map.clone(),
        date: String::new(),
        number: round.number.clamp(1, i64::from(u8::MAX)) as u8,
        team: team.name.clone(),
        team_id: team.id.clone(),
        opponent: opponent.name.clone(),
        side: parse_side(&team.side),
        score_diff,
        team_loadout: team.loadout_value.max(0).min(i64::from(u32::MAX)) as u32 / 5,
        events,
        won: round
            .winner
            .as_ref()
            .is_some_and(|(winner, _)| winner == &team.id),
        pistol: round.number == 1 || round.number == 13,
        label: None,
    }
}

fn parse_side(side: &str) -> Side {
    let side = side.to_ascii_lowercase();
    if side.contains("attack") || side == "atk" || side.contains("offense") {
        Side::Attack
    } else {
        Side::Defense
    }
}

fn event_time(event: &Event) -> f32 {
    match event {
        Event::Kill { t, .. } | Event::Ability { t, .. } | Event::Plant { t, .. } => *t,
    }
}

#[cfg(test)]
mod tests {
    use super::{TeamState, parse_series};
    use crate::features::round_to_items;
    use crate::model::Event;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_FILE: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn deserializes_negative_team_state_values() {
        let team: TeamState = serde_json::from_str(r#"{"loadoutValue":-50,"money":-100}"#)
            .expect("negative team values should deserialize");

        assert_eq!(team.loadout_value, -50);
        assert_eq!(team._money, -100);
    }

    #[test]
    fn parses_compressed_series_with_undo_and_team_relative_opening_kill() {
        let fixture = concat!(
            r#"{"occurredAt":"2025-01-01T00:00:00Z","sequenceNumber":1,"events":[{"id":"full","type":"series-started-game","includesFullState":true,"actor":{"type":"series","id":"s1"},"target":{"type":"game","id":"g1"},"seriesState":{"games":[{"sequence":1,"map":{"name":"Test Arena"},"teams":[{"id":"team-a","name":"Blue Test (1)","side":"attacker","score":0,"loadoutValue":25000,"players":[{"id":"player-a","name":"Alpha","character":{"name":"Jett"}}]},{"id":"team-b","name":"Red Test","side":"defender","score":0,"loadoutValue":25000,"players":[{"id":"player-b","name":"Bravo","character":{"name":"Raze"}}]}]}]}}]}"#,
            "\n",
            r#"{"occurredAt":"2025-01-01T00:01:00Z","sequenceNumber":2,"events":[{"id":"started","type":"game-started-round","actor":{"type":"game","id":"g1"}},{"id":"discarded-freeze","type":"round-ended-freezetime","actor":{"type":"round","id":"round-1"}}]}"#,
            "\n",
            r#"{"occurredAt":"2025-01-01T00:01:01Z","sequenceNumber":3,"events":[{"id":"undo-start","type":"game-!started-round","actor":{"type":"game","id":"g1"}}]}"#,
            "\n",
            r#"{"occurredAt":"2025-01-01T00:01:02Z","sequenceNumber":4,"events":[{"id":"freeze","type":"round-ended-freezetime","actor":{"type":"round","id":"round-2"}}]}"#,
            "\n",
            r#"{"occurredAt":"2025-01-01T00:01:04Z","sequenceNumber":5,"events":[{"id":"kill-undone","type":"player-killed-player","actor":{"type":"player","id":"player-a","state":{"name":"Alpha","teamId":"team-a","game":{"position":{"x":1.0,"y":2.0}}},"stateDelta":{"round":{"weaponKills":{"Vandal":1}}}},"target":{"type":"player","id":"player-b","state":{"name":"Bravo"}}}]}"#,
            "\n",
            r#"{"occurredAt":"2025-01-01T00:01:05Z","sequenceNumber":6,"events":[{"id":"undo-kill","type":"player-!killed-player","actor":{"type":"player","id":"player-a"},"target":{"type":"player","id":"player-b"}}]}"#,
            "\n",
            r#"{"occurredAt":"2025-01-01T00:01:06Z","sequenceNumber":7,"events":[{"id":"enemy-kill","type":"player-killed-player","actor":{"type":"player","id":"player-b","state":{"name":"Bravo","teamId":"team-b","game":{"position":{"x":3.0,"y":4.0}}}},"target":{"type":"player","id":"player-a","state":{"name":"Alpha"}}}]}"#,
            "\n",
            r#"{"occurredAt":"2025-01-01T00:01:50Z","sequenceNumber":8,"events":[{"id":"winner","type":"team-won-round","actor":{"type":"team","id":"team-a"}}]}"#,
            "\n",
            r#"{"occurredAt":"2025-01-01T00:01:52Z","sequenceNumber":9,"events":[{"id":"end-undone","type":"game-ended-round","actor":{"type":"game","id":"g1"}}]}"#,
            "\n",
            r#"{"occurredAt":"2025-01-01T00:01:53Z","sequenceNumber":10,"events":[{"id":"undo-end","type":"game-!ended-round","actor":{"type":"game","id":"g1"}}]}"#,
            "\n",
            r#"{"occurredAt":"2025-01-01T00:01:54Z","sequenceNumber":11,"events":[{"id":"end","type":"game-ended-round","actor":{"type":"game","id":"g1"}}]}"#,
            "\n"
        );
        let mut encoder =
            zstd::stream::Encoder::new(Vec::new(), 0).expect("test zstd encoder should initialize");
        encoder
            .write_all(fixture.as_bytes())
            .expect("test fixture should compress");
        let compressed = encoder.finish().expect("test fixture should finish");
        let path = std::env::temp_dir().join(format!(
            "sentinel-grid-{}-{}.jsonl.zst",
            std::process::id(),
            NEXT_FILE.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&path, compressed).expect("compressed fixture should be written");

        let rounds = parse_series(&path, "invented-series").expect("fixture should parse");

        std::fs::remove_file(path).expect("temporary fixture should be removed");
        assert_eq!(rounds.len(), 2);
        let blue = rounds
            .iter()
            .find(|round| round.team == "Blue Test")
            .expect("blue team's perspective should exist");
        let red = rounds
            .iter()
            .find(|round| round.team == "Red Test")
            .expect("red team's perspective should exist");
        assert!(blue.won);
        assert!(!red.won);
        assert_eq!(blue.number, 1);
        assert!(blue.pistol);
        assert_eq!(blue.map, "Test Arena");
        assert_eq!(blue.opponent, "Red Test");
        let kills: Vec<_> = blue
            .events
            .iter()
            .filter_map(|event| match event {
                Event::Kill { killer, .. } => Some(killer.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(kills, vec!["Bravo"]);
        let blue_items = round_to_items(blue);
        assert!(blue_items.contains(&"a:lost_opening".to_owned()));
        assert!(
            !blue_items
                .iter()
                .any(|item| item.starts_with("a:first_kill="))
        );
        let red_items = round_to_items(red);
        assert!(red_items.contains(&"a:first_kill=Bravo".to_owned()));
        assert!(!red_items.contains(&"a:lost_opening".to_owned()));
    }
}
