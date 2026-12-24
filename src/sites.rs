//! Plant-site clustering and assignment based on event positions.

use crate::model::{Event, Round};
use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SiteModel {
    pub maps: HashMap<String, Vec<(f32, f32, char)>>,
}

/// Build deterministic per-map site centroids from plant positions.
pub fn build(rounds: &[Round]) -> SiteModel {
    let mut points_by_map: HashMap<String, Vec<(f32, f32)>> = HashMap::new();
    let mut seen_events = HashSet::new();
    for round in rounds {
        for (event_index, event) in round.events.iter().enumerate() {
            if let Event::Plant { x, y, .. } = event {
                if x.is_finite()
                    && y.is_finite()
                    && seen_events.insert((
                        round.match_id.clone(),
                        round.map.clone(),
                        round.number,
                        event_index,
                    ))
                {
                    points_by_map
                        .entry(round.map.clone())
                        .or_default()
                        .push((*x, *y));
                }
            }
        }
    }

    let mut maps = HashMap::new();
    for (map, points) in points_by_map {
        let k = if map.eq_ignore_ascii_case("haven") || map.eq_ignore_ascii_case("lotus") {
            3
        } else {
            2
        };
        maps.insert(map, cluster(&points, k));
    }
    apply_label_remaps(&mut maps);
    SiteModel { maps }
}

/// Assign each plant to its nearest centroid; unknown maps are left unchanged.
pub fn assign(rounds: &mut [Round], model: &SiteModel) {
    for round in rounds {
        let Some((_, centroids)) = model
            .maps
            .iter()
            .find(|(map, _)| map.eq_ignore_ascii_case(&round.map))
        else {
            continue;
        };
        for event in &mut round.events {
            if let Event::Plant { site, x, y, .. } = event {
                if !centroids.is_empty() {
                    let mut index = 0;
                    let mut distance = f64::INFINITY;
                    for (candidate, (center_x, center_y, _)) in centroids.iter().enumerate() {
                        let candidate_distance = squared_distance((*x, *y), (*center_x, *center_y));
                        if candidate_distance < distance {
                            index = candidate;
                            distance = candidate_distance;
                        }
                    }
                    *site = centroids[index].2;
                }
            }
        }
    }
}

fn cluster(points: &[(f32, f32)], k: usize) -> Vec<(f32, f32, char)> {
    if points.is_empty() || k == 0 {
        return Vec::new();
    }

    let Some((first_index, _)) = points.iter().enumerate().min_by(|(_, left), (_, right)| {
        left.0
            .total_cmp(&right.0)
            .then_with(|| left.1.total_cmp(&right.1))
    }) else {
        return Vec::new();
    };
    let mut centers = vec![points[first_index]];

    while centers.len() < k {
        let mut farthest_index = 0;
        let mut farthest_distance = -1.0_f64;
        for (index, point) in points.iter().enumerate() {
            let nearest_distance = centers
                .iter()
                .map(|center| squared_distance(*point, *center))
                .fold(f64::INFINITY, f64::min);
            if nearest_distance > farthest_distance {
                farthest_index = index;
                farthest_distance = nearest_distance;
            }
        }
        centers.push(points[farthest_index]);
    }

    for _ in 0..50 {
        let mut sums = vec![(0.0_f64, 0.0_f64, 0_usize); centers.len()];
        for point in points {
            let index = nearest_center(*point, &centers);
            sums[index].0 += point.0 as f64;
            sums[index].1 += point.1 as f64;
            sums[index].2 += 1;
        }
        for (center, (sum_x, sum_y, count)) in centers.iter_mut().zip(sums) {
            if count > 0 {
                center.0 = (sum_x / count as f64) as f32;
                center.1 = (sum_y / count as f64) as f32;
            }
        }
    }

    centers.sort_by(|left, right| {
        left.0
            .total_cmp(&right.0)
            .then_with(|| left.1.total_cmp(&right.1))
    });
    centers
        .into_iter()
        .enumerate()
        .map(|(index, (x, y))| (x, y, char::from(b'A' + index as u8)))
        .collect()
}

fn nearest_center(point: (f32, f32), centers: &[(f32, f32)]) -> usize {
    let mut best_index = 0;
    let mut best_distance = f64::INFINITY;
    for (index, center) in centers.iter().enumerate() {
        let distance = squared_distance(point, *center);
        if distance < best_distance {
            best_index = index;
            best_distance = distance;
        }
    }
    best_index
}

fn squared_distance(left: (f32, f32), right: (f32, f32)) -> f64 {
    let dx = left.0 as f64 - right.0 as f64;
    let dy = left.1 as f64 - right.1 as f64;
    dx * dx + dy * dy
}

fn apply_label_remaps(maps: &mut HashMap<String, Vec<(f32, f32, char)>>) {
    let path = Path::new("data/site_labels.json");
    if !path.exists() {
        return;
    }
    let remaps: HashMap<String, HashMap<String, String>> = match std::fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))
        .and_then(|contents| {
            serde_json::from_str(&contents)
                .with_context(|| format!("failed to parse {}", path.display()))
        }) {
        Ok(remaps) => remaps,
        Err(error) => {
            eprintln!("Warning: ignoring site label remaps: {error:#}");
            return;
        }
    };

    for (map, centroids) in maps {
        let Some((_, remap)) = remaps
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(map))
        else {
            continue;
        };
        for centroid in centroids {
            if let Some(label) = remap
                .get(&centroid.2.to_string())
                .and_then(|value| value.chars().next())
            {
                centroid.2 = label;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{assign, build};
    use crate::model::{Event, Round, Side};

    #[test]
    fn separated_clusters_receive_different_site_labels() {
        let mut rounds = vec![Round {
            match_id: "test-match".to_owned(),
            map: "Ascent".to_owned(),
            number: 1,
            team: "Blue".to_owned(),
            team_id: "blue-id".to_owned(),
            opponent: "Red".to_owned(),
            side: Side::Attack,
            score_diff: 0,
            team_loadout: 3000,
            events: vec![
                Event::Plant {
                    t: 20.0,
                    site: '?',
                    team: "blue-id".to_owned(),
                    x: 1.0,
                    y: 1.0,
                },
                Event::Plant {
                    t: 30.0,
                    site: '?',
                    team: "blue-id".to_owned(),
                    x: 2.0,
                    y: 1.0,
                },
                Event::Plant {
                    t: 40.0,
                    site: '?',
                    team: "blue-id".to_owned(),
                    x: 100.0,
                    y: 100.0,
                },
                Event::Plant {
                    t: 50.0,
                    site: '?',
                    team: "blue-id".to_owned(),
                    x: 101.0,
                    y: 100.0,
                },
            ],
            won: true,
            pistol: false,
            label: None,
        }];
        let model = build(&rounds);

        assign(&mut rounds, &model);

        let sites: Vec<char> = rounds[0]
            .events
            .iter()
            .filter_map(|event| match event {
                Event::Plant { site, .. } => Some(*site),
                _ => None,
            })
            .collect();
        assert_eq!(sites[0], sites[1]);
        assert_eq!(sites[2], sites[3]);
        assert_ne!(sites[0], sites[2]);
    }
}
