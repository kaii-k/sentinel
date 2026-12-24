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
        maps.insert(map.clone(), cluster(&points, k, &map, points.len()));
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

fn cluster(
    points: &[(f32, f32)],
    k: usize,
    map: &str,
    total_points: usize,
) -> Vec<(f32, f32, char)> {
    if points.is_empty() || k == 0 {
        return Vec::new();
    }

    let cluster_count = k.min(points.len());
    let mut best = None;
    for restart in 0..10 {
        let seed = 0x9E37_79B9_7F4A_7C15_u64 ^ restart as u64;
        let result = run_kmeans(points, cluster_count, seed);
        if best
            .as_ref()
            .is_none_or(|current: &KMeansResult| result.inertia < current.inertia)
        {
            best = Some(result);
        }
    }
    let Some(best) = best else {
        return Vec::new();
    };

    let trimmed_points = trim_cluster_outliers(points, &best.centers);
    let refined = run_kmeans_from_centers(&trimmed_points, best.centers);

    if refined.centers.iter().enumerate().any(|(index, center)| {
        refined.centers[index + 1..]
            .iter()
            .any(|other| squared_distance(*center, *other) < 2500.0_f64.powi(2))
    }) {
        eprintln!("WARNING: {map} sites look merged");
    }

    let mut sizes = vec![0; refined.centers.len()];
    for point in points {
        sizes[nearest_center(*point, &refined.centers)] += 1;
    }
    let mut clusters: Vec<_> = refined.centers.into_iter().zip(sizes).collect();
    clusters.sort_by(|((left_x, left_y), _), ((right_x, right_y), _)| {
        left_x
            .total_cmp(right_x)
            .then_with(|| left_y.total_cmp(right_y))
    });
    for (index, (_, size)) in clusters.iter().enumerate() {
        if (*size as f64) < total_points as f64 * 0.05 {
            eprintln!(
                "Warning: map {map:?} site cluster {} contains {size} of {total_points} plants (<5%)",
                char::from(b'A' + index as u8)
            );
        }
    }
    clusters
        .into_iter()
        .enumerate()
        .map(|(index, ((x, y), _))| (x, y, char::from(b'A' + index as u8)))
        .collect()
}

struct KMeansResult {
    centers: Vec<(f32, f32)>,
    inertia: f64,
}

fn run_kmeans(points: &[(f32, f32)], k: usize, seed: u64) -> KMeansResult {
    let mut rng = XorShift64(seed);
    let centers = initialize_kmeans_plus_plus(points, k, &mut rng);
    run_kmeans_from_centers(points, centers)
}

fn run_kmeans_from_centers(points: &[(f32, f32)], mut centers: Vec<(f32, f32)>) -> KMeansResult {
    for _ in 0..100 {
        let mut sums = vec![(0.0_f64, 0.0_f64, 0_usize); centers.len()];
        for point in points {
            let index = nearest_center(*point, &centers);
            sums[index].0 += point.0 as f64;
            sums[index].1 += point.1 as f64;
            sums[index].2 += 1;
        }

        let mut changed = false;
        for (center, (sum_x, sum_y, count)) in centers.iter_mut().zip(sums) {
            if count > 0 {
                let updated = ((sum_x / count as f64) as f32, (sum_y / count as f64) as f32);
                changed |= center.0.total_cmp(&updated.0) != std::cmp::Ordering::Equal
                    || center.1.total_cmp(&updated.1) != std::cmp::Ordering::Equal;
                *center = updated;
            }
        }
        if !changed {
            break;
        }
    }

    let mut inertia = 0.0;
    for point in points {
        let index = nearest_center(*point, &centers);
        inertia += squared_distance(*point, centers[index]);
    }
    KMeansResult { centers, inertia }
}

fn trim_cluster_outliers(points: &[(f32, f32)], centers: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut distances = vec![Vec::new(); centers.len()];
    for point in points {
        let index = nearest_center(*point, centers);
        distances[index].push(squared_distance(*point, centers[index]).sqrt());
    }
    let thresholds: Vec<_> = distances
        .into_iter()
        .map(|mut cluster_distances| {
            if cluster_distances.is_empty() {
                0.0
            } else {
                cluster_distances.sort_by(f64::total_cmp);
                let middle = cluster_distances.len() / 2;
                let median = if cluster_distances.len() % 2 == 0 {
                    (cluster_distances[middle - 1] + cluster_distances[middle]) / 2.0
                } else {
                    cluster_distances[middle]
                };
                median * 4.0
            }
        })
        .collect();

    points
        .iter()
        .copied()
        .filter(|point| {
            let index = nearest_center(*point, centers);
            squared_distance(*point, centers[index]).sqrt() <= thresholds[index]
        })
        .collect()
}

fn initialize_kmeans_plus_plus(
    points: &[(f32, f32)],
    k: usize,
    rng: &mut XorShift64,
) -> Vec<(f32, f32)> {
    let first_index = rng.index(points.len());
    let mut selected = vec![first_index];
    let mut centers = vec![points[first_index]];

    while centers.len() < k {
        let weights: Vec<_> = points
            .iter()
            .enumerate()
            .map(|(index, point)| {
                if selected.contains(&index) {
                    0.0
                } else {
                    centers
                        .iter()
                        .map(|center| squared_distance(*point, *center))
                        .fold(f64::INFINITY, f64::min)
                }
            })
            .collect();
        let total_weight: f64 = weights.iter().sum();
        let next_index = if total_weight > 0.0 {
            let target = rng.unit_f64() * total_weight;
            let mut cumulative = 0.0;
            weights
                .iter()
                .position(|weight| {
                    cumulative += weight;
                    cumulative > target
                })
                .unwrap_or_else(|| {
                    weights
                        .iter()
                        .rposition(|weight| *weight > 0.0)
                        .unwrap_or(0)
                })
        } else {
            (0..points.len())
                .find(|index| !selected.contains(index))
                .unwrap_or(0)
        };
        selected.push(next_index);
        centers.push(points[next_index]);
    }
    centers
}

struct XorShift64(u64);

impl XorShift64 {
    fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn index(&mut self, length: usize) -> usize {
        (self.next_u64() % length as u64) as usize
    }

    fn unit_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64
    }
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
            date: String::new(),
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

    #[test]
    fn dense_clusters_keep_both_sites_and_trim_far_outliers() {
        let mut points = Vec::with_capacity(1205);
        for index in 0..900 {
            points.push(((index % 30) as f32, (index / 30) as f32));
        }
        for index in 0..300 {
            points.push((9000.0 + (index % 30) as f32, (index / 30) as f32));
        }
        points.extend([
            (400.0, 500.0),
            (-500.0, 300.0),
            (700.0, -400.0),
            (-300.0, -600.0),
            (800.0, 250.0),
        ]);

        let mut rounds = vec![Round {
            match_id: "outlier-match".to_owned(),
            map: "Ascent".to_owned(),
            date: String::new(),
            number: 2,
            team: "Blue".to_owned(),
            team_id: "blue-id".to_owned(),
            opponent: "Red".to_owned(),
            side: Side::Attack,
            score_diff: 0,
            team_loadout: 3000,
            events: points
                .iter()
                .enumerate()
                .map(|(index, (x, y))| Event::Plant {
                    t: index as f32,
                    site: '?',
                    team: "blue-id".to_owned(),
                    x: *x,
                    y: *y,
                })
                .collect(),
            won: false,
            pistol: false,
            label: None,
        }];

        let model = build(&rounds);
        let centroids = &model.maps["Ascent"];

        assert_eq!(centroids.len(), 2);
        assert!((centroids[0].0 - 14.5).abs() < 1.0);
        assert!((centroids[0].1 - 14.5).abs() < 1.0);
        assert!((centroids[1].0 - 9014.5).abs() < 1.0);
        assert!((centroids[1].1 - 4.5).abs() < 1.0);

        assign(&mut rounds, &model);
        assert!(rounds[0].events.iter().all(|event| match event {
            Event::Plant { site, .. } => *site != '?',
            _ => true,
        }));
    }
}
